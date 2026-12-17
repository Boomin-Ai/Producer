"""Private Windows timeline decoder. Only file-backed, single-camera pictures.

Input is one JSON array per request. Output is a status byte followed on
success by the requested tightly packed NV12 views, landscape first.
A miss delegates to the normal Studio compositor, never to a nearby frame.
"""
from collections import OrderedDict, deque
from concurrent.futures import ThreadPoolExecutor
import threading
import time
import json
import os

import av
from av.codec.hwaccel import HWAccel


_MIB = 1 << 20


def free_memory():
    if os.name != "nt":
        return 0
    import ctypes

    class Status(ctypes.Structure):
        _fields_ = [("length", ctypes.c_uint32), ("load", ctypes.c_uint32),
                    ("total", ctypes.c_uint64), ("available", ctypes.c_uint64),
                    ("remaining", ctypes.c_uint64 * 5)]

    status = Status()
    status.length = ctypes.sizeof(status)
    return status.available if ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(status)) else 0


class History:
    """Share one byte budget across active and anticipated sources."""

    def __init__(self):
        self.frames = OrderedDict()
        self.lock = threading.Lock()
        self.used = 0
        self.next_check = 0
        self.limit = 0

    def _trim(self):
        while self.used > self.limit and self.frames:
            self.used -= self.frames.popitem(last=False)[1][2]

    def remember(self, owner, first, end, frame):
        size = sum(plane.buffer_size for plane in frame.planes)
        with self.lock:
            now = time.monotonic()
            if now >= self.next_check:
                # Include our allocation in the allowance to avoid oscillating
                # when a long GOP fills. Yield space if Windows is under load.
                available = free_memory()
                self.limit = min(4096 * _MIB, (available + self.used) // 5)
                if available < 2048 * _MIB:
                    self.limit = min(self.limit, 96 * _MIB)
                self.next_check = now + 0.5
            key = (owner, first)
            if key in self.frames:
                self.used -= self.frames.pop(key)[2]
            self.frames[key] = end, frame, size
            self.used += size
            self._trim()

    def find(self, owner, at):
        with self.lock:
            key = (owner, at)
            if key not in self.frames:
                # Non-integer frame rates can hold one sample over two ticks.
                key = next((k for k in reversed(self.frames)
                            if k[0] is owner and k[1] <= at < self.frames[k][0]), None)
                if key is None:
                    return None
            self.frames.move_to_end(key)
            return self.frames[key][1]

    def drop(self, owner):
        with self.lock:
            for key in list(self.frames):
                if key[0] is owner:
                    self.used -= self.frames.pop(key)[2]


class Source:
    def __init__(self, path, fps, history=None):
        self.media = av.open(path, format="mov", options={"protocol_whitelist": "file"})
        try:
            self.stream = s = self.media.streams.video[0]
            if (s.codec_context.name not in {"h264", "hevc", "mpeg4"}
                    or self.media.start_time != 0 or s.start_time != 0
                    or not s.duration or s.sample_aspect_ratio not in (None, 1)
                    or not (0 < s.width <= 4096 and 0 < s.height <= 4096)
                    or s.width * s.height > 4096 * 2160
                    or s.width % 2 or s.height % 2 or not 1 <= fps <= 120):
                raise ValueError("Use the reference graph")
            self.indexed = (os.path.basename(path) in {"preview-hd-i2.mp4", "preview-i2.mp4"}
                            and s.codec_context.name == "mpeg4" and s.average_rate == fps
                            and s.base_rate == fps and self.media.duration is not None)
            self.color = None
            # Hardware download in PyAV can lose the display matrix, field
            # order and colour metadata. Inspect the software frame first.
            if (s.codec_context.name == "h264" and s.width * s.height >= 3000000
                    and s.codec_context.format.name in ("yuv420p", "yuvj420p")):
                s.thread_count = 3
                first = next(self.media.decode(s))
                if (first.rotation or first.interlaced_frame or
                        any(side.type.name == "DISPLAYMATRIX" for side in first.side_data)):
                    raise ValueError("Camera requires orientation handling")
                for device in ("cuda", "d3d11va"):
                    try:
                        accelerated = av.open(path, format="mov", options={"protocol_whitelist": "file"},
                                              hwaccel=HWAccel(device))
                    except (ValueError, RuntimeError, av.FFmpegError):
                        continue
                    self.media.close()
                    self.media = accelerated
                    self.stream = s = accelerated.streams.video[0]
                    self.color = (first.color_range, first.colorspace)
                    break
            if not s.codec_context.is_open:
                s.thread_count = 1 if s.codec_context.name == "mpeg4" else 6
                s.thread_type = "AUTO"
            self.fps = fps
            self.last_display = None
            self.history = history or History()
            self.owner = object()
            self.recent = deque(maxlen=3)
            self.iterator = None
            self.views = {}
        except Exception:
            self.media.close()
            raise

    def close(self):
        self.history.drop(self.owner)
        self.media.close()

    def tick(self, pts):
        # Same nearest, ties-away rescale as the fps filter on nonnegative PTS.
        t = self.stream.time_base
        return (2 * pts * t.numerator * self.fps + t.denominator) // (2 * t.denominator)

    def _decode(self):
        # Ask libavcodec to discard non-reference pictures on distant seeks.
        # Decide by presentation time, not packet order (B frames). Restore
        # full decoding for the target and the frames on either side.
        stream = self.stream
        for packet in self.media.demux(stream):
            skip = (packet.pts is not None and packet.pts >= 0
                    and self.tick(packet.pts) < self.exact_from)
            stream.codec_context.skip_frame = "NONREF" if skip else "DEFAULT"
            yield from packet.decode()

    def picture(self, at):
        if not 0 <= at < self.tick(self.stream.duration):
            raise ValueError("Outside source")
        for first, end, frame in reversed(self.recent):
            if first <= at < end:
                return frame
        if not self.indexed:
            cached = self.history.find(self.owner, at)
            if cached is not None:
                return cached
        s = self.stream
        # Prefer a short sequential run to flushing the hardware decoder.
        # Indexed intra copies can go directly to any requested sample.
        window = 1 if self.indexed else (48 if self.color else 16)
        if self.iterator is None or not self.current <= at <= self.current + window:
            self.iterator = None
            # A keyframe can round into the previous tick. Decode far enough
            # to see the next timestamp before choosing the current picture.
            offset = int(at / (self.fps * s.time_base))
            self.media.seek(offset, stream=s, backward=True)
            self.exact_from = 0
            self.iterator = self._decode() if self.color else self.media.decode(s)
            self.frame = None
            self.current = -1
        # Only accelerate large discontinuities. Preserve every picture
        # during playback, nearby jogs and read-ahead.
        if self.color and (self.current < 0 or at - self.current > 3):
            # A reverse jog into a gap should rebuild a continuous second,
            # otherwise every other backward tick could require a new seek.
            reverse = self.last_display is not None and 0 < self.last_display - at <= self.fps
            keep = self.fps if reverse else 2
            self.exact_from = max(self.exact_from, at - keep)
        for _ in range(512):
            nxt = next(self.iterator, None)
            if nxt is None:
                stamp = self.tick(s.duration)
                self.iterator = None
            else:
                if nxt.format.name == "nv12" and self.color is not None:
                    nxt.color_range, nxt.colorspace = self.color
                if (nxt.pts is None or nxt.pts < 0 or nxt.rotation or nxt.interlaced_frame
                        or nxt.width != s.width or nxt.height != s.height
                        or nxt.format.name not in {"nv12", "yuv420p", "yuvj420p", "yuv422p10le", "yuv420p10le"}):
                    raise ValueError("Unsupported sample")
                stamp = self.tick(nxt.pts)
                if self.indexed and stamp == at and nxt.key_frame:
                    self.current, self.frame = stamp, nxt
                    self.recent.append((stamp, stamp + 1, nxt))
                    return nxt
            if stamp < self.current:
                raise ValueError("Non-monotone timestamps")
            if not self.indexed and self.frame is not None and stamp > self.current:
                # A discarded B frame must not turn into a longer hold.
                # Only remember exact ticks in the sparse part of the GOP.
                end = min(stamp, self.current + 1) if self.current < self.exact_from else stamp
                if end <= at < stamp:
                    raise ValueError("Incomplete source interval")
                if self.current >= self.exact_from or (s.average_rate == self.fps and s.base_rate == self.fps):
                    self.history.remember(self.owner, self.current, end, self.frame)
            previous = self.frame
            self.current, self.frame = stamp, nxt
            if stamp > at and previous is not None:
                return previous
            if stamp > at or nxt is None:
                break
        raise ValueError("No exact frame")

    def advance(self, at, cancel):
        # Use spare time after a request. Never initiate a seek or run over
        # a source boundary. Stop as soon as the next request arrives.
        if self.indexed or self.iterator is None or self.current < at:
            return
        size = sum(p.buffer_size for p in self.frame.planes)
        count = min((3 if self.color else 1) * self.fps, self.history.limit // (3 * max(1, size)))
        end = min(at + count, self.tick(self.stream.duration))
        while self.iterator is not None and self.current < end and not cancel.is_set():
            previous = self.current
            self.picture(previous)
            # A cached hit need not advance this particular decoder.
            # Stop rather than spin on a previous, overlapping seek.
            if self.current == previous:
                break

    def render(self, at, mask, full):
        frame = self.picture(at)
        self.last_display = at
        w, h = (1920, 1080) if full else (960, 540)
        result = []
        for bit, width, height in ((1, w, h), (2, h, w)):
            if not mask & bit:
                continue
            key = (width, height, frame.format.name, frame.color_range, frame.colorspace)
            graph = self.views.get(key)
            if graph is None:
                # PyAV buffer sources omit the incoming matrix. Preserve it
                # explicitly, as FFmpeg does for the file-backed graph.
                if frame.colorspace not in (1, 2, 5, 6):
                    raise ValueError("Unsupported colour matrix")
                matrix = ":in_color_matrix=bt709:out_color_matrix=bt709" if frame.colorspace == 1 else ""
                graph = av.filter.Graph()
                graph.link_nodes(
                    graph.add_buffer(template=frame),
                    graph.add("scale", f"{width}:{height}:out_range=tv:force_original_aspect_ratio=increase:flags=bicubic{matrix}"),
                    graph.add("format", "pix_fmts=yuv420p"),
                    graph.add("crop", f"{width}:{height}"),
                    graph.add("format", "pix_fmts=nv12"),
                    graph.add("buffersink"),
                )
                graph.configure()
                if len(self.views) >= 4:
                    self.views.clear()
                self.views[key] = graph
            graph.push(frame)
            view = graph.pull()
            for plane, rows in zip(view.planes, (height, height // 2)):
                stride = plane.line_size
                if stride < width or plane.buffer_size < rows * stride:
                    raise ValueError("Unexpected monitor pitch")
                data = memoryview(plane)[:rows * stride]
                if stride != width:
                    data = memoryview(b"".join(data[i:i + width] for i in range(0, data.nbytes, stride)))
                result.append(data)
        return result


def identity(path, fps):
    if not os.path.isabs(path) or not os.path.isfile(path):
        raise ValueError("Expected a local media file")
    st = os.stat(path)
    return path, fps, st.st_mtime_ns, st.st_size, st.st_ino


class Cameras:
    def __init__(self):
        self.history = History()
        self.opened = OrderedDict()
        self.warming = {}
        self.pool = ThreadPoolExecutor(max_workers=1, thread_name_prefix="Next camera")
        self.gpu_busy_until = 0
        self.ahead = ThreadPoolExecutor(max_workers=1, thread_name_prefix="Camera read ahead")
        self.pending = None

    def _stop_ahead(self):
        if self.pending:
            future, stop = self.pending
            self.pending = None
            stop.set()
            future.result()

    @staticmethod
    def _advance(source, at, stop):
        if not stop.wait(0.12):
            source.advance(at, stop)

    def _prime(self, key, start, cancel):
        if cancel.is_set():
            return None
        source = Source(key[0], key[1], self.history)
        try:
            if source.color and source.stream.codec_context.is_hwaccel:
                for tick in range(start, min(start + 3 * key[1], source.tick(source.stream.duration))):
                    # Let a visible GPU camera monopolize the decoder while
                    # jogging. Cancel interrupts this wait immediately at a cut.
                    while not cancel.is_set() and time.monotonic() < self.gpu_busy_until:
                        cancel.wait(0.02)
                    if cancel.is_set():
                        break
                    source.picture(tick)
            return source
        except Exception:
            source.close()
            return None

    @staticmethod
    def _claim(entry):
        future, cancel = entry
        cancel.set()
        if future.cancel():
            return None
        try:
            return future.result()
        except Exception:
            return None

    def render(self, path, at, fps, mask, full):
        self._stop_ahead()
        key = identity(path, fps)
        if key not in self.opened:
            source = self._claim(self.warming.pop(key)) if key in self.warming else None
            while len(self.opened) >= 3:
                self.opened.popitem(last=False)[1].close()
            self.opened[key] = source or Source(path, fps, self.history)
        self.opened.move_to_end(key)
        source = self.opened[key]
        if source.color:
            self.gpu_busy_until = time.monotonic() + 0.12
        planes = source.render(at, mask, full)
        if full and not source.indexed and source.history.limit > 128 * _MIB:
            stop = threading.Event()
            self.pending = self.ahead.submit(self._advance, source, at, stop), stop
        return planes

    @staticmethod
    def _dispose(future):
        if not future.cancelled() and not future.exception():
            source = future.result()
            if source:
                source.close()

    def anticipate(self, hints, fps):
        # Cancel stale predictions on a project switch or a jump past a cut.
        hints = [(h[0], h[1]) for h in hints[:2] if isinstance(h, list) and len(h) == 2
                 and isinstance(h[0], str) and isinstance(h[1], int) and h[1] >= 0]
        for key in list(self.warming):
            if not any(key[0] == path and key[1] == fps for path, tick in hints):
                future, cancel = self.warming.pop(key)
                cancel.set()
                if not future.cancel():
                    future.add_done_callback(self._dispose)
        for path, tick in hints[:2]:
            if self.history.limit <= 128 * _MIB:
                break
            if len(self.warming) >= 2:
                break
            try:
                key = identity(path, fps)
                if key in self.opened or key in self.warming:
                    continue
                cancel = threading.Event()
                self.warming[key] = self.pool.submit(self._prime, key, tick, cancel), cancel
            except (ValueError, OSError):
                continue

    def close(self):
        try:
            self._stop_ahead()
        except Exception:
            pass
        self.ahead.shutdown(wait=True)
        for _, cancel in self.warming.values():
            cancel.set()
        for entry in self.warming.values():
            source = self._claim(entry)
            if source is not None:
                source.close()
        self.warming.clear()
        self.pool.shutdown(wait=True)
        for source in self.opened.values():
            source.close()
        self.opened.clear()


def serve(reader, writer):
    writer.write(b"PSR1")
    writer.flush()
    cameras = Cameras()
    try:
        for line in reader:
            try:
                path, at, fps, mask, full, *extra = json.loads(line)
                if mask not in (1, 2, 3):
                    raise ValueError("Invalid frame request")
                planes = cameras.render(path, at, fps, mask, full)
            except Exception:
                cameras.close()
                cameras = Cameras()
                writer.write(b"\0")
            else:
                writer.write(b"\1")
                for plane in planes:
                    writer.write(plane)
                writer.flush()
                if extra and isinstance(extra[0], list):
                    cameras.anticipate(extra[0], fps)
            writer.flush()
    finally:
        cameras.close()

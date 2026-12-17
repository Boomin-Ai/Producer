"""Private Windows timeline decoder. Only file-backed, single-camera pictures.

Input is one JSON array per request. Output is a status byte followed on
success by the requested tightly packed NV12 views, landscape first.
A miss delegates to the normal Studio compositor, never to a nearby frame.
"""
from collections import OrderedDict, deque
import json
import os

import av
from av.codec.hwaccel import HWAccel


class Source:
    def __init__(self, path, fps):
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
            # Bounded GOP history for jog and reverse. Keep at most two
            # sources, even when the project has hundreds of camera files.
            # Retain at least one second of reverse scrubbing for 4K H.264
            # when possible. Smaller all-I derivatives can seek directly.
            budget = 32 if self.indexed else 384
            limit = (budget << 20) // (s.width * s.height * (4 if s.codec_context.name == "hevc" else 1.5))
            self.recent = deque(maxlen=max(2, min(int(limit), 36)))
            self.iterator = None
            self.views = {}
        except Exception:
            self.media.close()
            raise

    def close(self):
        self.media.close()

    def tick(self, pts):
        # Same nearest, ties-away rescale as the fps filter on nonnegative PTS.
        t = self.stream.time_base
        return (2 * pts * t.numerator * self.fps + t.denominator) // (2 * t.denominator)

    def picture(self, at):
        if not 0 <= at < self.tick(self.stream.duration):
            raise ValueError("Outside source")
        for first, end, frame in reversed(self.recent):
            if first <= at < end:
                return frame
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
            self.iterator = self.media.decode(s)
            self.frame = None
            self.current = -1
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
                self.recent.append((self.current, stamp, self.frame))
            previous = self.frame
            self.current, self.frame = stamp, nxt
            if stamp > at and previous is not None:
                return previous
            if stamp > at or nxt is None:
                break
        raise ValueError("No exact frame")

    def render(self, at, mask, full):
        frame = self.picture(at)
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


def serve(reader, writer):
    writer.write(b"PSR1")
    writer.flush()
    sources = OrderedDict()
    try:
        for line in reader:
            try:
                path, at, fps, mask, full = json.loads(line)
                if not os.path.isabs(path) or mask not in (1, 2, 3):
                    raise ValueError("Invalid frame request")
                st = os.stat(path)
                key = (path, fps, st.st_mtime_ns, st.st_size)
                if key not in sources:
                    if len(sources) >= 2:
                        sources.popitem(last=False)[1].close()
                    sources[key] = Source(path, fps)
                sources.move_to_end(key)
                planes = sources[key].render(at, mask, full)
            except Exception:
                for source in sources.values():
                    source.close()
                sources.clear()
                writer.write(b"\0")
            else:
                writer.write(b"\1")
                for plane in planes:
                    writer.write(plane)
            writer.flush()
    finally:
        for source in sources.values():
            source.close()

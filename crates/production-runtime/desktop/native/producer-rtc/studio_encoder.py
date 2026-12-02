"""Studio encoder subprocess. Input records are stereo PCM or BGRA frames.
Output records contain init/media bytes plus timestamp spans for the take journal.
"""
import io
import mmap
import os
from contextlib import ExitStack
import struct
import sys
import threading
import weakref
from fractions import Fraction

import av
import numpy as np


class Fragments:
    def __init__(self, output):
        self.output = output
        self.output_lock = threading.Lock()
        self.pending = bytearray()
        self.init = bytearray()
        self.fragment = bytearray()

    def emit(self, kind, data, spans=()):
        with self.output_lock:
            self.output.write(struct.pack("<BIB", kind, len(data), len(spans)))
            for span in spans:
                self.output.write(struct.pack("<qqiiI", *span))
            self.output.write(data)
            self.output.flush()

    def return_slot(self, slot):
        with self.output_lock:
            self.output.write(struct.pack("<BIB", 4, slot, 0))
            self.output.flush()

    def write(self, data):
        self.pending.extend(data)
        while len(self.pending) >= 8:
            size, kind = struct.unpack_from(">I4s", self.pending)
            if size < 8 or size > 64 * 1024 * 1024:
                raise ValueError("Invalid MP4 atom size")
            if len(self.pending) < size:
                break
            atom = self.pending[:size]
            del self.pending[:size]
            if kind in (b"ftyp", b"moov"):
                self.init.extend(atom)
                if kind == b"moov":
                    self.emit(0, self.init)
            elif kind == b"moof":
                self.fragment = atom
            elif kind == b"mdat":
                self.fragment.extend(atom)
                spans = []
                with av.open(io.BytesIO(self.init + self.fragment)) as chunk:
                    intervals = {}
                    for packet in chunk.demux():
                        if not packet.size or packet.pts is None:
                            continue
                        index = packet.stream.index
                        begin = packet.pts
                        end = begin + packet.duration
                        low, high = intervals.get(index, (begin, end))
                        intervals[index] = (min(low, begin), max(high, end))
                    for index, (low, high) in intervals.items():
                        stream = chunk.streams[index]
                        base = stream.time_base
                        spans.append((low * base.numerator, (high-low)*base.numerator,
                                      base.denominator, base.denominator, int(stream.type=="audio")))
                self.emit(1, self.fragment, spans)
                self.fragment.clear()
        return len(data)


def encode(source, dest, width, height, audio):
    writer = Fragments(dest)
    def open_container(codec):
        container=av.open(writer,"w",format="mp4",options={
            "movflags":"empty_moov+default_base_moof+frag_keyframe+skip_trailer",
            **({} if width and height else {"frag_duration":"1000000"}),
        })
        try:
            video=None
            if width and height:
                video=container.add_stream(codec,rate=30)
                video.width,video.height,video.pix_fmt=width,height,("bgra" if codec=="h264_nvenc" else "yuv420p")
                video.codec_context.gop_size=30
                video.codec_context.max_b_frames=0
                video.bit_rate=4_000_000
                if codec=="h264_nvenc":
                    video.options={"preset":"p1","tune":"ull","zerolatency":"1","forced-idr":"1"}
                else:
                    video.codec_context.thread_count=2
                    video.options={"preset":"ultrafast","tune":"zerolatency","sc_threshold":"0"}
            sound=container.add_stream("aac",rate=48000) if audio else None
            if sound:
                sound.layout="stereo"
                sound.bit_rate=192000
            container.start_encoding()
            return container,video,sound
        except Exception:
            container.close()
            raise
    try:
        container,video,sound=open_container("h264_nvenc")
    except av.FFmpegError:
        if writer.init or writer.pending: raise
        container,video,sound=open_container("libx264")
    with ExitStack() as resources, container:
        mapping=None
        if path := os.getenv("PRODUCER_FRAME_MAP"):
            file=resources.enter_context(open(path,"rb"))
            mapping=resources.enter_context(mmap.mmap(file.fileno(),0,access=mmap.ACCESS_READ))
        previous_video=None
        while tag := source.read(1):
            pts, w, h, size = struct.unpack("<qIII",source.read(20))
            if size > 128*1024*1024:
                raise ValueError("Studio frame too large")
            data = source.read(size)
            if len(data) != size:
                raise EOFError("Truncated Studio frame")
            if tag == b"A" and sound:
                stereo=np.frombuffer(data,dtype="<f4").reshape(-1,2)
                frame=av.AudioFrame.from_ndarray(np.ascontiguousarray(stereo.T),format="fltp",layout="stereo")
                frame.sample_rate=48000
                frame.time_base=Fraction(1,48000)
                stream=sound
            elif tag==b"R" and video and previous_video is not None:
                frame=previous_video
                stream=video
            elif tag in (b"V",b"M") and video:
                if tag==b"M":
                    slot,=data
                    span=width*height*4
                    if slot>=3 or w*h*4>span or mapping is None:
                        raise ValueError("Invalid shared frame")
                    pixels=np.ndarray((h,w,4), dtype=np.uint8, buffer=mapping, offset=slot*span)
                    # PyAV holds this array while libavcodec or the repeated-frame
                    # path still refers to its AVBuffer. Reuse is safe only then.
                    frame=av.VideoFrame.from_numpy_buffer(pixels, format="bgra")
                    weakref.finalize(pixels, writer.return_slot, slot)
                    del pixels
                else:
                    frame=av.VideoFrame.from_ndarray(np.frombuffer(data,dtype=np.uint8).reshape(h,w,4),format="bgra")
                if frame.width!=width or frame.height!=height or frame.format.name!=video.pix_fmt:
                    frame=frame.reformat(width,height,format=video.pix_fmt)
                previous_video=frame
                frame.time_base=Fraction(1,30)
                stream=video
            else:
                raise ValueError("Unexpected Studio input")
            frame.pts=pts
            for packet in stream.encode(frame):
                container.mux(packet)
        previous_video = frame = None
        for stream in (video,sound):
            if stream:
                for packet in stream.encode(None):
                    container.mux(packet)
    writer.emit(2,b"")


if __name__ == "__main__":
    encode(sys.stdin.buffer,sys.stdout.buffer,*map(int,sys.argv[1:4]))


def publish(source, server):
    size, = struct.unpack("<I",source.read(4))
    if not 0 < size <= 4096:
        raise ValueError("Invalid publishing credential")
    key=source.read(size).decode()
    options={"tls_verify":"1"} if server.startswith("rtmps://") else {}
    # Keep the credential in this process only. Never log the destination URL.
    try:
        class LiveInput:
            def read(self, size):
                return source.read1(size) if hasattr(source,"read1") else source.read(size)
        with av.open(LiveInput(),format="mov",options={"analyzeduration":"100000","probesize":"32768"}) as incoming:
            with av.open(server.rstrip("/")+"/"+key,"w",format="flv",options=options) as outgoing:
                streams={s.index:outgoing.add_stream_from_template(s, opaque=True) for s in incoming.streams if s.type in ("audio","video")}
                frames=0
                for pkt in incoming.demux():
                    if pkt.dts is None or pkt.stream.index not in streams:
                        continue
                    video=pkt.stream.type=="video"
                    pkt.stream=streams[pkt.stream.index]
                    outgoing.mux(pkt)
                    if video:
                        frames+=1
                        if frames==1 or frames%10==0: print("frame="+str(frames),flush=True)
    except Exception:
        raise RuntimeError("Stream connection failed") from None

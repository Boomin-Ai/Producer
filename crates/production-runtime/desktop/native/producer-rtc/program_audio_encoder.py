"""Encode a Producer stereo program PCM pipe as fragmented MP4/AAC.

stdin carries 48 kHz interleaved stereo f32le. stdout carries the init
segment followed by timestamped media fragments. EOF flushes the encoder.
"""
import sys
from fractions import Fraction

import av
import numpy as np

RATE = 48000
CHANNELS = 2
FRAME_SIZE = 1024
BYTES_PER_FRAME = 8


def encode(source, destination):
    options = {"movflags": "empty_moov+default_base_moof+skip_trailer",
               "frag_duration": "500000"}
    with av.open(destination, mode="w", format="mp4", options=options) as container:
        stream = container.add_stream("aac", rate=RATE)
        stream.layout = "stereo"
        stream.bit_rate = 192000
        position = 0
        while True:
            data = source.read(FRAME_SIZE * BYTES_PER_FRAME)
            if not data:
                break
            if len(data) % BYTES_PER_FRAME:
                raise ValueError("Incomplete stereo program sample")
            stereo = np.frombuffer(data, dtype="<f4").reshape(-1, CHANNELS)
            frame = av.AudioFrame.from_ndarray(np.ascontiguousarray(stereo.T),
                                               format="fltp", layout="stereo")
            frame.sample_rate = RATE
            frame.pts = position
            frame.time_base = Fraction(1, RATE)
            position += frame.samples
            for packet in stream.encode(frame):
                container.mux(packet)
        for packet in stream.encode(None):
            container.mux(packet)


if __name__ == "__main__":
    encode(sys.stdin.buffer, sys.stdout.buffer)

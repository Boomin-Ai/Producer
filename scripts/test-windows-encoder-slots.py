"""Exercise mapped frame lifetimes, including repeated frames, through the real codec."""
import io
import mmap
import os
import queue
import struct
import subprocess
import sys
import tempfile
import threading
from pathlib import Path

import av
import numpy as np


def qualify():
    width, height = 320, 180
    size = width * height * 4
    encoder = Path(__file__).resolve().parents[1] / "crates/production-runtime/desktop/native/producer-rtc/studio_encoder.py"
    with tempfile.TemporaryDirectory() as directory:
        path = Path(directory) / "frames"
        with path.open("w+b") as file:
            file.truncate(size * 3)
            with mmap.mmap(file.fileno(), 0) as mapping:
                process = subprocess.Popen([sys.executable, encoder, str(width), str(height), "0"],
                                           env=dict(os.environ, PRODUCER_FRAME_MAP=str(path)),
                                           stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
                available = queue.Queue()
                for slot in range(3):
                    available.put(slot)
                movie = bytearray()
                def collect():
                    while header := process.stdout.read(6):
                        kind, length, spans = struct.unpack("<BIB", header)
                        if kind == 4:
                            available.put(length)
                            continue
                        process.stdout.read(spans * 28)
                        movie.extend(process.stdout.read(length))
                reader = threading.Thread(target=collect)
                reader.start()
                try:
                    for pts in range(90):
                        if pts % 3 == 0:
                            slot = available.get(timeout=6)
                            value = 210 if (pts // 3) % 2 else 40
                            mapping[size * slot:size * (slot + 1)] = bytes([value, value, value, 255]) * (width * height)
                            process.stdin.write(struct.pack("<cqIIIB", b"M", pts, width, height, 1, slot))
                        else:
                            process.stdin.write(struct.pack("<cqIII", b"R", pts, 0, 0, 0))
                        process.stdin.flush()
                    process.stdin.close()
                    assert process.wait(12) == 0, process.stderr.read().decode(errors="replace")
                finally:
                    if process.poll() is None:
                        process.kill()
                        process.wait()
                    reader.join(5)
                with av.open(io.BytesIO(movie)) as media:
                    values = [np.mean(frame.to_ndarray(format="rgb24")) for frame in media.decode(video=0)]
                assert len(values) == 90, len(values)
                for pts, value in enumerate(values):
                    expected = 210 if (pts // 3) % 2 else 40
                    assert abs(value - expected) < 8, (pts, value, expected)


if __name__ == "__main__":
    qualify()
    print("Mapped and repeated codec frames passed")
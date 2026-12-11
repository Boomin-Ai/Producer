"""Record the synthetic review overlay and decode both shipping program tracks on a Mac."""
import argparse
import array
import functools
import http.server
import math
from pathlib import Path
import re
import subprocess
import tempfile
import threading

ROOT = Path(__file__).resolve().parents[2]
NATIVE = ROOT / "crates/production-runtime/desktop/native"


def compile_probe(path):
    frameworks = "Foundation AppKit AVFoundation AVKit CoreAudio AudioToolbox MediaToolbox ScreenCaptureKit CoreMedia CoreVideo VideoToolbox CoreText Metal QuartzCore CoreGraphics CoreImage IOSurface UniformTypeIdentifiers Security ImageIO"
    subprocess.run(["xcrun", "clang", "-fobjc-arc", "-Wno-deprecated-declarations",
                    "-I", str(NATIVE), str(Path(__file__).with_suffix(".m")),
                    str(NATIVE / "macos.m"), str(NATIVE / "brand_review_player.m"),
                    *(arg for name in frameworks.split() for arg in ("-framework", name)),
                    "-o", str(path)], check=True)


class Fixture(http.server.BaseHTTPRequestHandler):
    # AVFoundation seeks using HTTP byte ranges. Serve one small generated MP4 on loopback.
    def __init__(self, *args, payload, **kwargs):
        self.payload = payload
        super().__init__(*args, **kwargs)

    def send_fixture(self, body):
        if self.path != "/post.mp4":
            self.send_error(404)
            return
        start, end = 0, len(self.payload) - 1
        requested = self.headers.get("Range")
        if requested:
            match = re.fullmatch(r"bytes=(\d+)-(\d*)", requested)
            if not match:
                self.send_error(416)
                return
            start = int(match[1])
            if match[2]:
                end = min(end, int(match[2]))
            if start > end:
                self.send_error(416)
                return
        self.send_response(206 if requested else 200)
        self.send_header("Accept-Ranges", "bytes")
        self.send_header("Content-Type", "video/mp4")
        self.send_header("Content-Length", str(end-start+1))
        if requested:
            self.send_header("Content-Range", f"bytes {start}-{end}/{len(self.payload)}")
        self.end_headers()
        if body:
            self.wfile.write(self.payload[start:end+1])

    def do_HEAD(self):
        self.send_fixture(False)

    def do_GET(self):
        self.send_fixture(True)


def decoded(path, *options):
    return subprocess.check_output(["ffmpeg", "-v", "error", "-i", str(path), *options, "pipe:1"])


def check_recording(path):
    # Sample the center of the recorded program at 10 Hz. Require the blue grid on both sides of
    # the red video, which rules out a renderer or player that covered the output until the end.
    samples = decoded(path, "-an", "-vf", "fps=10,crop=8:8,scale=1:1", "-pix_fmt", "rgb24", "-f", "rawvideo")
    colors = list(zip(samples[0::3], samples[1::3], samples[2::3]))
    red = [i for i, (r, g, b) in enumerate(colors) if r > 130 and g < 85 and b < 85]
    blue = [i for i, (r, g, b) in enumerate(colors) if b > 130 and r < 85 and g < 85]
    if len(red) < 10 or not blue or min(blue) >= min(red) or max(blue) <= max(red):
        raise ValueError(f"{path.name}: expected blue → red → blue, red samples={red}, blue samples={blue}")
    pcm = array.array("f")
    pcm.frombytes(decoded(path, "-vn", "-ac", "1", "-ar", "8000", "-f", "f32le"))
    # A 200 ms window contains whole cycles at both frequencies. Measure amplitude, rather
    # than accepting any non-silent stream (such as the system microphone).
    size = 1600
    def amplitude(frame, frequency):
        angle = 2 * math.pi * frequency / 8000
        return 2 * math.hypot(sum(v * math.cos(angle*i) for i,v in enumerate(frame)),
                              sum(v * math.sin(angle*i) for i,v in enumerate(frame))) / len(frame)
    matched = 0
    for offset in range(0, len(pcm)-size+1, size):
        frame = pcm[offset:offset+size]
        tone = amplitude(frame, 440)
        if tone > .015 and tone > 6 * amplitude(frame, 660):
            matched += 1
    if matched < 5:
        raise ValueError(f"{path.name}: only {matched} windows contain the fixture tone")
    print(f"{path.name}: verified {len(red)} red samples and {matched * .2:.1f}s of 440 Hz program audio")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--compile-only", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="producer-review-") as folder:
        directory = Path(folder)
        probe = directory / "probe"
        compile_probe(probe)
        if args.compile_only:
            return
        fixture = directory / "fixture.mp4"
        subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "color=red:size=96x128:rate=30",
                        "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000", "-t", "9",
                        "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-movflags", "+faststart",
                        str(fixture)], check=True)
        handler = functools.partial(Fixture, payload=fixture.read_bytes())
        outputs = [directory / "landscape.mp4", directory / "portrait.mp4"]
        with http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                subprocess.run([str(probe), f"http://127.0.0.1:{server.server_port}/post.mp4", *outputs],
                               check=True, timeout=45)
            finally:
                server.shutdown()
                thread.join()
        for output in outputs:
            check_recording(output)


if __name__ == "__main__":
    main()

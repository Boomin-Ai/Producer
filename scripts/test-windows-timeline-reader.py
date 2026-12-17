"""Exercise the packaged Windows timeline reader using synthetic local media."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile


def reference(ffmpeg, path, at, w, h):
    graph = (
        f"color=black:s={w}x{h}:r=30:d=0.033333333[base];"
        f"[0:V:0]fps=30,trim=start_pts={at}:end_pts={at+1},setpts=PTS-STARTPTS,"
        f"crop=w=iw:h=ih:x=0:y=0,scale={w}:{h}:out_range=tv:"
        f"force_original_aspect_ratio=increase:flags=bicubic,crop={w}:{h},"
        "setsar=1,format=yuva420p[v];[base][v]overlay=eof_action=pass:repeatlast=0[z]"
    )
    return subprocess.check_output([
        ffmpeg, "-v", "error", "-nostdin", "-filter_complex_threads", "4",
        "-threads", "2", "-i", path, "-filter_complex", graph, "-map", "[z]",
        "-frames:v", "1", "-an", "-f", "rawvideo", "-pix_fmt", "nv12", "pipe:1"
    ])


def check(app, root):
    ffmpeg = app / "ffmpeg.exe"
    raw, indexed = root / "test source.mp4", root / "preview-hd-i2.mp4"
    for path, rate, args in (
        (raw, 25, ["-c:v", "libx264", "-bf", "2", "-colorspace", "bt709"]),
        (indexed, 30, ["-c:v", "mpeg4", "-g", "1", "-bf", "0", "-q:v", "7"]),
    ):
        subprocess.run([ffmpeg, "-v", "error", "-nostdin", "-f", "lavfi", "-i",
                        f"testsrc2=s=640x360:r={rate}:d=2", *args, path], check=True)
    requests, answers = [], [b"PSR1"]
    for path, at, mask, full in [
        (raw, 0, 3, True), (raw, 37, 2, False), (raw, 36, 1, True),
        (indexed, 17, 3, True), (indexed, 18, 3, False), (raw, 37, 3, True),
        (indexed, 4, 1, True), (raw, 60, 3, True), (root / "missing.mp4", 9, 1, True),
        (raw, 59, 3, True),
    ]:
        requests.append(json.dumps([str(path), at, 30, mask, full]) + "\n")
        if at >= 60 or not path.exists():
            answers.append(b"\0")
            continue
        answers.append(b"\1")
        w, h = (1920, 1080) if full else (960, 540)
        for bit, width, height in [(1, w, h), (2, h, w)]:
            if mask & bit:
                expected = reference(ffmpeg, path, at, width, height)
                assert len(expected) == width * height * 3 // 2
                answers.append(expected)
    data = subprocess.check_output(
        [app / "rtc" / "producer-rtc.exe", "--timeline-reader"],
        input="".join(requests).encode(), timeout=30,
    )
    offset = 0
    for index, expected in enumerate(answers):
        if data[offset:offset + len(expected)] != expected:
            raise RuntimeError(f"Mismatch in response block {index} at byte offset {offset}")
        offset += len(expected)
    assert offset == len(data)
    print(f"Passed {len(requests)} requests, {len(answers)-1-len(requests)} monitor frames")


def check_jumps(app, root):
    """A long GOP, B pictures, a return seek and a predicted cut."""
    ffmpeg = app / "ffmpeg.exe"
    camera = root / "4k camera.mp4"
    subprocess.run([
        ffmpeg, "-v", "error", "-nostdin", "-f", "lavfi", "-i",
        "testsrc2=s=3840x2160:r=30:d=5.2", "-c:v", "libx264", "-threads", "4",
        "-preset", "ultrafast", "-g", "150", "-bf", "2", "-colorspace", "bt709", camera,
    ], check=True)
    # Start on a different original. Pre-opening a camera must not publish
    # its frames on either monitor or change source time after a cut.
    requests = [[str(root / "test source.mp4"), 9, 30, 1, True, [[str(camera), 17]]]]
    for tick in (17, 132, 31, 133, 149, 150, 151, 132, 0):
        requests.append([str(camera), tick, 30, 3, True, []])
    data = subprocess.check_output(
        [app / "rtc" / "producer-rtc.exe", "--timeline-reader"],
        input="".join(json.dumps(req) + "\n" for req in requests).encode(), timeout=90,
    )
    if not data.startswith(b"PSR1"):
        raise RuntimeError("Reader handshake missing")
    offset = 4
    for path, at, _, mask, _, _ in requests:
        if data[offset:offset+1] != b"\1":
            raise RuntimeError(f"Reader missed tick {at}")
        offset += 1
        for bit, w, h in [(1, 1920, 1080), (2, 1080, 1920)]:
            if mask & bit:
                expected = reference(ffmpeg, path, at, w, h)
                if len(expected) != w * h * 3 // 2 or data[offset:offset+len(expected)] != expected:
                    raise RuntimeError(f"4K seek mismatch at {at} on {w} x {h}")
                offset += len(expected)
    if offset != len(data):
        raise RuntimeError("Trailing data from reader")
    print("Passed predicted cut and nine dual-view 4K jumps")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        check(Path(sys.argv[1]).resolve(), Path(folder))
        if "--4k" in sys.argv[2:]:
            check_jumps(Path(sys.argv[1]).resolve(), Path(folder))

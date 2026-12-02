"""Exercise the installed Windows Studio and its packaged dependencies in a fresh profile."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import time


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("installed", type=Path)
    parser.add_argument("evidence", type=Path)
    args = parser.parse_args()
    args.evidence.mkdir(parents=True, exist_ok=False)
    binary = args.installed.resolve() / "producer-native-room.exe"
    for relative in (
        "browser/producer-browser.exe", "browser/WebView2Loader.dll", "browser/monkey.js",
        "browser/discord.js", "rtc/producer-rtc.exe",
        "virtual-camera/obs-virtualcam-module64.dll", "virtual-camera/obs-virtualcam-module32.dll",
    ):
        if not (args.installed / relative).is_file():
            raise FileNotFoundError(relative)
    for tool in ("ffmpeg.exe", "ffprobe.exe"):
        subprocess.run([args.installed / tool, "-version"], check=True, stdout=subprocess.DEVNULL, timeout=20)
    subprocess.run([sys.executable, Path(__file__).with_name("test-windows-set-workflow.py"),
                    binary, args.evidence / "sets"], check=True, timeout=300)
    studio = (args.evidence / "sets/studio").resolve()
    env = dict(os.environ, PRODUCER_NATIVE_ROOM_HOME=str(studio),
               PRODUCER_NO_AUTO_CAPTURE="1", PRODUCER_DEV_OPEN_LOCAL_ROOM="1")
    with (args.evidence / "studio.log").open("w", encoding="utf-8") as log:
        child = subprocess.Popen([binary], cwd=args.installed, env=env, stdout=log, stderr=log)
        try:
            deadline = time.monotonic() + 60
            while child.poll() is None and time.monotonic() < deadline:
                command = subprocess.run([binary, "--request", '{"op":"browserGuests"}'],
                                         env=env, capture_output=True, timeout=15)
                if command.returncode == 0 and json.loads(command.stdout).get("ok"):
                    print("Installed Studio accepted an authenticated CLI request.")
                    return
                time.sleep(0.5)
            raise RuntimeError(f"Installed Studio failed to open its control endpoint (exit {child.poll()})")
        finally:
            if child.poll() is None:
                child.terminate()
            child.wait(timeout=10)


if __name__ == "__main__":
    main()

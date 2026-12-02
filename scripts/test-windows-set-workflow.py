"""Exercise the shipping Studio binary with an isolated two-shot Set and retain the evidence."""
import argparse
import json
import os
import subprocess
from pathlib import Path

from PIL import Image, ImageChops


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("evidence", type=Path, help="New directory for this run")
    args = parser.parse_args()
    out = args.evidence.resolve()
    out.mkdir(parents=True, exist_ok=False)
    studio = out / "studio"

    def run(*arguments):
        subprocess.run([args.exe.resolve(), *arguments], check=True, timeout=120,
                       env=dict(os.environ, PRODUCER_NATIVE_ROOM_HOME=str(studio)))

    def shot(name, headline, camera):
        return {"id": name, "layers": [
            {"id": "picture", "landscape": [0, 0, 1, .76], "vertical": [0, .2, 1, .8],
             "content": {"kind": "source", "source": camera, "fit": "cover"}},
            {"id": "headline", "landscape": [.05, .78, .9, .2], "vertical": [.08, .03, .84, .15],
             "content": {"kind": "text", "value": headline}}]}

    design = {"op": "authorSet", "id": "studio-check", "looks": [
        shot("opening", "On the Record", "camera"), shot("interview", "In Conversation", "rtc-guest")]}
    source = out / "design.json"
    source.write_text(json.dumps(design), encoding="utf-8")
    run("--rehearse-authored-set", source, out / "previews", studio)
    receipt = json.loads((out / "previews/rehearsal.json").read_text())
    assert len(receipt["pairs"]) == 2, receipt
    for orientation in ("landscape", "portrait"):
        pictures = []
        for look in ("opening", "interview"):
            path = out / "previews" / f"{look}-landscape" / f"{orientation}.png"
            with Image.open(path) as image:
                assert (image.width > image.height) == (orientation == "landscape"), path
                picture = image.convert("RGB")
                assert any(high - low > 32 for low, high in picture.getextrema()), path
                pictures.append(picture)
        assert ImageChops.difference(*pictures).getbbox(), f"Identical {orientation} shots"
    run("--export-authored-set", "studio-check", out / "package")
    run("--import-authored-set", out / "package", "studio-check-copy")
    run("--export-authored-set", "studio-check-copy", out / "roundtrip")
    print(f"Passed two-shot rehearsal, export, import and reopen on {receipt['backend']}. Evidence: {out}")


if __name__ == "__main__":
    main()

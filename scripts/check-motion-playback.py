#!/usr/bin/env python3
"""Check two detached four-panel screen runs with editable graphics.

The comparison covers the same project on two builds. It verifies evidence
of the workload, without imposing a machine-dependent performance threshold.
"""
import argparse
import json
from pathlib import Path
import re


def require(value, message):
    if not value:
        raise ValueError(message)
    return value


def graphics(edit):
    """Require real composition data, a separate title and timed caption beats."""
    layers, headings, captions = 0, 0, 0
    for item in edit.get("titles", []):
        style = item.get("style", {})
        motion = style.get("motion") or {}
        if style.get("bypass") or style.get("opacity", 1) == 0:
            continue
        if motion.get("design") == "composition":
            layers += len(motion["composition"]["layers"])
        elif item.get("kind") == "title" and style.get("animation"):
            headings += 1
        elif item.get("kind", "caption") == "caption" and motion.get("beats"):
            captions += 1
    require(layers and headings and captions, f"{edit['name']} needs Motion, animated titles and timed captions")
    return layers, headings, captions


def check(root, project):
    for flag in ("multiview", "grid"):
        require((root / flag).is_file(), f"missing {flag} in {root}")
    log = (root / "screen.txt").read_text()
    tabs = [t for t in project["project"]["tabs"] if not t["closed"]]
    blocks = log.split("\npoll\n")[1:]
    require(log.endswith("\ndone\n") and len(tabs) == len(blocks) > 0, "incomplete or repeated run")
    for i, (tab, block) in enumerate(zip(tabs, blocks)):
        edit = tab.get("edit", project["edit"])
        name = edit["name"]
        layers, headings, captions = graphics(edit)
        require(block.startswith(f"tab {i} source_ready=true "), f"{name} source never became ready")
        require(f"\n{name} prepared=false " in block and "1080p Source" in block,
                f"{name} did not play at 1080p from source")
        require("1920, 1080" in block and "1080, 1920" in block and "packed=0 " in block,
                f"{name} missing native dual output")
        feeds = re.search(r"test signals drawn \[(\d+), (\d+), (\d+)\] 1920x1080", block)
        require(feeds and all(int(n) for n in feeds.groups()), f"{name} missing auxiliary draws")
        play = next((s for s in block.splitlines() if s.startswith(f"play {name} frame=")), "")
        end = re.search(r"frame=(\d+)/(\d+)", play)
        require(end and end[1] == end[2] and "clock=true" in play, f"{name} incomplete playback")
        frames = re.search(r"(\d+) / (\d+) drawn", play)
        require(frames and all(int(n) for n in frames.groups()), f"{name} missing visible frames")
        work = re.search(r"scheduled=(\d+) draws=(\d+)", block)
        require(work and all(int(n) for n in work.groups()), f"{name} missing Motion draws")
        drag = next((s for s in block.splitlines() if s.startswith(f"drag {name} frame=")), "")
        events = dict(re.findall(r'\("(Scrub|Edit)", "(p95 [^"]+)"\)', drag))
        require(events.keys() == {"Scrub", "Edit"}, f"{name} missing drag measurements")
        print(f"{name} · {layers} layers · {headings} titles · {captions} captions · "
              f"{frames[1]}/{frames[2]} frames · Motion {work[1]}/{work[2]} · "
              f"scrub {events['Scrub']} · edit {events['Edit']}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    args = parser.parse_args()
    try:
        require(not args.before.samefile(args.after), "provide two different runs")
        project = None
        for root in (args.before, args.after):
            saved = json.loads((root / "Editorial/current.json").read_text())
            require(project is None or project == saved, "the projects differ between runs")
            project = saved
            print(root.name)
            check(root, project)
    except (OSError, ValueError, KeyError, TypeError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()

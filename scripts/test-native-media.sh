#!/bin/bash
# Test both media paths with isolated synthetic sources and loopback receivers.
set -euo pipefail
bin=${1:?path to staged Contents/MacOS}
export LIVE_TEST_FFMPEG="$bin/ffmpeg"
export CLIP_TAKE_FIXTURE="${RUNNER_TEMP:?}/native-clip-fixture"
export PRODUCER_NATIVE_ROOM_HOME="$RUNNER_TEMP/native-test-room"
export PRODUCER_NO_AUTO_CAPTURE=1 PRODUCER_NO_AUTO_MICROPHONE=1
mkdir -p "$CLIP_TAKE_FIXTURE" "$PRODUCER_NATIVE_ROOM_HOME"
python3 - <<'PY'
import json, os, pathlib, struct, subprocess
base = pathlib.Path(os.environ["CLIP_TAKE_FIXTURE"])
for track, size in enumerate(("640x360", "360x640")):
    movie = subprocess.check_output([
        os.environ["LIVE_TEST_FFMPEG"], "-nostdin", "-v", "error",
        "-f", "lavfi", "-i", f"testsrc2=s={size}:r=30",
        "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000",
        "-t", "16", "-c:v", "libx264", "-preset", "ultrafast", "-g", "60",
        "-sc_threshold", "0", "-c:a", "aac", "-ac", "2",
        "-movflags", "+frag_keyframe+empty_moov+default_base_moof", "-f", "mp4", "-"
    ])
    offset, fragments = 0, []
    while offset < len(movie):
        length, kind = struct.unpack_from(">I4s", movie, offset)
        assert 8 <= length <= len(movie) - offset
        if kind == b"moof":
            fragments.append(offset)
        if kind == b"mfra":
            break
        offset += length
    assert len(fragments) == 8
    init = movie[:fragments[0]]
    for i, (start, end) in enumerate(zip(fragments, fragments[1:] + [offset])):
        stem = base / f"track-{track:02d}-{i:08d}"
        stem.with_suffix(".mp4").write_bytes(init + movie[start:end])
        span = {"media": "video", "start": {"ticks": str(i*60), "rate": 30},
                "duration": {"ticks": "60", "rate": 30}}
        stem.with_suffix(".json").write_text(json.dumps({"spans": [span]}))
PY
"$bin/studio-tests" --ignored --test-threads=1 --nocapture \
    paired_rtmp_outputs_survive_one_disconnect rolling_capture_exports_both_and_reopens_library \
    recording_chase_assistant_and_export_before_stop media_and_adapter_round_trip \
    assistant_timeline_import_video_and_timed_subtitles

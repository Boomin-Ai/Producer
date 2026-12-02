"""Decode a Studio take, rolling clip and RTMP receiver file from one coordinated run.
The rehearsal guest, DJ and pad must play 541, 913 and 1301 Hz respectively.
Requires PyAV, Pillow and NumPy. All inputs must be produced in a fresh evidence directory.
"""
import argparse
import json
from pathlib import Path

import av
import numpy as np
from PIL import Image

FREQUENCIES = (541, 913, 1301)


def audio_levels(samples):
    block = 8192
    if len(samples) < block:
        return np.empty((0, 3))
    chunks = samples[:len(samples) // block * block].reshape(-1, block)
    spectrogram = np.abs(np.fft.rfft(chunks * np.hanning(block), axis=1)) * 4 / block
    result = []
    for hz in FREQUENCIES:
        i = round(hz * block / 48000)
        signal = spectrogram[:, i-1:i+2].max(axis=1)
        result.append(20 * np.log10(np.maximum(1.e-9, signal)))
    return np.array(result).T


def verify(files, vertical, duration, directory, label):
    views, times, levels, deltas, sizes, errors = [], [], [], [], set(), []
    offset = 0.
    for file in files:
        with av.open(str(file)) as src:
            stream = src.streams.video[0]
            sizes.add((stream.width, stream.height))
            stream.thread_type = "AUTO"
            decoded = []
            for frame in src.decode(stream):
                decoded.append(float(frame.pts * frame.time_base))
                if len(views) == 0 or offset + decoded[-1] - decoded[0] >= times[-1] + .23:
                    views.append(frame.reformat(width=64, height=64, format="rgb24").to_ndarray())
                    times.append(offset + decoded[-1] - decoded[0])
            if len(decoded) < 2:
                errors.append(f"Short video segment {file.name}")
                continue
            steps = np.diff(decoded)
            if len(files) > 1:
                commit = json.loads(file.with_suffix(".json").read_text())
                if commit.get("gapBefore") or commit.get("gapsBefore"):
                    errors.append(f"Journaled media gap in {file.name}")
            deltas.extend(steps)
            offset += decoded[-1] - decoded[0] + np.median(steps)
        with av.open(str(file)) as src:
            audio = src.streams.audio[0]
            if audio.rate != 48000:
                errors.append(f"Expected 48 kHz, got {audio.rate}")
            mono = av.AudioResampler(format="flt", layout="mono", rate=48000)
            samples = [out.to_ndarray().ravel() for frame in src.decode(audio) for out in mono.resample(frame)]
            if samples:
                levels.extend(audio_levels(np.concatenate(samples)))
    if not views or not deltas or not levels:
        raise ValueError(f"{label}: missing video or audio")
    db = np.array(levels)
    matched = db.min(axis=1) > -48
    audible = np.flatnonzero(matched)
    worst_silence = (max(0, int(np.max(np.diff(audible))) - 1) * 8192 / 48000
                     if len(audible) >= 2 else None)
    times = np.array(times)
    images = np.array(views, dtype=float)
    # The fixture changes from Classic Interview to Discussion near the end.
    # Compare the persistent title area on both sides, excluding the guest itself.
    before = np.where((times > 4) & (times < offset - 17))[0]
    after = np.where((times > offset - 9) & (times < offset - 3))[0]
    if min(len(before), len(after)) < 2:
        raise ValueError(f"{label}: shot change missing coverage")
    tops = images[:, :13]
    ref = np.median(tops[before], axis=0)
    shot_delta = np.abs(np.median(tops[after], axis=0) - ref).mean()
    before_noise = np.median(np.abs(tops[before] - ref).mean(axis=(1, 2, 3)))
    changes = np.abs(np.diff(images, axis=0)).max(axis=3).reshape(len(views)-1, -1)
    # The staged Linux rehearsal camera sweeps red against fixed green and blue.
    # Ignore the animated background by tracking the actual fixture color.
    reds = []
    for sample in images:
        guest = (abs(sample[:, :, 1] - 100) < 15) & (abs(sample[:, :, 2] - 32) < 15)
        if guest.mean() >= .025:
            reds.append(np.median(sample[:, :, 0][guest]))
    guest_seconds = len(reds) * np.median(np.diff(times))
    guest_range = np.ptp(reds) if reds else 0.
    # Track a changing region occupying at least 2% of the viewport.
    moving = np.quantile(changes, .98, axis=1) > 1
    Image.fromarray(np.concatenate([views[before[-1]], views[after[0]]], axis=1)).resize((512,256)).save(directory / (label + "-shots.png"))
    row = {"files": len(files), "sizes": sorted(sizes), "duration": round(float(offset), 2),
           "nominalObservedFps": round(1 / np.mean(deltas), 2),
           "p99FrameIntervalMs": round(np.percentile(deltas, 99)*1000, 2),
           "maxFrameIntervalMs": round(max(deltas)*1000, 2), "movingSamples": round(float(moving.mean()), 3),
           "guestColorSeconds": round(float(guest_seconds), 2), "guestRedRange": round(float(guest_range), 2),
           "shotDifference": round(float(shot_delta), 2), "beforeNoise": round(float(before_noise),2),
           "secondsWithAllTones": round(matched.sum()*8192/48000, 2),
           "longestMarkerDropoutSeconds": round(worst_silence, 2) if worst_silence is not None else None,
           "peakDbBySource": dict(zip(("guest", "DJ", "soundboard"), db.max(axis=0).round(1).tolist()))}
    if sizes != ({(1080,1920)} if vertical else {(1920,1080)}): errors.append("Unexpected picture size")
    if offset < duration: errors.append("Output too short")
    if row["nominalObservedFps"] < 27 or row["maxFrameIntervalMs"] > 250: errors.append("Video cadence")
    if guest_seconds < 30 or guest_range < 120: errors.append("Staged guest picture")
    if moving.mean() < .5: errors.append("Moving picture continuity")
    if shot_delta < max(2, before_noise*2): errors.append("Shot difference")
    # Each one-second take fragment drops its trailing partial FFT window.
    min_mix_seconds = 50 if len(files) > 1 else 54
    if row["secondsWithAllTones"] < min_mix_seconds or worst_silence is None or worst_silence > 1:
        errors.append("Missing or interrupted audio markers")
    return dict(row, errors=errors)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    args = parser.parse_args()
    root = args.directory
    [take] = (root/"studio"/"recordings").glob("take-*")
    assert json.loads((take/"head.json").read_bytes())["state"] == "saved"
    [clip] = (root/"studio"/"clips").glob("*.mp4")
    lanes = {"recording-landscape": (sorted(take.glob("track-00*.mp4")), False, 60),
             "recording-portrait": (sorted(take.glob("track-01*.mp4")), True, 60),
             "clip": ([clip], False, 58), "stream": ([root/"received.flv"], False, 60)}
    report = {}
    for label, (files, portrait, duration) in lanes.items():
        try:
            report[label] = verify(files, portrait, duration, root, label)
        except Exception as e:
            report[label] = {"errors": [f"{type(e).__name__}: {e}"]}
        print(label, json.dumps(report[label]), flush=True)
        (root/"playback.json").write_text(json.dumps(report,indent=2))
    if any(result["errors"] for result in report.values()):
        raise SystemExit(1)


if __name__ == "__main__":
    main()

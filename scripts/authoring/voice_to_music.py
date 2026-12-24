"""Turn an isolated local hum or beatbox memo into editable Producer parts."""
import argparse
from array import array
from collections import defaultdict
from dataclasses import dataclass
import json
import math
from pathlib import Path
from statistics import median
import subprocess
import sys
import wave

RATE = 8000
HOP = RATE // 100  # Dynamics and onset times in 10 ms bins
DRUMS = {"kick": 36, "clap": 39, "hat": 42}
MELODIC = ("piano", "keys", "strings", "flute", "brass", "guitar", "organ",
           "bass", "808", "pad", "lead", "pluck", "bell")


def pcm(raw):
    samples = array("h", raw)
    if sys.byteorder != "little":
        samples.byteswap()
    return samples


def decode(path, ffmpeg=None):
    """Read a local PCM voice take, or ask an explicitly chosen local decoder."""
    if not path.is_file():
        raise ValueError("Choose a local audio file")
    if ffmpeg:
        result = subprocess.run(
            [ffmpeg, "-v", "error", "-nostdin", "-xerror", "-protocol_whitelist",
             "file,pipe", "-i", path.resolve(), "-map", "0:a:0", "-t", "120.1",
             "-ac", "1", "-ar", str(RATE), "-f", "s16le", "pipe:1"],
            stdout=subprocess.PIPE, check=True, timeout=90)
        return pcm(result.stdout)

    try:
        with wave.open(str(path), "rb") as wav:
            rate, channels = wav.getframerate(), wav.getnchannels()
            if wav.getsampwidth() != 2 or channels not in (1, 2) or not RATE <= rate <= 192000:
                raise wave.Error("Unexpected PCM format")
            if wav.getnframes() > 120 * rate:
                raise ValueError("Choose a memo up to 120 seconds")
            # Chunked box decimation. Bound memory independently of input rate.
            samples = array("h")
            remaining = wav.getnframes()
            while remaining:
                count = min(remaining, rate)
                block = pcm(wav.readframes(count))
                if len(block) != count * channels:
                    raise ValueError("Incomplete PCM data")
                for i in range(count * RATE // rate):
                    start = (i * rate // RATE) * channels
                    end = ((i + 1) * rate // RATE) * channels
                    samples.append(sum(block[start:end]) // (end - start))
                remaining -= count
            return samples
    except (EOFError, wave.Error) as exc:
        raise ValueError("Use a 16-bit mono/stereo WAV or supply --ffmpeg") from exc


@dataclass
class Event:
    start: int  # in hops
    end: int
    key: float
    level: float
    voice: str
    brightness: float = 0
    rise: float = 0


def features(samples):
    rms, edge = [], []
    for i in range(0, len(samples), HOP):
        x = samples[i:i+HOP]
        power = sum(s*s for s in x) / len(x)
        # First differences emphasize bright attacks and suppress low fundamentals.
        high = sum((b-a)**2 for a, b in zip(x, x[1:])) / len(x)
        rms.append(math.sqrt(power))
        edge.append(math.sqrt(high))
    return rms, edge


def pitch(x):
    """YIN cumulative mean normalized difference over one 50 ms window."""
    if len(x) < 400:
        return None
    scores = [1.]
    total = 0
    # Search the first deep trough, interpolating between integer lags.
    base = x[:256]
    for lag in range(1, 128):
        diff = 0
        for a, b in zip(base, x[lag:lag+256]):
            d = b - a
            diff += d*d
        total += diff
        scores.append(lag * diff / total if total else 1.)
        if lag < 9:
            continue
        l, m, r = scores[-3:]
        if m < .18 and l > m <= r:
            period = lag - 1 + .5*(l-r)/(l+r-2*m)
            return 69 + 12*math.log2(RATE / (440*period))
    return None


def phrases(samples, rms, edge, voice):
    gate = max(10, max(rms) * .025)
    # A 20 ms pitch hop leaves fast dynamics on the independent 10 ms clock.
    padded = array("h", [0]*200) + samples + array("h", [0]*200)
    readings = []
    for t in range(0, len(rms), 2):
        if rms[t] >= gate:
            key = pitch(padded[t*HOP:t*HOP+400])
            if key is not None:
                readings.append((t, key))

    def emit(group):
        first, last = group[0][0], group[-1][0]
        if last-first < 6:
            return
        start, end = first, last+1
        while start > max(0, first-2) and rms[start-1] >= gate:
            start -= 1
        while end < min(len(rms), last+3) and rms[end] >= gate:
            end += 1
        key = median(p for _, p in group)
        hz = 440*2**((key-69)/12)
        # Relative to a sine at the detected pitch, so high keys don't always
        # become the brightest or most distorted notes.
        sine = 2 * math.sin(math.pi * hz/RATE)
        ratio = median(edge[t]/rms[t] for t, _ in group)
        color = min(1., max(0., (ratio/sine - 1.) / 2.5))
        levels = [rms[t] for t, _ in group]
        rise = 0.
        if end-start >= 40:
            n = len(levels)//4
            early, late = median(levels[:n]), median(levels[-n:])
            if early < median(levels[n:-n]) < late:
                rise = min(1., max(0., (1 - early/late - .12)*1.5))
        level = sorted(levels)[int(.85 * len(levels))]
        yield Event(start, end, key, level, voice, color, rise)

    # Use consistent neighboring frames to reject transient octave errors.
    group = []
    for i, (t, p) in enumerate(readings):
        gap = group and t-group[-1][0] > 4
        if group and not gap:
            recent = median(k for _, k in group[-8:])
            if abs(p - recent) > .77:
                future = [k for j, k in readings[i:i+3] if j <= t+4]
                if len(future) < 2 or abs(median(future)-recent) < .70:
                    continue
                gap = True
        if gap:
            yield from emit(group)
            group = []
        group.append((t, p))
    if group:
        yield from emit(group)


def percussion(rms, edge, voice):
    # Energy and edge surges relative to the preceding 60 ms. Only one hit
    # per 70 ms, so the initial consonant and body stay together.
    starts = []
    gate = max(20, .05 * max(rms))
    for t, v in enumerate(rms):
        if v < gate or (starts and t-starts[-1] < 7):
            continue
        recent = slice(max(0, t-6), t)
        if v >= 2.3 * max(rms[recent], default=0) or edge[t] > max(
                .25 * gate, 3 * max(edge[recent], default=0)):
            starts.append(t)
    for t in starts:
        window = slice(t, t+6)
        brightness = sum(edge[window])/sum(rms[window])
        kind = voice or ("kick" if brightness < .43 else "hat" if brightness > 1.62 else "clap")
        yield Event(t, t+10, DRUMS[kind], max(rms[window]), kind)


def patch(name, events):
    """Map sung harmonic content onto existing editable synthesis controls."""
    sound = dict(name="Memo", instrument=name, wave="auto", touch=1, gain=.56)
    if name in DRUMS:
        sound.update(space=.03, punch=.3)
        return sound
    color = median(e.brightness for e in events)
    sound.update(harshness=round(.025+.14*color, 3),
                 cutoff=round(3200+9000*color), space=.16, detune=.2)
    if name in ("808", "bass"):
        sound.update(detune=0, space=0, cutoff=round(900+2100*color))
    if name in ("strings", "brass", "pad", "organ", "flute", "lead"):
        sustained = [e.rise for e in events if e.end-e.start >= 40]
        if sustained and median(sustained) > .05:
            sound["swell"] = round(median(sustained), 3)
    return sound


def transcribe(samples, *, bpm, mode="melody", instrument=None, tuning=1.,
               grid=0, transpose=0, trim=False, preset=None):
    if preset is not None:
        if (mode != "melody" or instrument or not isinstance(preset, dict)
                or preset.get("instrument") not in MELODIC
                or not isinstance(preset.get("notes"), list)):
            raise ValueError("Choose a melodic Producer Part JSON instead of --instrument")
        instrument = preset["instrument"]
    if not 30 <= bpm <= 300 or not 0 <= tuning <= 1:
        raise ValueError("Use 30–300 BPM and tuning from 0 through 1")
    if not RATE // 20 <= len(samples) <= 120*RATE:
        raise ValueError("Choose a memo of 0.05–120 seconds")
    rms, edge = features(samples)
    if mode == "rhythm":
        if instrument and instrument not in DRUMS:
            raise ValueError("Use kick, clap, hat or omit --instrument for classification")
        events = list(percussion(rms, edge, instrument))
    else:
        if instrument and instrument not in MELODIC:
            raise ValueError("Use --mode rhythm with a drum")
        events = list(phrases(samples, rms, edge, instrument or "piano"))
    if not events:
        raise ValueError("No clear notes detected. Try an isolated hum or --mode rhythm")
    peak = max(e.level for e in events)
    offset = events[0].start if trim else 0
    duration = (len(samples)/RATE - offset/100)*bpm/60
    if duration > 512:
        raise ValueError("Memo exceeds 512 beats at this tempo")
    # Reserve room for release without exceeding the native part bounds.
    # Stay below the duration limit when a fractional BPM is stored as f32.
    max_beats = 2*bpm if float(bpm).is_integer() else 2*bpm - .0002
    beats = min(512, max_beats, math.ceil((duration + .35*bpm/60)*8)/8)
    by_voice = defaultdict(list)
    for e in events:
        by_voice[e.voice].append(e)
    result = []
    for voice, group in by_voice.items():
        part = patch(voice, group)
        if preset is not None:
            # Let the patch keep its character while responding to the vocal.
            source = part
            part = dict(preset)
            color = median(e.brightness for e in group)
            part["cutoff"] = round(min(20000, max(40, float(preset.get("cutoff", 18000)) * (.8 + .4*color))))
            if "swell" in source:
                part["swell"] = source["swell"]
        notes = []
        for e in group:
            start = (e.start-offset)*bpm/6000
            if grid:
                start = round(start*grid)/grid
            if beats - start < .001 or (notes and start - notes[-1]["beat"] < .001):
                raise ValueError("Grid merges events or exceeds part length. Use a finer grid")
            key = e.key + tuning*(round(e.key)-e.key) + transpose
            if not 0 <= key <= 127:
                raise ValueError("Key outside MIDI range after transposition")
            if notes:
                previous = notes[-1]
                previous["length"] = min(previous["length"], round(start-previous["beat"], 6))
            notes.append(dict(beat=round(start, 6), key=round(key, 4),
                              velocity=round(.18 + .77*(e.level/peak)**.60, 4),
                              length=round(min(beats-start, (e.end-e.start)*bpm/6000), 6)))
        if len(notes) > 2048:
            raise ValueError("Exceeded 2,048 notes per part")
        result.append(dict(part, bpm=bpm, beats=beats, notes=notes))
    return result


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("memo", type=Path)
    p.add_argument("destination", type=Path, help="new directory for score JSON")
    p.add_argument("--ffmpeg", type=Path, help="local decoder for M4A, MP3, float WAV etc.")
    p.add_argument("--bpm", type=float, help="tempo in quarter notes per minute, default preset tempo or 120")
    p.add_argument("--mode", choices=("melody", "rhythm"), default="melody")
    p.add_argument("--preset", type=Path, help="melodic Part JSON from music-presets")
    p.add_argument("--instrument", choices=(*MELODIC, *DRUMS))
    p.add_argument("--tuning", type=float, default=1., help="0 preserves pitch, 1 snaps semitones")
    p.add_argument("--transpose", type=int, default=0, help="shift by semitones")
    p.add_argument("--grid", type=int, choices=(0, 1, 2, 3, 4, 6, 8, 12, 16),
                   default=0, help="subdivisions per beat, 0 preserves timing")
    p.add_argument("--trim", action="store_true", help="move the first onset to beat 0")
    args = vars(p.parse_args())
    destination = args.pop("destination")
    try:
        if destination.exists():
            raise ValueError("Choose a new score directory")
        if args["preset"] is not None:
            path = args["preset"]
            if not path.is_file() or path.stat().st_size > 512*1024:
                raise ValueError("Choose a native preset JSON file")
            args["preset"] = json.loads(path.read_text())
        if args["bpm"] is None:
            preset = args["preset"]
            args["bpm"] = float(preset.get("bpm", 120)) if isinstance(preset, dict) else 120.
        samples = decode(args.pop("memo"), args.pop("ffmpeg"))
        parts = transcribe(samples, **args)
        encoded = [json.dumps(part, indent=2, allow_nan=False) for part in parts]
        if any(len(data) > 512*1024 for data in encoded):
            raise ValueError("Part exceeds the native score size limit")
        destination.mkdir(mode=0o700)
        for i, part in enumerate(parts, 1):
            file = destination / f'{i:02}-{part["instrument"]}.json'
            with file.open("x") as out:
                out.write(encoded[i-1] + "\n")
            print(f'{len(part["notes"])} notes in {file}')
    except (OSError, ValueError, TypeError, subprocess.SubprocessError) as e:
        p.error(str(e))


if __name__ == "__main__":
    main()

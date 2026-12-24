"""Run with python3 -m unittest discover -s scripts/authoring -p test_voice_to_music.py."""
from array import array
import math
from pathlib import Path
import random
import sys
import tempfile
from unittest import TestCase
import wave

from voice_to_music import RATE, decode, transcribe


def quiet(seconds):
    return array("h", [0]*round(RATE*seconds))


def tone(key, duration=.35, energy=.5, overtone=.2, ramp=False, rate=RATE):
    samples = array("h")
    phase = 0
    for i in range(round(duration*rate)):
        t = i/rate
        f = 440 * 2**((key-69 + .14*math.sin(2*math.pi*5*t))/12)
        phase += 2*math.pi*f/rate
        env = min(1., t/.022, (duration-t)/.024)
        shape = math.sin(phase) + overtone * math.sin(3*phase)
        samples.append(round(18000*energy*env*shape*(.08+.92*t/duration if ramp else 1)))
    return samples


def melody():
    take = quiet(.1)
    for k, v in [(48, .25), (51, .47), (55, .9), (55, .33), (72, .8)]:
        take += tone(k, energy=v) + quiet(.15)
    return take


class VoiceTests(TestCase):
    def test_hummed_phrase_and_dynamics(self):
        part, = transcribe(melody(), bpm=120)
        notes = part["notes"]
        self.assertEqual([n["key"] for n in notes], [48, 51, 55, 55, 72])
        for i, n in enumerate(notes):
            self.assertAlmostEqual(n["beat"], .2+i, delta=.04)
            self.assertAlmostEqual(n["length"], .7, delta=.06)
        self.assertLess(notes[0]["velocity"], notes[1]["velocity"])
        self.assertLess(notes[1]["velocity"], notes[2]["velocity"])

    def test_legato_and_pitch(self):
        take = tone(57.27) + tone(58.27) + tone(64.27)
        notes = transcribe(take, bpm=112, tuning=0, transpose=-12)[0]["notes"]
        self.assertEqual(len(notes), 3)
        for n, k in zip(notes, [45.27, 46.27, 52.27]):
            self.assertAlmostEqual(n["key"], k, delta=.15)

    def test_crescendo_and_color(self):
        soft = transcribe(tone(60, 1.), bpm=98, instrument="strings")[0]
        loud = transcribe(tone(60, 1., overtone=.95, ramp=True), bpm=98, instrument="strings")[0]
        self.assertNotIn("swell", soft)
        self.assertGreater(loud["swell"], .55)
        self.assertGreater(loud["cutoff"], soft["cutoff"])

    def test_preset_and_timing(self):
        preset = dict(name="Stage", instrument="keys", detune=.4, notes=[], beats=8)
        part, = transcribe(melody(), bpm=120, preset=preset, trim=True, grid=4)
        self.assertEqual([x["beat"] for x in part["notes"]], list(range(5)))
        self.assertEqual((part["name"], part["instrument"], part["detune"]), ("Stage", "keys", .4))
        self.assertEqual(preset["notes"], [])

    def test_percussion(self):
        rng = random.Random(17)
        clap = array("h", (round(9000*rng.uniform(-1, 1)*math.exp(-i/330)) for i in range(800)))
        boom = tone(39, .1)
        tick = array("h", [5000, -5000] * 200)
        take = boom + quiet(.15) + boom + quiet(.15) + clap + quiet(.15) + tick + quiet(.2)
        parts = transcribe(take, bpm=120, mode="rhythm", grid=4)
        times = {p["instrument"]: [n["beat"] for n in p["notes"]] for p in parts}
        self.assertEqual(times, dict(kick=[0, .5], clap=[1], hat=[1.5]))
        self.assertEqual(len({p["beats"] for p in parts}), 1)

    def test_stereo_pcm(self):
        with tempfile.TemporaryDirectory() as root:
            src = Path(root)/"take.wav"
            stereo = array("h")
            for x in tone(62, rate=48000):
                stereo.extend((x, x//2))
            if sys.byteorder != "little":
                stereo.byteswap()
            with wave.open(str(src), "wb") as out:
                out.setparams((2, 2, 48000, 0, "NONE", ""))
                out.writeframes(stereo.tobytes())
            self.assertEqual(transcribe(decode(src), bpm=96)[0]["notes"][0]["key"], 62)

    def test_invalid(self):
        with self.assertRaises(ValueError):
            transcribe(quiet(1.), bpm=120)
        with self.assertRaises(ValueError):
            transcribe(tone(60), bpm=float("nan"))
        with self.assertRaises(ValueError):
            transcribe(melody(), bpm=60, grid=1)
        with self.assertRaises(ValueError):
            transcribe(quiet(121.), bpm=120)

    def test_cli_preserves_take_and_refuses_existing_folder(self):
        import json
        import subprocess
        script = Path(__file__).with_name("voice_to_music.py")
        with tempfile.TemporaryDirectory() as root:
            source = Path(root)/"test.wav"
            preset = Path(root)/"preset.json"
            score = Path(root)/"score"
            preset.write_text(json.dumps(dict(name="Soft", instrument="piano", bpm=90, notes=[])))
            take = melody()
            if sys.byteorder != "little":
                take.byteswap()
            with wave.open(str(source), "wb") as w:
                w.setparams((1, 2, RATE, 0, "NONE", ""))
                w.writeframes(take.tobytes())
            before = source.read_bytes()
            cmd = [sys.executable, "-B", script, source, score, "--preset", preset]
            subprocess.run(cmd, check=True, capture_output=True)
            output = score/"01-piano.json"
            data = json.loads(output.read_text())
            self.assertEqual((data["bpm"], len(data["notes"])), (90, 5))
            self.assertNotEqual(subprocess.run(cmd, capture_output=True).returncode, 0)
            self.assertEqual(json.loads(output.read_text()), data)
            self.assertEqual(source.read_bytes(), before)

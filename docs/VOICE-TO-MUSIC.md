# From a voice memo to an editable score

Record one melody with **Record voice** in Producer Dev. Hum one note at a time and leave a small breath between repeated pitches. For drums, record a separate pass with distinct low booms, handclaps or short ticks. Headphones help keep the backing track out of both takes.

The local authoring script reads a recording and writes a fresh directory of [native instrument parts](INSTRUMENTS.md). It uses Python 3.9+ and the standard library for Producer's 16-bit WAV files. It uses no speech adapter, account, network service or pretrained model. It never opens a microphone. The input take stays in place.

## Bring a melody into Producer Dev

Run from the repository root. Set `DEV_APP` to your Dev bundle and `TAKE` to the recorded WAV in your studio's `Editorial/Voice` folder. Choose new directory names for each take. The analysis command finishes before the native project is created.

```sh
BIN="$DEV_APP/Contents/MacOS"
python3 scripts/authoring/voice_to_music.py "$TAKE" Piano --bpm 96 --instrument piano
"$BIN/producer" music-project "$PWD/Piano study" "$PWD"/Piano/*.json
```

Open **Instruments** and check the pitches and phrase endings in **Piano roll**. Adjust the voice in Inspector. The script keeps the timing of the performance, including any rest at the start. The clip's original placement in a larger project is outside the WAV. To align several passes, record them against the same count-in and retain that rest.

For an M4A or MP3 memo, add `--ffmpeg "$BIN/ffmpeg"`. This uses the explicitly selected local decoder. Use a memo up to 120 seconds and 512 beats, with tempo between 30 and 300 BPM.

## Try another arrangement

To keep the factory sound while replacing its phrase, pass a melodic Part file. The importer uses the preset tempo unless overridden. It adapts the filter to the take and applies a measured swell to supported sustained instruments. Set `--transpose -12` to drop the melody by one octave.

```sh
"$BIN/producer" music-presets low-strings 96 > low-strings.json
python3 scripts/authoring/voice_to_music.py "$TAKE" Strings --preset low-strings.json --transpose -12
python3 scripts/authoring/voice_to_music.py "$DRUM_TAKE" Drums --mode rhythm --bpm 96
"$BIN/producer" music-project "$PWD/Ensemble" "$PWD"/Strings/*.json "$PWD"/Drums/*.json
```

- Use `--trim` to move the first event to beat zero. Leave it off for synchronized takes.
- Use `--grid 4` for sixteenth-note onsets or `--grid 3` for eighth-note triplets. Omit it to keep natural timing. A grid that merges hits is rejected.
- Use `--tuning 0` for fractional MIDI pitch, `0.5` for partial correction or the default `1` to snap to semitones. Each event has one representative pitch.
- In rhythm mode, omit `--instrument` to estimate kick, clap and hat on separate tracks. Set `--instrument kick`, `clap` or `hat` to force a single voice when recording one part per pass.

## What to check

The melody pass estimates pitch every 20 ms using a simplified [YIN difference function](https://www.ee.columbia.edu/~dpwe/e6820/papers/deChevK02-yin.pdf) at 8 kHz. It targets isolated voices around 64–1,000 Hz. It groups stable pitches and uses their relative loudness for velocity. Harmonic brightness above a pure tone influences filter and drive. A consistently rising level across sustained notes can drive the part's shared swell control. This is an approximation. It does not reproduce a singer's voice or retain every bend. Review fast grace notes, octave jumps, vibrato, glides and breaths. Chords and mixed songs are out of scope.

The rhythm pass uses a 10 ms energy envelope and first differences, inspired by [aubio's attack descriptors](https://aubio.org/doc/0.4.4/specdesc_8h.html). It separates hits at least 70 ms apart and estimates the drum from the brightness of the attack. Spoken consonants, close rolls and room noise can change the classification. Tempo is supplied by the author. No tempo inference is applied.

Run the generated-fixture tests with `python3 -B -m unittest discover -s scripts/authoring -p test_voice_to_music.py`.

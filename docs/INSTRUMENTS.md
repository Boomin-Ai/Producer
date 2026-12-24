# Instruments in the native timeline

This is a development feature. Use a fresh Dev studio for music projects. Earlier builds reject unknown project fields. Keep the whole studio including Editorial/Instruments and the original linked picture media. A flat WAV or an editorial clip list on its own does not carry note editing.

## Play and edit

1. Open Timeline and choose Instruments. Set the BPM for new patterns, then click a voice. Producer places two bars at the playhead on a free audio lane. If A1–A8 are busy it can use an empty adaptive lane from 8 down to 2. Lane 1 stays available for picture.
2. Select the part. Inspector → Sound chooses the voice and oscillator, tuning, filter, drive, envelope, balance and ambience. Auto uses the instrument's own oscillators. Selecting a waveform replaces that source and keeps the envelope and filter. Changes apply on release after the background render. Press play again to audition.
3. Inspector → Notes shows four beats per page. Pick an empty step to add a note, or click a chord repeatedly to cycle voices. The onset grid groups existing notes without flattening their timing. Audio retains clip gain, fades and automation.
4. With Instruments open, select an instrument clip. Mint marks on the ruler are its audible note onsets within the trim. Sync Motion is an explicit edit. It moves nearby Motion title starts to the nearest hit within 150 ms. For a linked composition, it updates size keys in the overlapping region instead. Ordinary captions and source footage keep their timing. Use Undo to revert and run sync again after changing the performance.

A layer named `hit-kick-spindle` opts into size automation from the selected kick. The convention is `hit-<instrument>-<suffix>`. Leave room for the pulse by setting the base size below the peak. The layer keeps its other animation channels. A dense result over 64 keys is rejected as one transaction. Split the Motion cue before retrying. A score can drive both orientations because timing lives on the common edit. These are editable keyframes, with no persistent background listener.

## Start with a sound

Choose **Instruments → Add instrument**. The ten sound families contain 70 tuned presets. **Basic voices** lists all 33 underlying instruments. Every preset places an editable two-bar phrase at the current tempo. The 18 phrases share a D minor progression, so you can line up a piano, bass and string section at the same playhead position. A drum part adds rhythm without changing the harmony.

To try another tone on existing notes, use **Inspector → Sound → Instrument → Preset**. This changes the voice, waveform, filter, touch, envelope, swell and ambience. It keeps your title, notes, tempo, tuning, gain, pan and channel dynamics. A modified tone displays **Custom**. The project stores the actual settings. A future update to the sound bank leaves the saved part intact.

Try **Strings → Rising violins** over **Pianos → Felt upright**. Hold a note and increase **Swell** to hear it build. Adjust **Attack** for the onset and **Release** for the tail. Change individual velocities in Notes to shape the phrase.

### Generate editable JSON in Dev

`music-presets list` writes a JSON array with each sound's ID, family, name, instrument, waveform and phrase. `music-presets SOUND_ID [BPM [TRANSPOSE]]` writes one Part JSON object. The defaults are 120 BPM and zero transposition. BPM can range from 30 to 300. Transposition shifts the notes by a whole number of semitones from −24 to +24. Apply the same shift to pitched parts to keep their harmony together.

```sh
producer="$DEV_APP/Contents/MacOS/producer"
"$producer" music-presets list
scores="$(mktemp -d)"
"$producer" music-presets felt-upright 96 > "$scores/piano.json"
"$producer" music-presets rising-violins 96 > "$scores/strings.json"
"$producer" music-presets deep-sub 96 > "$scores/bass.json"
"$producer" music-project "$scores/Overture" "$scores"/*.json
```

Agents can change the `notes` array and `beats` length before calling `music-project`. For instance, replace the starter pattern with a [voice memo melody](VOICE-TO-MUSIC.md), lengthen the held notes and set `swell` between 0 and 1. The default of 0 leaves the original sound unchanged. Higher values start each sustained note quieter and darker, then restore its full level and brightness by 88% of the note length. Notes up to 60 ms keep their attack, and notes of at least 240 ms use the full selected depth.

### Orchestra

Choose **Add instrument → Orchestra** or use a preset ID with `music-presets`. Keep `wave` at `auto` to use the [acoustic models](../crates/production-runtime/desktop/src/music/voice/orchestra.rs). Each part stores its notes and synthesis controls. The renderer needs no samples or downloads.

| Preset IDs | Basic voices | What to try |
| --- | --- | --- |
| `concert-violin`, `concert-viola`, `concert-cello` | `violin`, `viola`, `cello` | Spread the section with detune. Raise touch for staggered bow entries and vibrato. Add swell on long notes. |
| `concert-horn`, `concert-trumpet` | `horn`, `trumpet` | Vary velocity and harshness to open up the upper partials of the brass. |
| `concert-piccolo`, `concert-clarinet` | `piccolo`, `clarinet` | Shorten attack and release for a run. Leave a gap between detached notes. |
| `concert-harp`, `concert-pizz` | `harp`, `pizz` | Stagger chord onsets, then adjust decay and release to control ringing. |
| `concert-glock`, `concert-timpani`, `concert-suspended` | `glock`, `timpani`, `suspended` | Let the bell tail ring, slide a drum down, or layer soft cymbal strokes with rising velocity. |

For example, render two parts at a shared tempo in a Dev build. Use a fresh output directory each time.

```sh
scores=$(mktemp -d)
"$producer" music-presets concert-violin 144 > "$scores/violin.json"
"$producer" music-presets concert-harp 144 > "$scores/harp.json"
"$producer" music-project "$scores/Studio" "$scores/violin.json" "$scores/harp.json"
"$producer" music-master "$scores/Studio" "$scores/duet.wav" 0
```

## Author from a score

The native Dev executable accepts a fresh absolute output directory followed by one to fifteen JSON part paths. Paths below assume the repository root and an installed Dev bundle. The command creates an Editorial project. It will reject an existing destination. It does not start the camera, microphone or live output.

```sh
"$DEV_APP/Contents/MacOS/producer" music-project "$PWD/Last Train West" examples/music/*.json
```

Each file is one part. Musical time is in quarter notes. Use 30–300 BPM, up to 120 seconds and 2,048 notes per part. A note has a fractional MIDI key, onset, length, velocity and optional slide in semitones. For example,

```json
{
  "name": "Pickup",
  "bpm": 104,
  "beats": 4,
  "instrument": "808",
  "cutoff": 4200,
  "harshness": 0.24,
  "notes": [
    {"beat": 0, "key": 33, "length": 1.25, "velocity": 0.88},
    {"beat": 1.75, "key": 40, "length": 0.5, "velocity": 0.75, "slide": -7}
  ]
}
```

See [the score](../examples/music/) and [the renderer](../crates/production-runtime/desktop/src/music/mod.rs) for all fields and defaults. Attack, decay and release use seconds. Sustain is a level. The value -1 means patch default. Gain, sends, resonance, detune, harshness and velocity are normalized. Pan runs from -1 to 1. Cutoff is in Hz. The delay uses a dotted eighth. The space control feeds a damped four-line stereo network.

## Timing and storage

Each beat maps directly to round(beat × 60 × 48000 / BPM). There is no cumulative step rounding. Only the visual event rounds to the nearest timeline frame, then subtracts source-in and adds clip start. At 30 fps one frame represents 1,600 samples. At a 104 BPM downbeat on beat 40 the nearest picture frame is 692. End-exclusive duration rounds up to cover the final samples.

The optimized Rust instrument library renders a bounded score outside the device callback. The project stores scores against catalog IDs. An edit creates a new immutable audio source and swaps only the selected clip. Pending renders coalesce and stale results are rejected when the tab or revision changes. The existing PCM reader handles seeking and playback. The existing export graph reads the same stereo 48 kHz, 16-bit media. Synthesized assets skip the speech adapter. Keep generated audio with the project, including old takes needed for undo. Longer-term work includes reclaiming unreferenced takes, a streaming synth for live performance, MIDI input, tempo maps, portable score interchange and pitch transcription.

## Open-source research and decisions

- [Ardour tempo and meter](https://manual.ardour.org/working-with-tempo-and-meter/) distinguishes musical and audio time. Producer uses immutable sample positions for media and retains fractional beats in the score. A future tempo map can translate the same note events.
- [Hydrogen](https://hydrogen-music.org/documentation/manual/manual_en.html) separates the arrangement from detailed drum event properties. Producer keeps the arrangement in Timeline and velocity, length, pitch and slide in Inspector.
- [Surge XT](https://surge-synth-team.org/surge-xt/manual/technical-reference/) and [Faust oscillators](https://faustlibraries.grame.fr/libs/oscillators/) informed the separation of instrument, source waveform and timbre. [DaisySP](https://github.com/daisyaudio/DaisySP) demonstrates dedicated drum models. Producer uses its own Rust oscillator, noise, filtering, envelopes and percussion code. No third-party samples or presets are required.
- [Faust reverbs](https://faustlibraries.grame.fr/libs/reverbs/) and [FunDSP](https://github.com/SamiPerttu/fundsp) informed the small processing stages. The first release candidate should measure continuous playback, edits under load and cache growth independently of offline rendering speed.
- [LMMS preset guidance](https://github.com/LMMS/assets/blob/master/Presets/README.md) favors original, reusable presets. [FluidSynth](https://github.com/FluidSynth/fluidsynth) illustrates a possible future SoundFont path for expressive sampled instruments. [Basic Pitch](https://github.com/spotify/basic-pitch) is a candidate for audio-to-note imports, especially an isolated melody. Neither is bundled or running.

Run the DSP tests from the desktop crate with `cargo test --locked -p producer-music --lib`. Native tests use filters `music_timeline_` and `timeline::inspector::music::tests`. The demo is an original composition. Its recorded product demonstrations remain video clips. The instrument parts, titles and composition layers remain editable.

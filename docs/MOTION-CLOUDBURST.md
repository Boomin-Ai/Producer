# Cloudburst

A 20-second study at 96 BPM. A single blue drop falls toward a city, hits water at 5 seconds, and sends three waves through the score. The image almost disappears before the ensemble enters at 15 seconds. The last bars let the sound decay.

## Try it in Dev

From the repository root, choose a fresh project directory. Set DEV_APP to the new app bundle. The script adds the picture only to the new score, before opening the room.

```sh
BIN="$DEV_APP/Contents/MacOS"
export DEMO="$PWD/Cloudburst study"
"$BIN/producer" music-project "$DEMO" "$PWD"/examples/music/cloudburst/parts/*.json &&
python3 - <<'PY'
import json, os
from pathlib import Path
path = Path(os.environ["DEMO"]) / "Editorial/current.json"
project = json.loads(path.read_text())
assert not project["edit"]["titles"]
project["edit"]["titles"] = json.loads(Path("examples/music/cloudburst/motion-titles.json").read_text())
project["edit"]["name"] = project["project"]["name"] = "Cloudburst"
project["project"]["quality"] = "1080p"
path.write_text(json.dumps(project))
PY
"$BIN/producer" music-master "$DEMO" "$DEMO/Cloudburst.wav" 4
```

In **Timeline**, select **Cloudburst** and open **Layers**. Scrub to 10 seconds. Try taking the opacity of the near rain to zero, changing the drop's tint and adjusting the distant skyline. Each layer has its own keys. When a property has keys, edit the key at the playhead. The wordmark and sign-off are separate title clips.

The portrait and landscape renders share the same frame times. Switch to **Instruments** and solo a string part. In **Inspector → Sound → Instrument**, change the preset, then increase **Swell**. The onset gets quieter and darker while the held note grows toward its natural timbre. The notes and their placement stay intact. See [the preset guide](INSTRUMENTS.md) and [turning a recorded phrase into notes](VOICE-TO-MUSIC.md).

## What the renderer does

Skyline, rain and lens are reusable native layers. Their names, movement, overlap and timing in this film come from the example data. The GPU draws them procedurally. A lens tints the existing pixel, with a bright rim and stylized highlights. It does not trace refracted rays through a 3D city. For the difference, see [PBRT on dielectric transmission](https://www.pbr-book.org/4ed/Reflection_Models/Dielectric_BSDF).

[Garg and Nayar's rain study](https://cave.cs.columbia.edu/Statics/publications/pdfs/Garg_TOG06.pdf) and [Tatarchuk's city rain presentation](https://www.realtimerendering.com/advances/s2006/Tatarchuk-Rain.pdf) informed the use of different streak lengths, depth layers and reflected light. This is an artistic approximation. The scene has no footage dependency.

## What the score does

[Spitfire's explanation of dynamics and expression](https://support.spitfireaudio.com/en/articles/11816091-what-is-the-difference-between-dynamics-vibrato-and-expression) describes why changing volume alone can sound artificial. Producer's swell combines a smooth gain rise with changing harmonic content. Short hits keep their transients. [Smith's notes on virtual musical instruments](https://www.dsprelated.com/freebooks/pasp/Virtual_Musical_Instruments.html) describe ways to go further with resonance and excitation. These parts are synthesized. They do not require an orchestral sample library.

A hummed take supplies pitch and timing. The [YIN paper](https://pubmed.ncbi.nlm.nih.gov/12002874/) explains the pitch estimation approach. A single exposed melody works best. The importer does not recover a full arrangement or duplicate the singer's voice.

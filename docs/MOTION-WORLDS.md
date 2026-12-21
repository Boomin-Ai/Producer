# Author a reactive world in Producer

On Apple silicon, run `PC="/Applications/Producer.app/Contents/Resources/ProducerMotion/author/producer"` in Terminal. Keep every output folder fresh. No native compilation or private media is needed.

```sh
"$PC" reference world > Design.json
# Edit Design.json, then run these commands.
"$PC" set --scene Design.json Studio
"$PC" set-check Studio Proof
```

The first command returns a complete editable authorSet with a camera slot, a title, a title control and a moving rig. You can also use `node scripts/producer.mjs` from the repo with PRODUCER_DEV_BINARY set to the absolute path to the Producer executable. Keep the complete JSON object. Give id a unique lowercase slug such as sample-world. Keep the first look named host. Change both controller.fields.title.input.default and looks[0].layers[1].content.value to the same string. Set the title and camera border ink colors using #RRGGBB. Each look layer has landscape and vertical rectangles [left, top, width, height], normalized from the top left and contained within 0–1. The live camera uses content.source camera. Its style.radius is measured in pixels. The scene, camera slot and title remain separate. You can add looks with unique IDs and the same bound layer names.

The Studio directory contains design.json, a private room and a portable set. Proof/frames holds both orientations and Proof/timing.json measures synthetic rehearsal. Inspect both compositions before refining. Use a new Studio and Proof directory for each revision.

## Compose the scene

Edit resonance.world in Design.json. A minimal replacement object follows.

```json
{
  "background": [0.04, 0.05, 0.08],
  "layers": [
    {"kind":7,"count":180,"seed":71,"x":0,"y":0,"z":0,"scale":1,
     "color":[0.36,0.75,1],"roughness":0.2,"spread":1,"twist":0.4,
     "speed":0.7,"glow":0.6,"signal":1,"amount":1.3,"target":8}
  ]
}
```

Layer order runs back to front. Use one to seven layers. The origin is centered with positive Y up and positive Z toward the viewer. At z=0 the landscape view spans about ±4.1 horizontally and ±2.33 vertically. The floor is near y=−1.53 in landscape and −1.21 in portrait. Portrait automatically compresses horizontal offsets and radial forms. Start with a dark background and leave room for the camera.

| kind | Geometry | Starting count at scale and spread 1 |
|---|---|---|
| 1 | Radial metal fins | 128–640 around a radius of 2 |
| 2 | Towers with lit windows | 24–75 across the width |
| 3 | Rain or particles | 600–800 |
| 4 | Petals | 32–96 around a radius of 2.5 |
| 5 | Concrete slabs | 7–24 |
| 6 | Liquid ribbons | 128–512 facets |
| 7 | Luminous arcs | 128–256 around a radius of 2 |

All layer fields are required except target. RGB arrays have three values in 0–1. Use integers for kind, count (1–800), seed (0–999), signal and target. x and y range from −6 to 6, z from −6 to 3. scale (0.02–5) affects height or thickness, spread (0–6) affects width, and both affect radial geometry. roughness is 0–1. Try twist 0–2 (allowed −10 to 10), speed 1 (−5 to 5) and glow 0.1–1.5 (0–4).

Each layer binds one input to one property. Multiply the input by amount (0–4). The result adds to the chosen value within its bounds.

* signal chooses 0 off, 1 mic voice, 2 bass, 3 music, 4 beat, 5 event, 6 guest or 7 cue.
* target chooses 0 procedural response (default), 1 x, 2 y, 3 z, 4 scale, 5 spread, 6 twist, 7 speed, 8 glow or 9 roughness.

Use signal 1 on at least one clearly visible layer for speech. Leave headroom for changes. A muted mic gives no voice response. See [stage controls](MOTION-RESONANCE.md) for shared gain, palette, lighting and event controls.

For a scripted virtual camera include world.path with 2–16 keys. Start at time 0 and increase strictly up to 600 seconds. Use x in −3…3, y in −2…2, z in 3…9 and fov in 35…80 degrees. Match the last pose to the first for a seamless loop. Omit path to use the standard camera moves. The host slot stays anchored while the virtual camera moves.

## Private live verification

Only with operator approval, run `"$PC" set-check Studio LiveProof --live host 30`. Supply a look ID and 3–120 seconds. This opens FaceTime and the default microphone and saves private landscape.png, portrait.png and report.json. Never commit these captures. Check both output rates, gaps, camera draws, microphone response and missed deadlines. This test does not stream or record the show.

## MCP

Use producer_reference with {"name":"world"} on either server. On serve-dev pass the edited object as design and a fresh slug to producer_world. It writes SLUG.world in the operator-selected output directory without activating devices. Run set-check on that folder from the CLI.

For a private recorded check, use `"$PC" set-check Studio Take --live-record host 10`. This opens FaceTime and the default microphone, writes both program tracks under Take/recordings, and reports measured frames and audio diagnostics. It never streams. Only use it with consent and sufficient disk space. Plain --live saves two stills and measurements only.

Set resonance.world.clock to "timeline" to scrub the choreography and camera with the Set Motion transport. The default "live" runs continuously. Microphone and event bindings remain live on either clock.

## Reuse a finished design

CLI reference names are frequency, after-hours, bloom, monolith and liquid-gold. For example, use `"$PC" reference bloom > Flowers.json`, change the ID and layers, then compile a fresh studio as above. MCP exposes the same content via `producer_reference` with `{"name":"bloom"}`. The designs contain no capture or local device assignments.

## Measure delivery

For a local comparison, create one subfolder per reference slug. In each, compile Studio and use the same fresh report name, for example `"$PC" set-check Studio Extended --live host 30`. Run one set at a time. From the repository, `node scripts/benchmark-worlds.mjs /path/to/parent Extended` prints a JSON summary and exits nonzero if any check fails.

The gate checks for unique observed frames within one frame of 30 fps over the sample, no repeated timestamps, no unobserved publications or gaps above 50 ms, no missed render deadlines or refused frames, camera draws, and a changing mic envelope. Trimmed audio overlaps are counted separately. It measures Program delivery, not monitor refresh or remote playback. A moving mic meter alone cannot identify the speaker.

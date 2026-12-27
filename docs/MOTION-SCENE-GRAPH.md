# Producer Render Graph • editable geometry

A Motion composition and a set's dimensional display now accept the same optional
`GeometryScene.graph`. A show picks the set's paired layouts. There is no new
timeline or additional playback thread. Old scenes omit the graph and continue
to use their authored transforms and materials directly.

## Try the reference

Use the bundled Dev CLI. The source checkout also works with
`node scripts/producer.mjs` and an explicit `PRODUCER_DEV_BINARY`.
All output folders must be new.

```sh
producer contract
producer reference gimbal > gimbal.json
producer reference gimbal-live > studio.json
producer set --scene studio.json Studio
producer set-check Studio Check
```

Use `producer_reference` with `name` set to `gimbal` or `gimbal-live` over MCP.
The former returns ordinary editable motion cues. Put its `motion` array in a
`producer.author/1` plan and preview or apply against the inspected digest of
a 30 fps timeline. The latter is a portable set design with a host disc and
source reflections. The default check imports the package, exercises paired
layouts with test pictures, and measures 180 paired frames after warmup.
Check the layout, misses and gaps in the report. A pass on fixtures does
not establish performance with a real camera, capture or streaming.

## Move between editorial and live

On a composition cue supply `world` and, for video, an ordered `inputs` array
of up to two video asset IDs. The existing Inspector camera page lets you
replace screen inputs and edit each driver's From and To values. Edits use
the same title operations as camera keyframes. Change signal topology in the
source plan. Geometry can use sphere, torus, panel and disc in both contexts.
GLB, [baked vertex clips](MOTION-BLENDER.md) and environment probes remain set-specific.

```sh
producer set Gimbal.produceredit Stage gimbal --timed
producer set WithVideo.produceredit CameraStage host-stage --timed --sources=camera --with-timeline --show
```

For geometry supply one composition with a world and optional overlapping 2D compositions. The stage gets
the geometry as its background and the composition layers as a full-size
overlay. Match each input in order with `camera`, `rtc-guest` or `screen`.
An unlit display uses `input: 0` on the object. A separate lit surface can use
`reflection: {"input": 0, "strength": 0.8, "spill": 0.5}` for the same slot.
Strength controls a view-dependent projection attenuated by roughness. Spill
adds diffuse color from four samples of the current video frame, weighted by
the surface normal and sample alpha. Both values range from 0 to 1. Omit spill
for reflection alone or set strength to zero for light alone. This approximation
uses no ray tracing or previous frames. A transparent or missing source leaves
the material unchanged. No recorded input or local file path enters the package.

## Use a linked studio

The portable package contains the scene and its role assignments. The local room
created with `--with-timeline` also carries a link to the editable source tab. The
original media must remain available on this computer. Edits to the source refresh
the display after save, including changes made with Undo. Other tabs keep their
own edits. A source that no longer fits the set keeps the last working set in place.
The link does not replace a running broadcast or recording.

Use `--show` on a linked, timed 30 fps geometry edit to add a native **Show run**
tab. The five blocks are Stage, Host, Feature, Headline and Finale. Three blocks
use the same linked scene. Each starts at local frame zero and lasts the length
of the source. The host and headline cutaways each last five seconds. Drag their
edges on the timeline to change the timing. Select the source tab to edit its
composition. On the camera page, **Surface**, **Transform** and **Light** expose
the active object's controls and shared lighting. Selecting a driven field opens
the signal range instead of changing the overridden value.

With a camera connected, the private preview uses live role inputs. Select
**Recorded** on the camera page to inspect or replace the source clip. Export
uses the project media. Record a performance separately to retain the live
camera. Previewing or exporting does not start a stream. The CLI never opens a
camera during conversion.

`--timed` keeps gaps (including the time occupied by longer media), offsets and
original starts. Up to 16 simultaneous composition layers share the stage. The
geometry clock follows its own cue and the layer clocks follow their individual
offsets. Use one geometry cue per source. Omitting `--timed` keeps compact
sequential badge conversion. Audio, ordinary clips and unrelated text stay in the
edit. An ordinary video on the show timeline covers the private preview while it
is visible. Check eligibility for Program before using cues or media on air.

## Driver data

```json
{
  "version": 1, "duration": 4, "looping": true,
  "nodes": [
    {"id":"pulse","op":"sine","cycles":2,"phase":-0.25},
    {"id":"return","op":"invert","a":"pulse"}
  ],
  "bindings": [
    {"signal":"pulse","target":"orb","property":"emission","from":0.05,"to":0.8},
    {"signal":"return","property":"lightBlue","from":1,"to":2.3}
  ]
}
```

Duration is in seconds. Non-looping graphs hold the endpoint. `time` is normalized
progress. Sine phase is in turns. `keys` reads ordered `{seconds,value}` points
with linear, smooth or hold interpolation. Key values are in [0,1]. `add`
saturates at 1, `multiply` multiplies two inputs and `invert` returns 1 minus
its input. Use earlier node IDs for a and b. A signal can drive several
properties, each with its own range. Each property has one writer.
Object rotations are degrees. Omit target for light and ambient color
channels. The CLI contract lists exact limits under `sceneGraph`.

Limits are 128 objects, 128 signals, 128 keys per curve and 512 bindings.
The native renderer resolves IDs when preparing a scene, samples signals into
frame-local storage, then uses the same transformed objects for culling and
drawing. Seeking has no simulation history or mutable state shared by views.

Run `bash scripts/check-scene-graph.sh` on a Metal Mac for the reflection,
loop and seek regression. The test removes direct video before swapping
sources and exercises Metal and software rasterization independently.
Run `node --test scripts/authoring/*.test.mjs` and the desktop native tests
including `scene_graph_survives_title_set_show_switch_and_reopen` for authoring,
segment changes and serialization.

## Rehearse a set change with a media insert

Run the command below on macOS with a Dev bundle and the matching desktop
Rust test executable. Use a new output directory. It creates a disposable
local studio and saves uncompressed diagnostic frames there.

```sh
node scripts/check-scene-show.mjs "$DEV_APP" "$NEW_DIR" "$DESKTOP_TEST_BINARY"
```

The fixture uses the installed CLI to render Gimbal, map the recording to
a disc and reflective surfaces, seek from frame 135 back to 12, and create a
live set with a camera slot. It checks the geometry and portrait camera
against the source and checks that the recorded media hash stays private.
It writes a five-segment show in the isolated room and selects the Editor
desk to enable timeline preview. The existing native rehearsal checks both
orientations across a three-second MOV cutaway at 14 seconds and the return
to the show at 17 seconds. Inspect the logged sampled frame counts as well
as the switch positions. This test has no camera, network guest or broadcast
requirement. It exercises private playback. It does not export a live show.


## Native property manifest

`producer contract` and the `producer_contract` MCP tool expose `motionKinds`,
`motionProperties`, `sceneGraph.limits` and `sceneGraph.sceneProperties`.
The last list identifies properties that belong to the whole scene. Omit
`target` for those properties. Supply the object ID for every other driver.
Use the values from the installed CLI when authoring for a particular build.

The Rust contract supplies the layer list, keyable property ranges and driver
targets. The inspector uses those definitions directly. The CLI validates
against their generated copy in `scripts/authoring/native-properties.mjs`.
After a contract change, regenerate that file before staging the CLI. Check
it from `crates/production-runtime` with the following commands.

```sh
cargo run --locked -p producer-production-contract --example motion_properties -- --write
cargo test --locked -p producer-production-contract --example motion_properties
```

The manifest covers property names, target scope and ranges. The camera
profile, scene structure and limits such as the number of nodes still have
separate validation in the authoring layer and native decoder.

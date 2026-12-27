# Native stage authoring

Start with [World authoring](WORLDS.md) to make a 3D set using the native Dev renderer, CLI and MCP.


**Attention Is Currency · Forum** is a 20-second show with five linked
landscape and portrait layouts. **Summit** is a 20-second descent through
a 3D valley. Both use the same native scene compiler and show transport.
The Set defines the objects and the Show schedules the camera moves.

## Build a studio

From the Producer repository, set `PRODUCER_DEV_BINARY` to the absolute path
of the Apple Silicon Dev app's `Contents/MacOS/producer`. Use a new destination
for each build. The AIC recipes use the Apple command line tools to draw the
artwork with Core Graphics and Core Text.

| Build | Command |
| --- | --- |
| Forum with a local backing track and six covers | `node scripts/producer.mjs studio aic-five NEW_DIRECTORY /absolute/path/to/Lights.json` |
| Summit with a camera embedded in the valley | `node scripts/producer.mjs studio summit NEW_DIRECTORY` |
| Five 12-second segments without music | `node scripts/producer.mjs studio aic-five NEW_DIRECTORY` |
| The original two-minute Mint camera tour | `node scripts/producer.mjs studio native-mint NEW_DIRECTORY` |

For Forum, use the [20-second recipe](#forum-recipe) below.
The room is in `NEW_DIRECTORY/Project/room`. Keep the generated `Studio`
directory with its assets so you can inspect the scene and rebuild it.

## Program and private preview

Use **Set Controls** to play, restart or step through the show. The main
monitor switches to **Live program** and private timeline playback stops.
If the open editorial tab matches the show, its playhead follows Program.
Opening a different tab leaves the show running. You can inspect a still
by scrubbing, but private Play, Space and J/L wait until you pause the show
in Set Controls. Then press Play on the timeline to audition the edit.

Closing the Timeline panel stops private playback and returns the main
monitor to Program. Closing a tab also returns to Program if the remaining
tab is empty. You can select **Timeline preview** in the monitor with the
panel closed. These viewing changes leave the audience output untouched.

## Camera hotkeys

In **Set Controls → Edit set → Hotkeys**, choose **Use defaults** or select
a letter or arrow for each action. The picker identifies assignments you
would replace. Choose **Off** to unbind one action or **Clear all** to
remove all mappings. Choose **Save set** to keep the draft or **Discard
edits** to restore the saved bindings. Each Set has its own shortcuts,
shared by all of its movable camera layouts.

| Default keys | Movement |
| --- | --- |
| W / S | Fly forward / back |
| A / D | Move left / right |
| E / Q | Rise / descend |
| ← / → / ↑ / ↓ | Look left / right / up / down |
| J / L / I / K | Orbit left / right / up / down |
| R | Reset the camera |

With **Live program** selected, hold keys together to combine movements.
Hold Shift for four times the speed. Release the last key to save the pose
or press Escape during a move to cancel it. Text entry, the timeline,
the carousel picker and open dialogs keep their own keyboard controls.
Use **Save shot** to bookmark a pose or **Add camera cue** to time it.
An authored design can also supply bindings such as
`"cameraHotkeys":{"w":"flyForward","up":"raise","r":"reset"}`.

## Edit the scene

Start in `Studio/studio.json`. The editable source is `design.scene`. Producer
compiles both orientations when it saves the design and stores the source
revision with the room. For AIC, `Studio/set.json` is a snapshot of the
compiled Set. To change future builds, edit the builder or its input recipe.
For a change to a saved studio, edit the saved design and review the result
in both orientations before applying it.

| Scene field | How to use it |
| --- | --- |
| `version` | Use `1`. |
| `clock` | Use `live` for continuously moving materials or `timeline` to follow show position and pause with it. `layout` drives geometry camera keys from transition progress. |
| `objects` | Assign stable IDs to 1–128 objects. Each has a `render` description and optional `properties` and `inputs`. |
| `views` | Key each view by the matching look ID. Set `output` to the final object. Use `inputs` to reroute an object and `overrides` to change an `object.property` for just that look. |

A `parameters` object shares values without drawing a pass. A `surface`
object uses WGSL and can bind up to four scalar property paths in `params`.
A `geometry` object contains a native mesh scene in `render.scene`. Each
drawing object accepts up to two inputs, such as a source, image, layer
group or another pass. Each view can use up to eight passes. Producer
follows dependencies from `output` and rejects cycles.

Properties accept booleans, finite numbers and vectors of two to four
numbers. Use a pair such as `{"landscape":0.82,"vertical":0.93}` for
different framing in each orientation. Both values must have the same
type and vector length. The compiler resolves WGSL references such as
`{{deck.edge}}` separately for each output. See `graph.mjs` for the Forum
objects, input wiring and look-specific changes.

For example, this `editAuthoredSet` candidate changes the reflected image
strength just for the Guest look. Omit `look` to change the shared property.
Use `sceneObject` with an object ID and a complete replacement `value` to
change the object's inputs or render description.

```json
{
  "op": "editAuthoredSet",
  "id": "the-mint",
  "changes": [
    {"op":"sceneProperty","object":"floor","property":"reflection","look":"guest","value":0.65}
  ]
}
```

## Forum recipe

Choose `studio aic-five` with a recipe such as the following. The
`"sprint"` choreography selects **Attention Is Currency · Forum**. It keeps
the existing Set ID `the-mint` and Show ID `aic-mint`. Use a 20-second
48 kHz stereo PCM16 WAV. The five sections span 600 frames at 30 fps.
The timing is tuned to 54 beats at 162 BPM.

```json
{
  "music": {
    "choreography": "sprint",
    "file": "/absolute/path/to/music.wav",
    "board": "/absolute/path/to/Board.json",
    "bpm": 162,
    "phase": 0.047,
    "breaks": [0, 111, 200, 311, 511, 600]
  }
}
```

| Start | Segment | Set Controls and live inputs |
| --- | --- | --- |
| 0.00 s | Opening Bell | Edit the section line and headline on the host display. |
| 3.70 s | Q&A | The medallion displays the latest opt-in participant. |
| 6.67 s | Guest | Edit both names. The first RTC guest appears left of the host in landscape and below the host in portrait. An illuminated profile marks the empty seat. |
| 10.37 s | Brand Review | Edit the title, pause the show and choose a cover with the thumbnails or arrows. The focused picker also accepts ← and →. |
| 17.03 s | The Rant | The closing section and headline are independent of the opening. |

The board needs a `handle` string and six entries in `posts`. Each post has a
`date` string and numeric `number`, `views`, `likes`, `comments`, `shares`
and `saves`. Use a local `image` path relative to the board or an absolute
path. If omitted, the card uses a typographic design. An optional `caption`
appears below the picker. The builder copies up to 512 characters for each
post into `post-carousel.json` with the artwork digest. The picker uses
numbered slots when the index is missing.

The timed Forum edit uses six covers in a 3 × 2 atlas. Other authored Sets
can use 3–12 covers. Set `design.carousel.atlas` to the image asset ID,
`count` to the number of covers and `layouts` to the landscape and vertical
layout IDs in that order. Both layouts must sample the same atlas. Arrange
covers in three columns, filling each row from left to right. The paired
graphs share `stageLook.z` as the turn position. The two carousel passes
place the selected cover in front of its neighbors. A manual selection
wraps at either end and the next timed cue resumes automation.

## Summit valley

Build with `node scripts/producer.mjs studio summit NEW_DIRECTORY`. Select
the `summit` Set and play the `descent` segment of **Summit · The Descent**
(`summit-run`). The `ridge` look uses a 16:9 screen on the gatehouse for
the physical camera feed. Pause the show and recall **shot 3** to face
the display. Use **shot 2** for the valley overview or **shot 6** for
the landing target. Summit ships with the camera hotkeys above enabled.

The ball rolls down the valley, leaves the ramp, lands on the floating
target and settles after two bounces. `landscape.mjs` builds the terrain.
`course.mjs` generates the channel, supports, target and motion keys from
the same track profile. Scrub to about 6.5 seconds for the descent, 14.3
for the lip, 15.75 for the airborne view and 18.17 for the landing.
`valley.mjs` sets up the host screen, six saved viewpoints and 14 camera
cues. The native `terrain` object draws the geometry and the `sky` surface
combines that pass with the cloud texture. The timeline clock keeps the
moving ball and camera on the same frame when you seek.

Add `--detailed` after the destination to increase terrain resolution, tree
detail, grass coverage and road subdivisions, and enable the extra
sharpening pass. Both modes retain the same camera path and 600-frame
timing. They generate separate editable studios. The detailed version
requires more GPU headroom. When measuring paired playback, record the
editor window size as well as both output sizes. In Dev you can set
`PRODUCER_DEV_WINDOW_SIZE=760x460` without changing either 720p output.

Use `node scripts/producer.mjs studio summit NEW_DIRECTORY --detailed --flight-1080`
for the 20-second stress test. This samples a continuous camera spline into 301 cues and creates simultaneous
1920×1080 and 1080×1920 outputs. The camera races downhill, banks around
the landing platform, reverses uphill and sweeps back over the lake.
The standard descent keeps its original 14 cues.

The sphere samples an equirectangular probe baked at mid-course. The
lake uses a separate precomputed ridge horizon and basin depth field.
Tree and arch shadows are baked into the mesh colors. Regenerate the
studio after adjusting the terrain or sun to keep those effects aligned.

## Paired flight benchmark on Apple Silicon

From the repository root run `scripts/check-summit-flight.sh 600` for
30 laps. For a quick check use 20 seconds. This builds a small Objective-C
driver using the desktop Metal adapter. It generates the standard Summit
assets, translates the two fixed WGSL fixtures for Metal, and submits a
shared orbit camera and scene time for each pair of NV12 outputs. The
script skips late slots instead of replaying a backlog. It exits nonzero
for any missing pair. Check the callback gap statistics separately for
visible jitter even when all pairs arrive.

This isolates native graph execution. The Rust transport, shader compiler,
desktop compositor, camera feed, audio and encoder require separate app
tests. To save a silent proof, set `PRODUCER_FLIGHT_PREVIEW` to a **new**
absolute directory and run up to 20 seconds. Measure performance with
that variable unset.

`PRODUCER_GRAPH_MODE` selects a policy at launch. The default `live` can
reduce intermediate geometry to 7/8, 6/8 or 5/8 per axis. `studio` stops
at 7/8 and uses a tighter threshold for distant detail. `cinema` retains
full geometry dimensions and original indices. All three deliver the
requested output dimensions. The counters report latched tiers in order
from full resolution to 5/8. Private previews keep full detail. The
Summit recipe enables cinematic surface shading independently of the
quality policy. Regenerate older studios to opt in to the new material.

## Inspect a frame offline

Choose the matching generated room. Save one of the following requests
as `request.json`. Time is measured in seconds from the start of the
selected segment. This command uses synthetic host and guest inputs.

```sh
PRODUCER_NATIVE_ROOM_HOME=NEW_DIRECTORY/Project/room \
  PRODUCER_NO_AUTO_CAPTURE=1 PRODUCER_NO_AUTO_MICROPHONE=1 \
  "$PRODUCER_DEV_BINARY" --inspect-set-picture request.json NEW_OUTPUT_DIR
```

This request samples the airborne camera in Summit.

```json
{"set":"summit","show":"summit-run","segment":"descent","time":15.75}
```

This request samples Opening Bell in Forum at 4K. The saved PNGs measure
3840 × 2160 and 2160 × 3840. The receipt lists the native dimensions and
camera pose. The live canvas dimensions stay unchanged.

```json
{"set":"the-mint","show":"aic-mint","segment":"opening-bell","time":2.4,"resolution":"4k"}
```

## Direct the original Mint tour

The two outputs share one viewpoint. The room places its props separately for 16:9
and 9:16, so the host stays beside the medallion in landscape and above it
in portrait. The material animation continues while the show is paused.

1. Take The Mint to Program. In Set Controls, open **Viewpoint**. Drag to
   orbit, truck or look. With no custom hotkeys, focus the pad to use the
   arrows and W/S. **Dolly** moves the lens. **Lens** adjusts the vertical
   field of view.
2. Recall shots 1–4 for the front, left, right and elevated angles.
   Use **Save shot** to store a pose in any of six slots. Reset returns
   to the Set's authored view. Neither action rewrites existing cues.
3. Play the two-minute Show. The first move reaches the left shot at 5s,
   holds to 7s, travels right by 14s and comes home at 20s.
4. To edit a move, pause the Show, put the playhead on the desired frame,
   and use the Live Program monitor to position the camera. Choose **Add
   camera cue** or **Update camera cue**. For a new segment, start at 0:00.
   The saved pose belongs to the segment and repeats with it. Each occurrence
   on the Show lane keeps its own timing. Use two identical poses for a hold.

The live source stays connected throughout. Steering the virtual camera
does not move the physical camera. These controls appear on the main Set
Controller for native geometry and camera-aware fragment layouts. A field
of view of zero in the shader ABI leaves the authored camera in charge.
For a custom shader, see view.wgsl for how to construct rays from the shared
camera frame. The host and medallion are staged for front-of-set angles.
The camera has no collision detection.

### Build and open the tour

```sh
node scripts/producer.mjs studio native-mint /tmp/Mint
PRODUCER_NATIVE_ROOM_HOME=/tmp/Mint/Project/room \
  PRODUCER_DEV_OPEN_LOCAL_ROOM=1 PRODUCER_NO_AUTO_MICROPHONE=1 \
  "$PRODUCER_DEV_BINARY"
```

### Adjust the look

Pass a JSON file after the output path to set numeric controls from 0 to 2.
All default to 1. For example, use this recipe for a calmer shot.

```json
{"sweep":0.55, "roughness":1.35, "key":0.85, "reflection":0.8}
```

- **spill** scales reflected camera light on the fluted wall and metal.
- **key** and **rails** set the overhead key and light strips.
- **exposure** sets the visible camera level. Use the same Camera input
  for the light probe and the host when switching devices.
- **metal** controls specular highlights. **relief** scales the die normals.
  **sweep** changes the speed of the medallion turn and key sweep.
- **reflection** controls deck reflection strength, capped at 1.5.
  **roughness** controls the blur. **bloom** controls lens scatter.

These are compile-time material controls. graph.mjs sets the home framing.
build.mjs seeds the camera memories and native Show cues. Each build also
writes Studio/camera-run.json as a reference. The saved room and Editorial
timeline own subsequent operator changes.
die.m writes height in red, the type mask in green and the accent mask in blue.
The Metal graph evaluates the perspective cylinder intersection, relief normals,
camera return, glass edge, occlusion, mirror and lens in the live shot.
It uses local shading and screen-space reflections. It cannot reveal objects
outside the camera view or simulate additional light bounces.

### Verify the tour

```sh
node --test scripts/authoring/native-stage/*.test.mjs
node scripts/authoring/native-stage/verify.mjs "$PRODUCER_DEV_BINARY" /tmp/Mint /tmp/MintChecks
PRODUCER_NATIVE_ROOM_HOME="$(mktemp -d)" PRODUCER_NO_AUTO_MICROPHONE=1 \
  "$PRODUCER_DEV_BINARY" --benchmark-graph-studio /tmp/Mint/Project/room 60 --program
```

The tour test seeks to 5, 14, 2.5 and 20 seconds in that order, then compares
the actual image in both orientations with the home shot at the same time.
The light test uses controlled inputs in a private copy. It checks the wall,
coin, and four floor regions outside the camera image. The benchmark opens
the real camera. Check programPassed, cameraCadence and delivery gaps as well
as frame counts. A constant output frame count alone can hide a delivery stall.

## Five-segment run

`node scripts/producer.mjs studio aic-five /tmp/AIC-Five` builds a one-minute
Show on the same Set with six saved views. The five blocks are Opening Bell,
Q&A, Guest, Brand Review and The Rant. Each runs for 360 frames at 30 fps.
The native Show lane stores the timing for each block. The 42 cues reference
the camera and Stage controls together. The two compositions share the timing.
Pause on a frame in Live Program and open Set Controls → Viewpoint to edit.

The optional stageLook array stores key intensity (0–2), tint (0–1), iris
reveal (0–1) and an integer card selector. The first three interpolate with
the lens. Card changes are discrete. The paired shader graphs render the
active member before the floor, so the reflection follows the lens.

### Private audience check

Use the local CLI in the same room as the running app. Forward only a
moderated, opt-in event from a trusted adapter. This example is synthetic.

```sh
export PRODUCER_NATIVE_ROOM_HOME=/tmp/AIC-Five/Project/room
"$PRODUCER_DEV_BINARY" --request '{"op":"audienceJoin","set":"the-mint","platform":"demo","user":"example","message":"#producer","handle":"@ProducerDemo","avatar":"demo-avatar"}'
```

The latest unique participant occupies the Q&A seat. A repeat from the
same platform and stable user ID has no effect. Omit avatar for an initial,
or supply a local PNG asset ID or inline PNG. The engine does not fetch URLs.
Opt in to the small total with `"showCount":true` on a join. The demo uses
the handle and profile icon alone. The seat and deduplication state last
until reset or app exit. To clear both, use the following command.

```sh
"$PRODUCER_DEV_BINARY" --request '{"op":"audienceReset","set":"the-mint"}'
```

A connector for each chat service, moderation, voting and team scoring
are separate work. This command does not connect to a streaming service.

## Music-driven panel lighting in Dev

Add a music object to the optional JSON settings for `studio aic-five`.
The original five-segment version also works without music. A representative
23.7-second run uses this configuration.

```json
{
  "music": {
    "file": "/absolute/path/to/local.wav",
    "title": "Light show",
    "bpm": 162,
    "phase": 0.047,
    "breaks": [0, 90, 268, 446, 624, 711],
    "bass": 1,
    "air": 1,
    "chaseBeats": 2,
    "kickFrames": [90, 129],
    "snareFrames": [113]
  }
}
```

Supply stereo PCM16 at 48 kHz. The six breaks are frame numbers on the
30 fps clock. Use at least 30 frames per block and at most 4096 total.
The last break must coincide with the end of the recording. The two lists
of hand-marked drum transients are optional. Analysis measures the low
and high bands for each frame. The native two-input probe pass samples
the resulting RGB strip once per frame location, alongside the camera
light field. The panel pass reads three channels for bass, high transients
and chase phase. The clock uses segment position plus the backing offset.
Offline inspections use the graphic number to identify the segment.

Run locally with PRODUCER_DEV_OPEN_LOCAL_ROOM=1 and PRODUCER_DEV_SHOW_LISTEN=1.
The latter routes backing to the headphones in a private rehearsal.
With the same room selected, the command below plays the saved timeline.

```sh
"$PRODUCER_DEV_BINARY" --request '{"op":"playLocalShow","show":"aic-mint"}'
```

The admission check accepts one original unmodified A1 clip and exact show
offsets. Use Timeline Preview for changed clips and rebuild to retime the
lighting. Native Program backing stops during broadcast or guest sessions.
Use a private benchmark duration at least three seconds shorter than the music
to leave room for camera warmup and end guards.

## Glass wall in AIC Five

Generate `studio aic-five` with an optics-capable build. The vault and
gallery passes use the optional `// producer:optics/1` header on the first
line of a render/1 fragment. The four pure functions in
`desktop/src/render_graph/optics.wgsl` cover local half-ellipse intersection,
refraction to a diffuser, Fresnel reflections of studio lights and the end
fitting. The native compiler permits one call site per function. The optics
profile adds no texture bindings, external renderer or pass. Older compiled
rooms retain their original shaders. This uses local tangent planes on a
curved wall and analytic lighting. It does not trace arbitrary scene geometry
through the glass.

The four recipe controls are key, rails, glassDepth and spectrum in that order.
Recipe values run from 0 to 2. `glassDepth` sets the depth of the oval in
units of its half-width, using 0.38 + 0.32 × glassDepth. Set `spectrum` to 0
for one Stage hue, 1 for moving color groups, or 2 for a broader sweep.
The single-segment `native-mint` keeps its original metal wall.

## Five-segment walkthrough

Set `music.choreography` to `"walkthrough"` on an `aic-five` music recipe.
At 30 fps the 162 BPM reference arrangement uses a 0.047 second beat offset,
eight beats per chase and section boundaries `[0,268,535,891,1157,1422]`.
Use a 47.4 second 48 kHz stereo PCM16 WAV for those boundaries. The five
phrases span 24, 24, 32, 24 and 24 beats. The director marks in
`walkthrough.mjs` snap to the beat grid for matching phrase lengths and
scale proportionally for shorter or longer edits. Each handoff holds the
same lens, camera, hue and key with the iris closed. Moving surfaces use
the absolute track position so a segment change preserves their phase.

Use the top-level `tubeFill` setting from 0 to 2 to adjust the diffuser and
the light between tubes. Try 1.32 for a brighter continuous wall. The
walkthrough prelights marked kicks by five frames and snares by three.
The peaks land at the supplied frame numbers. Keep a single A1 backing
and rebuild the show after changing the track or the timing recipe.

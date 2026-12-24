# From source to a private Producer show

Build a new project for every revision. The CLI uses an empty rehearsal room and
never takes an edit to Program, opens a microphone, or reuses saved credentials.
Run these commands with the Dev authoring CLI. In a checkout use
`node scripts/producer.mjs` and set `PRODUCER_DEV_BINARY` to the absolute path
of the matching Dev executable.

```sh
producer studio init Source
producer studio physical Source House
producer studio screens Source Web
producer studio prepare Source House Web Studio
producer studio compile Studio Project
```

The physical and web steps can run independently. The last two work entirely
offline from prepared files. Use `Project` as a new private
`PRODUCER_NATIVE_ROOM_HOME`. Make a copy before opening if keeping a clean
benchmark. The top-level project holds the authored set, sequence descriptions,
room and display settings. The editable run in `Editorial/current.json` references
those layouts and stores its own occurrences, order and durations.

## What to edit

- Change the show, host, topics and cadence in `Source/rundown.json`. The order
  of segments defines the new run. A duration change needs prepare and compile.
  Update screens for new display copy, order or visual motifs.
- Set Controls edits the native lower third and talking points. Adjust an
  occurrence on the native timeline. An edit to the timeline timing does not
  rewrite the saved source recipe. To revise an opened room, use a new
  destination and preserve the original.
- Change display HTML, CSS, SVG or the time-sampled canvas in
  `screen.html` and `trace.html`. Install Chrome and provide
  `playwright-core@1.65.2` and `@hyperframes/sdk@0.10.65` in an authoring
  workspace. `PRODUCER_WEB_MODULES` accepts colon-separated project directories
  containing node_modules. Only render reviewed, trusted local HTML. The SDK
  applies edits to the source document before the offline browser captures
  each viewport. The browser blocks network requests. The HyperFrames-style
  seek event supports asynchronous work via `detail.waitUntil()`; arbitrary
  pages with independent timers, video playback or network services need
  their own deterministic adapter.
- For the optional offline worker set `BLENDER` to a local Blender 4.2 binary
  and `LIVE_TEST_FFMPEG` to FFmpeg. The bundled worker code is trusted. Edit
  the room recipe in `exchange.json`. The Cycles files contain meshes, lenses,
  lights and animated controls. Re-render from source to refresh the room,
  or use the editable .blend scenes with the same screen framing. The camera
  feed is composited over the prepared monitor glass in Producer. Reflections
  baked into the room do not retrace the camera or the web display.
- `Studio/studio.json` is the direct design source. Each named layer owns
  normalized landscape and vertical bounds. Change the layout rectangles,
  labels, controls, sources or timing and compile to a fresh destination.
  Keep source and .blend projects alongside the native set package. The
  portable package includes render assets and controls, excluding scripts.

## Cloth and motion

Set `"banner":true` on a rundown segment for the simulated cloth insert.
The physical step builds its armature, rail motion and fabric from
`Source/banner.json`. Opening the Guest segment plays 48 prepared frames and
then holds. The participant source sits above the insert. The seed scene,
transparent sheet and playback description are in `House/Banner`.
Re-run prepare and compile to select a different prepared insert. The live
renderer never loads Blender or executes the HTML.

## Frame sources

A frameSheet paint requires a PNG asset ID, column count, frame count, integer
fps and optional looping and vertical asset. The grid fills rows from the
top left. The final row may have unused cells. Playback samples directly at
the current set time, so a seek does not depend on preceding frames. Each
image is at most 4096 pixels per dimension and 16 MiB encoded. The combined
texture budget is 8,388,608 pixels per layout pair, including type. For
long nonrepeating scenes use the existing media or motion timeline.

## Rehearsing and editing

Start from the set controller in a local room with the show tab visible.
Press Play in Set Controls to follow Program on the timeline. This freezes the
admitted order and source cues for the run. The next block is prepared ahead of
its boundary when no imminent cue intervenes. Automatic transitions carry any
overrun onto the incoming block's 48 kHz clock. Operator jumps and restarts
have their own anchors. The media and graphics on the two monitors share one
sample time.

Pause in Timeline preview, deselect clips, then open Inspector and place the
playhead over a show block. Duration trims to the available source, and Order
moves that occurrence. Existing cues can be retimed. The timeline stores
changes independently of the library show. Restart from the controller to use
the revised order. Live linked playback accepts a local show without added
editorial media or titles. Review those overlays in private preview. Do not
assume a preview overlay will air.

For a trusted local agent session follow the opt-in procedure in
[LIVE-EDIT.md](LIVE-EDIT.md). Each inspection includes graph.registry,
graph.nodes and the current graph.shot. Copy its target object into a
property operation. For instance, trim the current block to 15 seconds at 30 fps
and inspect the result before committing it.

```sh
node scripts/authoring/live.mjs inspect "$ROOM" > before.json
node -e 'const {graph:g}=require("./before.json"); if(!g.shot)throw Error("Choose a show block");console.log(JSON.stringify([{op:"property",target:g.shot.target,change:{property:"duration",value:450}}]))' > trim.json
node scripts/authoring/live.mjs preview "$ROOM" before.json trim.json
node scripts/authoring/live.mjs apply "$ROOM" before.json trim.json
```

The protocol uses zero-based order and integer frames. Old runs acquire
stable occurrence IDs on structural edits. A preview leaves the document
unchanged. An apply against a stale session or revision is rejected.

## Measuring a live run on macOS Dev

On a rehearsal Mac with permission to use FaceTime, pass a fresh, device-free
studio to the Dev binary. This opens the physical camera and runs the native
Program compositor with an in-memory copy of the editorial timeline.
The measurement excludes the Rune window, encoder and external displays.
The harness does not record camera pixels or start streaming.

```sh
"$APP/Contents/MacOS/producer" --benchmark-graph-studio "$PROJECT" 150 --program > rehearsal.json
```

After a brief preroll, the harness measures a continuous interval. It repeats
the run in memory to cover the warm-up and final guard frames. A successful
run has 30 completed pairs per second of requested duration, matching timestamps
and revisions, no skipped or refused frames, no adjacent presentation or delivery
gap over 50 ms, matching camera draws in both outputs per observed block, and no
sampled timeline disagreements. Check the cuts array for **all** expected
segments. The first rendered landscape frame is the reference for cut errors.
Sensor cadence is independent. Inspect cameraCadence and camera separately
to distinguish a camera stall from a missed composite. A sustained output rate
does not imply a unique sensor frame on every tick.

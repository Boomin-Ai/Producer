# Native world authoring in Producer Dev

One JSON source describes the set and the camera run. Producer compiles it to
a versioned Studio with hashed assets and a separate editable timeline. During
playback the native Apple Silicon renderer reads only the package. Program
and portrait use the same world clock, shot, light and geometry.

For the local review use the supplied absolute path to the `producer` launcher.
In a checkout use `node scripts/producer.mjs` with PRODUCER_DEV_BINARY pointing at
the Dev studio builder and PRODUCER_WORLD_BINARY pointing at the native world-dev
executable. Maintainers provision this once via `scripts/build-world-dev.sh DIR`.

```sh
producer world contract
producer world check scene.json
producer world build scene.json take1
producer world verify take1
producer world still take1 look1 90
producer world capture take1 movies
producer world measure take1 60 report.json
producer world activate take1 current
producer world play current
```

Use fresh destinations for builds, frames and movies. Open look1/landscape.jpg
and look1/portrait.jpg to check frame 90. The MP4s use the same names. Space
pauses the paired preview. Arrows seek, Esc closes it. To revise a running
preview, build into take2 then activate take2 on the same alias. The viewer
reopens at the start. Previous take folders remain available. Only the alias
changes. The package verifier checks integrity against its local manifest.
Use local trusted projects. No microphones or cameras open in the review player.

### Multiple worlds in the desktop editor

After building two or more packages, use the full Producer Dev executable
as PRODUCER_DEV_BINARY and run the command below with a fresh destination.

```sh
producer world gallery Showcase elevated summit manhattan
producer world open Showcase
```

The open command launches the full Dev editor in a private local rehearsal
with automatic camera and microphone capture off. If this room is already
open, the command reports that state. Each package contributes
one scene with a set, a named show and its own 30 fps native timeline. The
editor opens both 1920×1080 and 1080×1920 outputs. Click a timeline tab to
scrub or play privately. Select its corresponding scene to move the Set
Controller to that world. This keeps private edits separate from Program.
The editable world recipes live under `Showcase/Sources`. Build a fresh
package from a revised recipe to assemble another studio. Gallery reads
the published package camera track. Local edits made in a package's
Project directory remain in that project.

### Measuring both outputs in the full editor

With the gallery open, run the following from the checkout. The probe drives
Program through all three sets and changes the active tab. Use an isolated
local gallery with no broadcast, recording or input devices.

```sh
node scripts/authoring/native-stage/world-desktop.mjs Showcase/Project/room cold summit manhattan-after-dark new-york-elevated
node scripts/authoring/native-stage/world-desktop.mjs Showcase/Project/room warm --warm summit manhattan-after-dark new-york-elevated
```

For each timeline, compare `complete` for paired Program output with
`monitorComplete` for both Rune surface handoffs. The latter measures
the editor accepting a frame before display scan-out. A cold switch from
private editing can miss the beginning on the monitor. The optional warm
run rehearses two seconds, restarts the same camera-only show, then counts
all frames of the new revision. Preserve both reports with their raw traces.
The standalone `world measure` command does not exercise the editor.

### MCP

Launch `producer serve-dev . .` inside your own draft directory. Send one
stdio JSON-RPC request per line. The selected folder limits where MCP can
install a new Studio. Call `producer_world_check` before `producer_world_build`.
Use `producer_world_gallery` with `{"slug":"showcase","worlds":["elevated","summit","manhattan"]}`
to assemble existing packages under that same draft directory.
In this example replace the recipe value with your own object.

```json
{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"producer_world_contract","arguments":{}}}
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"producer_world_build","arguments":{"slug":"take1","recipe":{"format":"producer.world/1","title":"Stage","id":"stage","duration":20,"nodes":[{"type":"box","size":[2,2,2],"material":"#682d1b"}],"camera":[{"time":0,"eye":[0,2,7],"target":[0,0,0]},{"time":20,"eye":[7,2,0],"target":[0,0,0]}]}}}}
```

For a check pass just `{"recipe":...}`. The 8 MiB request limit includes JSON.
To save from the CLI and check via MCP, pipe this into `producer serve-dev . .`

```sh
node -e 'console.log(JSON.stringify({jsonrpc:"2.0",id:5,method:"tools/call",params:{name:"producer_world_check",arguments:{recipe:require("./scene.json")}}}))'
```

### Recipe

* Required keys are `format:"producer.world/1"`, lowercase slug `id`, `title`,
  whole seconds `duration` (1–60), `camera` and some visible content.
  One unit is one metre. Y points up. Face toward +Z to look at a viewer
  placed at [0,0,10]. Keep coordinates between -1000 and +1000.
* Supply 1–128 increasing `camera` keys with `time` in seconds, `eye`, `target`
  and optional `fov` (12–110°, default 56). The camera tracks each point.
  A shape-preserving spline unwraps yaw and interpolates elevation, focus
  distance and field of view. Duplicate a pose at two times for a hold.
  The same position serves both outputs. Inspect the vertical framing too.
* See [CONSTRUCTION.md](CONSTRUCTION.md) for `nodes`, `materials`, optional
  integer `seed` and bake `fps`, local articulated motion and OBJ. Keep all
  batches combined within 128 objects, 64 MiB of unique clips. Use few distinct
  roughness and metallic combinations. See [SURFACES.md](SURFACES.md) for finishes.
* `light` accepts `night:true` for the moonlit sky and matching environment,
  `direction`, `color` (RGB floats 0–4), `ambient` (0–1), `haze` (0–1).
  Default day haze .0017, night .0025. Keep green light below .45 at night,
  above for day. A `lightingTracks` object maps lightRed, lightGreen, lightBlue,
  ambientRed, ambientGreen or ambientBlue to 2–128 [time,value] pairs each.
  Native smooth graph keys drive these, e.g. `{"lightRed":[[0,1],[8,3],[20,1]]}`.
* For scenery loaded as the camera travels, see [streaming districts](STREAMING.md).
  Keep moving parts, mirrors, light sources and shadow casters in the main scene.
* `panels` takes `{id,position,size:[width,height],rotation:[0,0,0]}`.
  The default `source` is `camera`. This input is live in Studio when bound.
  For a still that also appears in offline renders, use `"source":"billboard"`
  and set the recipe's top-level `billboardPNG` to the base64 contents of a PNG.
  All billboard panels share this image and center-crop to their aspect ratio.
  Camera and billboard can coexist in city worlds. Summit reserves the
  second input for water. Images are embedded in the editable package.
  Use at most 3 MiB and 4096 pixels per axis, with at most 8,388,608 pixels.
  For example, add these fields to an existing city recipe using Node.

  ```js
  recipe.billboardPNG = readFileSync('poster.png').toString('base64')
  recipe.panels = [{id:'sign',source:'billboard',position:[4,3,-6],
    rotation:[0,-22,0],size:[3,4]}]
  ```
* Put rigid travelling assemblies under `actors` to avoid duplicating vertex data.
  Each gets its own local `nodes` and optional `panels` plus a translation path
  relative to world origin. One native signal per animated axis moves every
  batch. Write an actor per independently moving part, or animate children
  within the actor using construction keyframes. Repeated identical actors
  can share clip digests. Use `position` for the initial translation.
  An optional `pickSize` defines a centred selection box.
```json
{"actors":[{"id":"express","position":[0,3,-90],"pickSize":[3,3,18],
 "nodes":[{"type":"box","size":[3,3,18],"material":"#b2b8be"}],
 "move":[{"time":9,"position":[0,3,0]},{"time":11,"position":[0,3,0]},{"time":20,"position":[0,3,90]}]}],
 "events":[{"target":"express","time":12,"duration":1.4,"by":[0,0,4]}]}
```
* To let actors collide, see [contact physics](PHYSICS.md). The `break-shot`
  example has two editable impulses on a carom table. Spheres, boxes and
  fixed planes share a deterministic bake, with no solver cost at playback.
  The `break-shot-live` example uses `livePhysics:true` for native 120 Hz
  sphere dynamics, spin and timed impulses during playback and seeks.
* Optional recorded `events` smoothly offset a named actor by a relative vector.
  For ballistic actors replace move with `"physics":{"velocity":[2,4,0],"floor":0.5,"gravity":9.81,"restitution":0.68,"drag":0.03}`.
  Floor measures the centre height at contact. Physics bakes at 120 Hz into
  bounded translation curves. Test a ray via `producer world pick scene.json '{"time":9,"origin":[0,3,40],"direction":[0,0,-1]}'` or MCP
  `producer_world_pick` with recipe and ray. Picking uses the authored bounds.
* Optional `base:"summit"` loads a reusable 2 km valley, rolling chrome ball,
  elevated channel and lake with the original 20 second simulation. Use
  `producer world course` to see the computed 3D ball coordinates every
  quarter second. Author a fresh route in `camera` and add your own geometry.
  The ball radius is 12.5 m and the course travels down -Z toward a target
  near [0,61,-650]. Water y=55. The gate at [86,264,545] holds the camera.
  There are about 18 free batches and 23 MiB free. Optional `forest` supports
  `seed`, `density` (default .194), `treeLine` and `detailRadius`. Use day.
  Detailed terrain is opt-in via `detailed:true` and more GPU intensive.

### What streams during playback

Each scene can address 128 batches and up to 64 MiB of unique compiled clips.
Across the two outputs and all passes, a revision can stage up to 128 MiB of
unique vertex clips. Both outputs can share the same clip by digest.
Keep static detail in spatial order within each batch. A roof block followed
by the next block gives better page bounds than alternating buildings across
the entire city. Use [mirror](SURFACES.md) for a horizontal reflective deck
or [contact physics](PHYSICS.md) for editable collisions.

Metal prepares the whole scene and static lighting once. Large static,
unrotated meshes can then use a private file of independently indexed pages
of up to 2,048 triangles each. The camera requests visible pages, hints at
nearby reads up to 18 metres beyond the frustum, and releases Metal buffers
after 13 consecutive visibility misses. In-flight commands retain their
buffers until completion. A hard camera cut may need to load cold data.

Small or moving objects stay on the normal drawing path. If the private
archive cannot be prepared, the original clip remains available. This saves
active Metal geometry storage during travel. It does not remove the scene
size limit, eliminate the initial read, or download districts over a network.

### File layout

Studio/world.json is the editable recipe. Studio/studio.json contains Producer
geometry, lighting and the set definition. Studio/camera-run.json contains
timed cues. Project/room holds the desktop timeline and editable set. Edit a
copy of the source and build a fresh revision to preserve any manual edits.
A paired performance report measures delivered frames. Encoded movie rate
alone cannot establish real-time performance.

### Recordable interactions

Declare an allowlist such as `"behaviors":[{"id":"advance","target":"express","duration":1.5,"by":[0,0,12]}]`.
Then run `producer world trigger scene.json advance 3.25 take3` or MCP
`producer_world_trigger` with recipe, id, time and slug. A new revision
records the accepted event and bakes its timing into the geometry graph.
Use take3/Studio/world.json as the source for the next command to accumulate.
The CLI accepts only declared actions. It does not subscribe to chat services.

### Start from the reviewed worlds

The gallery sources live in the repository as compressed JSON. To keep
the MCP context small, the example tool returns only a summary and camera keys.
Give an output name to extract the entire editable source locally. This uses
the same compiler as a blank world. No previously rendered footage is required.

```sh
producer world example
producer world example new-york-elevated chase.json
producer world example summit mountain.json
producer world example manhattan-after-dark rooftop.json
producer world example break-shot carom.json
producer world build chase.json chase-v1
```

MCP exposes `producer_world_example` with optional `id` for a summary and
`slug` for a new JSON file under the selected drafts directory. Send a compact
object to MCP when rebuilding. The transport limit is 8 MiB per request.

Camera routes have up to 128 control points and six manual recall slots.
Every two frames the compiler writes a show cue, with a final cue on the
last frame. Closing a shot never removes a manual project.

## Turning actors and timing light to audio

An authored actor can carry an optional `heading` array of pairs in seconds and
unwrapped Y rotation in degrees. For example `[[0,0],[1,32],[2,0]]` turns a
car into a bend and straightens it. Place parts in local coordinates. All
material groups turn about the actor origin and its pick box turns with them.
Sample frequently along the bend and reuse the move times for heading.
A maximum of 128 time boundaries is shared by translation and rotation.
This is authored movement. Simulated rigid bodies own their rotation.

An optional `emissionTrack` on a visual actor is a list of seconds and linear
emission values between 0 and 2. It applies to all the actor's parts. Group
the illuminated surfaces separately for independent musical accents. One
recipe can drive lighting, stage hardware and a timeline backed by local PCM.
Each scalar track is ordered and carries 1 to 128 entries.

Set `"cut":true` on a camera key at a positive even frame inside the run.
The previous pose holds for the intervening odd frame so no in-between lens
flies through the set. Leave it out for a smooth move.

## Wheelhouse · interactive native Dev preview

Build the Dev viewer with `bash scripts/build-world-dev.sh /path/to/bin` and
point `PRODUCER_WORLD_BINARY` to the resulting absolute `world-dev` path.
Use a fresh destination for every build and capture.

```sh
producer world example wheelhouse wheelhouse.json
producer world build wheelhouse.json course
producer world ride course
```

Hold W or ↑ to roll. Steer with A/D or ←/→. S or ↓ brakes and reverses.
Steering and balancing are independent. Tap Z or J to shift your weight left
and X or L to shift it right. Keep the dot in the mint band. The highlighted key
anticipates your roll speed. Holding it too long can tip the wheel the other way.
The simulation applies slope, turning force, weight shift and landing momentum.
If you fall, the rider returns to the last checkpoint. Switching to another window
pauses the ride until this window gets focus again.

Tap Space just before the striped lip to jump. Drag to orbit and raise the
camera, or use Q/E for yaw. Scroll to zoom between 1.3 and 6.5 m. C recentres. R returns to the last checkpoint,
Return restarts, and Escape closes the window. Interactive controls work only
while the standalone Dev viewer has focus. The same rider and camera drive both outputs at 30 Hz.
The solver advances four 120 Hz steps per frame. The demo driver follows the
course and jumps before gaps. To measure the automated rider and both outputs against real time, use
`producer world ride-measure course 20 report.json`. The clock starts after
a three-second warmup. A successful offline demo does not certify live FPS.

### Save and replay a ride

```sh
producer world ride course my-run.json
producer world ride-replay course my-run.json movies
producer world ride-demo course demo scripted-run.json
```

A new `producer.ride-take/2` records the independent weight channel. Older
`/1` takes replay with their original assisted steering.

The first command records your controls to a JSON take when you close the
viewer. Recording starts at time zero, including time spent standing still,
and stores up to the first 60 seconds. Choose a new file in an existing
directory. The viewer creates it exclusively and will not overwrite a previous
take. An explicit recording also disables automatic reload on a course switch.

Replay the take against the same course to render that input sequence to
`movies/landscape.mp4` and `movies/portrait.mp4`. Use a new or empty output
directory. The demo command drives the course automatically, renders both
movies to `demo`, and saves the scripted inputs to `scripted-run.json`.
Omit the JSON filename from either `ride` or `ride-demo` to skip saving inputs.

### Author a course

The editable example uses a `ride` block, with the actor IDs `rider` and
`wheel` and an ordered `rows` list. Each row holds x, y, z, half-width,
bank in degrees, and a bit mask. Flags 1, 2, 4 and 8 denote a gap following
this section, a checkpoint, a tunnel and the finish. Z must decrease.
An optional `ride.tunnel` object sets the orbit camera's interior limit at tunnel rows.
Use `radius`, `centerHeight` above the track and `clearance` from the wall, all in
metres. Choose a nonnegative clearance smaller than the radius.
Both actors use one clip each with an axle at [0, 0.32, 0]. The current
controller uses triangular road contacts and checkpoint recovery.
It does not collide with the decorative walls. Regenerate the course and
its contact rows together by editing ride-course.inc in the source library.
The regular desktop editor can open the world for its authored camera run.
Only the standalone native Dev player currently accepts game controls.

## Switchyard · local five-a-side paintball

Use the same Dev binary as Wheelhouse. The commands below use the Producer CLI
(`node scripts/producer.mjs` from the repo). Each build needs a new destination.

```sh
producer world example switchyard field.json
producer world build field.json field
producer world arena field
```

Click the field to capture the pointer. Return starts keyboard play. You play
one position with four teammates against five opponents. A hit eliminates a
player for the point. Win by clearing the other team or having more survivors
when the minute ends. Ties repeat the point. Two points win the match, then
the score resets after six seconds.

| Control | Action |
| --- | --- |
| WASD, Shift, C | Move, sprint forward, crouch behind cover |
| Mouse or arrows | Aim. If pointer capture is unavailable, drag to aim |
| Left button or Space, R | Fire and reload. An empty marker reloads automatically |
| B, Tab | Let ten bots play, cycle between first person, sideline and overhead |
| 1–5, 6–9 and 0 | Take a Tide or Ember position. The previous position goes to a bot |
| M, Esc | Mute effects, pause and release the pointer. Esc again closes |
| Return | Resume, or take a live position while spectating |

If you select an eliminated position you follow a survivor until the next
point. Losing window focus pauses the game. Click or press Return to continue.

### Direct the bots

```sh
producer world arena-roster field > players.json
# Edit individual players, keeping all ten entries in team order.
producer world arena-roster field players.json alternate-field
producer world arena alternate-field
```

Each script specifies a name, reaction time (0.05–1.5 seconds), aggression
(0–1), preferred X lane (−13 to 13 metres) and aim spread (0–0.2 radians).
Bots use visibility, navigation around bunkers, strafing, leading and reloads.
Edit cover in the recipe generator and regenerate the art and physical boxes
together. Changing only the collision list in a compiled recipe can misalign them.

### Record, replay and measure

```sh
producer world arena field my-round.json
producer world arena-replay field my-round.json my-movies
producer world arena-demo field highlights auto-round.json
producer world arena-still field frame-output 110
producer world arena-measure field 22 report.json
```

The simulation consumes ten sets of inputs at 120 Hz and advances once for
both cameras. The JSON take stores up to the first 60 seconds of active inputs,
including ownership changes and spectator cuts. Close the player to finalize a
recording. New takes can replay after roster changes on the same field and seed.
Replays use recorded decisions directly. The demo runs all bots for 22 seconds.
Both movie files include synthesized stereo game sounds. The scoreboard,
reticles and control prompts appear only in the local window.

These are local controllers in the native Dev player. Opening the world in the
desktop editor plays its authored camera route. Remote clients, matchmaking,
and the ability to control the game from the editor are outside this build.

### Package the players for this Mac

```sh
bash scripts/package-world-player.sh /path/to/bin course ride "Wheelhouse Balance Dev.app"
bash scripts/package-world-player.sh /path/to/bin field arena "Switchyard Dev.app"
```

Each bundle snapshots the Studio folder and shares the same player code. Use
a fresh output name to package a different roster. These are local Dev builds.

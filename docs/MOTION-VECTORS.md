# Editable paths and masks in Producer Motion

In a composition, open **Layers → + Layer** and choose **Vector path** or
**Path mask**. A new contour starts as a diamond. Select an anchor with
the arrows, click its coordinates, enter an X and Y separated by a comma,
then click **Apply**. Add an incoming or outgoing handle the same way.
Clear a handle's value to remove it. **Split edge** inserts a point halfway
along the segment following the selection, including the closing segment.
Splitting a cubic preserves its control curve. **Delete point** leaves at
least three anchors.

**Color** fills the path. **Accent** draws the centered stroke with round
joins. Set **Stroke** to zero for fill alone or select **Stroke only**
for an outline. **Path mask** keeps the content inside the contour across
all earlier layers in this composition. **Invert** cuts out the inside.
Layers above a mask draw normally. Use a separate composition to isolate a
masked group. Mask opacity controls the strength of the cut.

## Authoring example

Pass this cue array to the Motion authoring tool. The mask opens from
the center as the underlying curved emblem remains stationary.

```json
[
  {
    "id": "emblem",
    "start": 0,
    "duration": 60,
    "composition": {
      "layers": [
        {
          "id": "leaf",
          "kind": "path",
          "size": 0.24,
          "color": "#168D74",
          "accent": "#F0FFD3",
          "width": 0.045,
          "detail": 0,
          "nodes": [
            {"x": -1, "y": 0.7, "outgoing": [-0.95, -0.6]},
            {"x": 1, "y": -0.7, "incoming": [0.1, -0.5], "outgoing": [0.8, 0.3]},
            {"x": 0, "y": 0.65, "incoming": [0.6, 0.55], "outgoing": [-0.45, 0.8]}
          ]
        },
        {
          "id": "reveal",
          "kind": "mask",
          "detail": 0.08,
          "invert": false,
          "nodes": [
            {"x": 0, "y": -1},
            {"x": 1, "y": 0},
            {"x": 0, "y": 1},
            {"x": -1, "y": 0}
          ],
          "keyframes": [
            {"offset": 0, "size": 0, "easing": "ease"},
            {"offset": 0.7, "size": 0.5}
          ]
        }
      ]
    }
  }
]
```

Each layer has one closed contour of 3–32 nodes. Coordinates and optional
control pairs range from −4 to 4. The layer center is (0, 0), positive Y
points down and one unit equals the layer size times the shorter frame
dimension. Handles use absolute local coordinates. A missing handle falls
on its anchor. Self-intersections use even–odd fill. The renderer keeps
every anchor and flattens cubics into a shared budget of 64 segments.
Very complex curves can show facets when enlarged.

The native fields are `width` for stroke width and `detail` for feather
width, both measured in local units from 0 to 1. Set these explicitly in
compositions because the general layer defaults are both 0.5. Use
`strokeOnly: true` on paths and `invert: true` on masks. Position, size,
angle, opacity, stroke width and feather can be keyframed. A path without a pose retains its original anchors and handles. The separate `keyframes.path` animation
option moves a layer along a trajectory and leaves its contour intact.


## Animating a second drawing in Dev

Select a vector layer in the Inspector and choose **+ Pose** to copy its
anchors. **Base** and **Pose** select the point list you edit. They leave the
playhead alone. Set **Pose mix** to 1 to see the second drawing, or 0 to see
the base. Add keys using the diamond. Splitting or deleting a point edits
both lists so that the anchors stay paired. **Flat**, **Wash** and **Dry ink**
set the path texture. Mask layers support paired poses and omit the ink controls.

Supply a `pose` array in the same order and winding as `nodes`. The two arrays
must have equal lengths. Each anchor and both Bézier handles interpolate in
local space. The native `detail` channel now controls pose mix for this layer.
Existing feather keys become mix keys when a second drawing is added. Pose
layers use pixel antialiasing. The `brush` amount is static from 0 to 1.

This nine-frame blink works as a Motion cue. Start with a blank timeline
or give the cue a unique ID.

```json
[{
  "id": "blink", "start": 0, "duration": 9,
  "shape": "path", "color": "#151D25",
  "width": 0, "size": 0.26, "brush": 0.45,
  "nodes": [{"x":-0.7,"y":0},{"x":0,"y":-0.3,"incoming":[-0.35,-0.3],"outgoing":[0.35,-0.3]},{"x":0.7,"y":0},{"x":0,"y":0.2}],
  "pose": [{"x":-0.7,"y":0},{"x":0,"y":0.04},{"x":0.7,"y":0},{"x":0,"y":0.09}],
  "keyframes": [{"offset":0,"detail":0},{"offset":0.5,"detail":1},{"offset":1,"detail":0}]
}]
```

For generated drawings, `scripts/authoring/ink_rig.py` supplies a two-bone
arm solver, a damped follower, tapered cubic strokes and paired node
serialization. Bake the returned points into the layer and key the pose.
The solver runs during authoring. Interpolated poses do not enforce constant
bone lengths between keys. The saved timeline contains only drawing data and
frame keys and needs no Python runtime for playback.

## Skeletal and fabric animation in Dev

Run the rig author from the checkout with Node and Python 3. The JSON input
contains data only. Keep it with the project for future changes to joint
limits, pins, wind or timing.

```sh
node scripts/producer.mjs rig scripts/authoring/flag.rig.json > signal.json
```

Use the resulting `motion` array in an authoring plan at the same frame rate.
Preview the plan and apply it to a new timeline. In the Inspector, each
contour is a path with its own anchors, handles and pose keys. The rendered
project needs no Python. To change the underlying rig, edit the input file
and bake it again. Inspector changes to baked paths are local to that edit.

### Rig input

* `producer.rig/1` uses local integer frames and radians. The origin is
  the center of each output. Positive Y goes down. One thousand drawing
  units span the shorter side. Start offsets the shot on the timeline.
* List parents before children. A bone's `bind` is [x, y, angle] relative to
  its parent. Omit the angle for zero. Optional `limits` clamp rotation
  relative to bind. Keys are [frame, dx, dy, angle] with linear interpolation.
* IK goals target a three-joint chain with [frame, x, y] keys in drawing
  space. Bend is 1 or -1. Unreachable goals stop at the reach limit.
  Multiple goals solve in order. Joint limits take precedence.
* Each drawing layer has an id, color, 3–32 nodes and one weight map per
  node. Nodes use [x, y, incoming, outgoing] in bind space. Each optional
  handle is a pair or null. Normalized bone weights deform the node and
  its handles together. Up to 16 layers share a composition.
* A cloth layer supplies a grid, attachment bone, local origin `at`, and
  signed row and column spacing. The first row is pinned. Wind and gravity
  are accelerations. A gust uses amplitude and cycles per second. Collision
  circles use [bone, x, y, radius]. The XPBD solver uses three substeps per
  frame and six iterations per substep, with separate stretch, shear and
  bend compliance. This is a 2D surface with circle contacts. It does not
  solve self-collisions or model 3D garment volume.
* The solver samples forward once. The author groups results into spans
  of at most 12 frames, testing anchors and handles against the requested
  tolerance. Playback, export and seeking interpolate the resulting poses.
  At every cut the next span starts at the next solved frame.

### HD playback

For a short dual-view edit select 1080p and let Prepare HD finish before
scrubbing. The private picture cache is separate from the editable project
and the audio mixer. A changed pose needs new preview frames. Audio gain
and renaming can reuse the picture.

The following optional macOS command primes an existing studio on disk
using a local Dev binary, its FFmpeg, Python 3 and the matching contract.
Use a saved active timeline with offline native compositions and optional
audio, at 30 fps for up to 900 frames. Close the studio before preparing it.

```sh
cargo build --manifest-path crates/production-runtime/contract/Cargo.toml --locked --example motion_picture_key
export PRODUCER_PICTURE_KEY="${CARGO_TARGET_DIR:-$PWD/crates/production-runtime/target}/debug/examples/motion_picture_key"
export PRODUCER_DEV_BINARY="$APP/Contents/MacOS/producer"
export LIVE_TEST_FFMPEG="$APP/Contents/MacOS/ffmpeg"
node scripts/producer.mjs prepare-motion "$ROOM"
```

The command renders both outputs in an isolated temporary room, encodes
independent H.264 frames, checks the frame counts and picture identity,
and publishes a complete pair under the editor's cache lock. It reuses an
existing pair on a hit. It leaves a 2 GiB working reserve on new renders.
No media is added to the timeline. Studio preview is local and private.

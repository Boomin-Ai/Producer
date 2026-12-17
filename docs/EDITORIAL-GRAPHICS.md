# Editorial graphics in Producer

Drag a design from **Assets → Graphics** into the Timeline, or click it to place it at the playhead. Select that title and use **Text** for copy and placement, **Plate** for design, colors and bounds, and **Animate** for entry, exit and loop motion. The portrait view has its own placement. Aerie and Orbit have an independent **Animate dial** control.

| Design | Use | Framing |
| --- | --- | --- |
| Aerie | Location with a terrain dial | Left aligned, reserve the right third |
| Meridian | Street or travel lower third | Left aligned, reserve the right third |
| Orbit | Speaker with an orbital marker | Left aligned, reserve the right third |
| Beacon | Short corner label | Centered, two short words |
| Chapter | Section break | Centered over a topographic panel |

## Producer Motion on Apple Silicon (Beta)

For a standalone Codex or Claude Code workflow, [author a private story without rebuilding Producer](PRODUCER-STORY.md). The example reuses one transparent composition in the edit and as a manually confirmed Program cue.

Select a plain title or caption, then open **Inspector → Text → Producer Motion**. **Wind** draws a swaying seed head and individually reveals the letters. **Orbit** draws a moving constellation above the text. **Spoken** highlights the current word. **Still** removes the Motion design. A plate and a Motion scene are mutually exclusive.

The text, start, duration, and portrait placement stay editable on the timeline. Use **Accent** to change the graphic color. Select **1080p** in the Monitor and let the timeline sit idle for HD preparation on sequences up to 30 seconds. If preparation stops, use **Prepare HD**. The graphics cache and prepared HD movie are separate. Delivery uses the original media and the same transparent graphic frames as preview.

### Assistant example

In a title or caption operation use `style.motion`. For a 30 fps caption reading “Two stars collide” with a duration of 36 frames, the highlighted word changes at frames 0, 8 and 20 relative to the caption.

```json
{"design":"spoken","accent":"#86E6FF","label":"","beats":[0,8,20]}
```

Use one nondecreasing offset per word, inside the duration, with up to 64 words. An empty list uses equal spacing. Selecting Spoken in the Inspector looks for a matching transcript over the clip range. Check the timing indicator before assuming word sync. For `wind` and `orbit`, supply an empty list and an optional label of at most 48 UTF-8 bytes. Keep the copy short and check the narrow framing separately. Preview the draft before applying.

### Building and checking Motion

From the repository root, run `bash scripts/stage-motion-dev.sh "/path/to/Producer Dev.app"` on an unsigned staging copy before signing. This requires npm on Apple Silicon. The [native build](MACOS-BUILDS.md) stages the same pinned runtime automatically for release candidates. Use the normal Dev signing and verification steps. The bundle supplies a local Canvas worker. The signed app uses bundled scene code and passes structured data to the worker. No project script, URL or video path is executed by the worker. Changes to the bundled scene library invalidate the cached graphics.

For renderer tests, use a detached project with local media and an active Motion timeline. Choose a fresh proof directory containing `Editorial/current.json` for each revision, since verification reuses an existing movie in that directory. From `crates/production-runtime/desktop`, with `LIVE_TEST_FFMPEG` set to the bundled FFmpeg, run

```sh
export PRODUCER_MOTION_PROOF="/path/to/detached-room"
export PRODUCER_MOTION_HOST="/path/to/Producer Dev.app/Contents/Resources/ProducerMotion"
export PRODUCER_MOTION_ROOT="$PRODUCER_MOTION_PROOF/MotionCache"
cargo test --locked --offline word_beats_and_cache_scope
cargo test --locked --offline prepare_motion_edit -- --ignored --nocapture
cargo test --locked --offline verify_motion_edit -- --ignored --nocapture
```

Preparation checks both canvas orientations. Verification checks the output frame count, compares six seeks against continuous render and the compressed export, then times HD jumps and drags. Set `PRODUCER_PORTRAIT=1` to verify a portrait movie.

## Motion compositions and 3D Sets

Select **Assets → Graphics** to insert a starter or reuse a composition in the open project. A copy has independent timing and edits. Select its clip on the **Motion** lane. **Layers** controls the artwork and its keys, **Layout** controls placement, and **Animate** controls motion of the whole group.

For a 3D shot, mount a compatible Set, select a video clip for the screens, position the playhead and choose **Copy 3D Set to timeline**. Producer looks for the mounted landscape layout's geometry first. It can copy spheres, discs, rings and panels, lighting and camera paths. File meshes, environment maps, room paths and live camera references stay in the studio. An imported shot can bind up to two screens to project videos. Screen playback follows the Motion clip's time and holds the last available source frame.

In **Camera**, select a shot key or add one at the playhead. Adjust eye position, target and field of view. If the scene defines a portrait path, edit it separately. Astrarium demonstrates this with the same geometry in the Eclipse and Interview layouts. A timeline copy can use different camera timing from the live layouts. Editing the copy leaves Program untouched. Use Set controls to change a live 3D shot.

A 2D composition can also play once over Program. **Show on output…** arms the cue and **Confirm show** starts it. **Clear Motion** removes it. The Program audio mix stays unchanged. Previewing a draft or moving the playhead cannot issue a live cue.

### Assistant workflow

Inspect the timeline and keep the project ID, timeline ID and revision together. Use a title with `style.motion.design` set to `composition` and put the drawing data under `style.motion.composition`. A minimal example for a clip at least 31 frames long follows.

```json
{
  "design": "composition",
  "composition": {
    "seed": 73,
    "layers": [
      {"id":"sky","kind":"fill","color":"#FFF1C9","accent":"#FF9963"},
      {"id":"sun","kind":"disc","color":"#E43821","size":0.2,"width":1,
       "keys":[{"property":"y","at":0,"value":0.65,"easing":"ease"},
               {"property":"y","at":30,"value":0.3,"easing":"linear"}]}
    ]
  }
}
```

The contract accepts 1–16 uniquely identified layers and up to 64 keys per layer. Available primitives are `fill`, `sky`, `particle`, `flare`, `trail`, `burst`, `ring`, `disc`, `box`, `waves`, `ridge` and `grain`. Use integer clip-local frames and hold, linear or ease interpolation. Keep a single key per property and frame. For a world, `style.motion.world` carries the shared geometry scene and `style.motion.inputs` holds project video asset IDs. Use `preview_timeline` to inspect both orientations before passing the resulting `previewRef` to `submit_timeline` for review.

To check a detached composition, set the proof variables above and run `cargo test --locked --offline motion_check_delivery -- --ignored --nocapture`. This test compares an independent full-resolution seek at each composition's last, first and middle frames against the corresponding decoded export. Run again with `PRODUCER_PORTRAIT=1` for portrait. For playback checks, use a detached Motion timeline with sound, up to 60 seconds long. The following tests share the proof variables above.

- `cargo test --locked --offline motion_dual_monitor_offline -- --ignored --nocapture` checks the decoded stereo mix duration and signal, then plays the visuals on a silent clock. It reports both frame counts and elapsed time. Compare that time to the edit duration. A complete frame count alone cannot establish real-time playback.
- `cargo test --locked --offline motion_dual_monitor_transport -- --ignored --nocapture` requires access to a Mac audio device. It feeds silent monitor audio to the actual playback queue and checks that the audio clock runs with both views. Check audible synchronization separately in the private Monitor.

## Assistant authoring for title plates

Use the current project ID, timeline ID and revision from `inspect_timeline`. Preview the operations and submit them for review. Preserve any existing graph when changing the title text. To create a design from scratch, set `style.plate.graph` on a title. This example uses the title's fill and accent colors, a street image and a diagonal accent.

```json
{
  "design": "custom",
  "layers": [
    {"paint": "fill", "mask": "rect", "rect": [0, 0, 1, 1], "opacity": 1},
    {"paint": "street", "mask": "fadeLeft", "rect": [0.3, 0, 0.7, 1], "opacity": 0.8},
    {"paint": "accent", "mask": "slash", "rect": [0.8, 0, 0.15, 1], "opacity": 1}
  ]
}
```

Each rectangle gives left, top, width and height in fractions of the plate. Up to 16 layers composite in array order. A custom design requires at least one. Named designs use lowercase IDs and accept additional layers. Set `still` to true to freeze the dial. Paints include `fill`, `accent`, `white`, `black`, `sky`, `relief`, `street` and `rooftop`. Masks include `rect`, `ellipse`, `ring`, `slash`, `fadeLeft` and `fadeRight`.

## Rendering and verification

The portable renderer draws bundled textures and masks into a bounded cache of static RGBA surfaces. A separate point pass follows title time. The editor applies group opacity, scale, rotation and placement using the same motion curves as the text. Seek, playback and export all use this composition. Existing titles without a graph retain their earlier rendering path.

Plate graphs accept packaged artwork and structured layers. Use a Motion composition for a timed 3D Set copy. Both interfaces keep executable shader code out of project data.

Run the following from `crates/production-runtime/desktop` with the packaged FFmpeg selected through `LIVE_TEST_FFMPEG`.

```sh
cargo test --locked --offline -- --include-ignored artwork_motion_seek_export artwork_rotation_and_scale_seek artwork_independent_dial switch_overlay_graph bounded_custom_layers scoped_graphic_preserves
```

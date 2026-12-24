# Editable fabric bumper

This optional local worker creates an AIC banner for an animation layer in either output. The show uses an offline Cycles render for the cloth. At playback Producer samples a single transparent PNG by the same frame clock as the other layers. The worker needs Blender 4.2 and FFmpeg with PNG and tile support at authoring time only.

## Build from a recipe

From the repository root, set `BLENDER` and `LIVE_TEST_FFMPEG` to the paths of the two executables and choose a new output directory.

```sh
stage=scripts/authoring/stage
"$BLENDER" -b --factory-startup --disable-autoexec -t 3 \
  --python-exit-code 1 --python "$stage/banner.py" -- \
  --recipe "$stage/banner.json" --out "$PWD/banner-output" \
  --ffmpeg "$LIVE_TEST_FFMPEG"
```

The default recipe renders 48 frames at 30 fps and holds the last pose. The PNG contains eight columns and six rows of 336 × 136 RGBA cells in reading order. The first cell is Blender frame 1 and Producer frame 0. The cloth settles under gravity, so wrapping the last frame to the first would create a visible jump.

The editable scene is `banner.blend`. In Blender, start at frame 1 to repopulate the simulation cache. The armature sits ahead of Cloth in the modifier stack. Two bones follow the keyed left and right suspension handles through Copy Location constraints. A driver copies depth from the left handle to the right. The armature controls the hem and the solver controls the free body. Subdivision and thickness follow the solver. The packed jacquard image uses UV coordinates so the AIC mark moves with the fabric. See Blender's [cloth properties](https://docs.blender.org/api/4.3/bpy.types.ClothSettings.html).

## Adjust the motion

Each key in `banner.json` is `[frame, pinch, heave, tilt]`. Pinch moves both handles inward in metres. Heave moves the rail along the depth axis. Tilt raises the right handle and lowers the left by the given distance. Start in the bind pose and include a final key at `frames`. Changing `subdivisions` changes the number of vertices and therefore the total simulated mass at the same per-vertex `mass`. Adjust `bend`, `damping`, `folds`, and `pleatDepth` for the desired fabric.

## Use in a prepared studio

Use a copy of the prepared studio source and choose a transparent layer with enough room for the banner. Store `banner.png` as `assets/<sha256>.png`, assign the hexadecimal digest to `images.banner` in `studio.json`, and set the chosen layer's `style.fill` to the contents of `paint.json`. Keep the canvas bounds close to the source aspect of 336/136 in each orientation. The default sheet adds 2,193,408 texture pixels before reuse across orientations. Account for other prepared images and text within the texture budget. Rebuild into a new room with `producer studio compile BUNDLE NEW_ROOM`. Replacing an existing animation should also remove unused image entries.

## Verify

```sh
cd scripts/authoring/stage
python3 -B -m unittest -v test_banner
```

The pure tests check the recipe, topology, colour masks, winding, and raster bounds. With both executable paths exported, a separate integration test renders eight frames, reloads the saved rig, compares its solved and unsolved mesh positions, and decodes the packed sheet to check unique frames and alpha. Without those paths that test reports a skip.

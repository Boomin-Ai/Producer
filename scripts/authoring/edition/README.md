# Producer Dev sets and shows

Open **Library** in Producer Orbit Dev to install a set for manual use or a show with its own editable timeline. Use the Set Controller to frame a source and choose a look. The companion show uses those same layouts and live sources. Choose the Editor desk to adjust the order, length and cues. Starting a show changes the local Program. Streaming and recording are separate actions.

| CLI id | Set | Show | Try first |
|---|---|---|---|
| classic | Classic | The Daily Brief | Choose Full camera, change the masthead, then try a headline and the Jade theme. |
| screen | Screen Studio | Show Me How | Select Walkthrough, share a window and drag the camera position. Adjust the crop and zoom for the detail. |
| dialogue | Dialogue | The Hot Seat | Add a guest, adjust the two frames, change their order and replace a question. |
| mercer | Mercer Studio | After Hours | Vary the overhead wash and sleeve palette. Last call opens on the vinyl and pulls back to the presenter. |
| gallery | The Gallery | The Reveal | Try the detail view and label the sculpture in the Catalogue controls. |
| kitchen | Test Kitchen | Mise en Place | Write a recipe on the cards. Serve starts above the island. |

Three more templates, **kinetic**, **orchard** and **headline**, are 15-second motion pieces. Their library copies ship silent. The template generator can read a private 15-second, 48 kHz stereo PCM16 WAV for a separate local project. It derives a three-band response texture with transient emphasis, moves interior shot boundaries to nearby events, and adds one timeline backing clip. The response is analyzed at authoring time. Changing the file after import requires rebuilding the response to match. No recordings belong in this directory or in the application bundle.

## Build one

Use the native arm64 Dev executable and a fresh destination. The bundled CLI sets the executable automatically. In a checkout run

```sh
export PRODUCER_DEV_BINARY="/path/to/Producer Orbit Dev.app/Contents/MacOS/producer"
node scripts/producer.mjs studio edition kitchen /tmp/kitchen-review
node --test scripts/authoring/edition/*.test.mjs
```

The **room** directory contains an editable project. **set** is a portable authored set. **source** contains the design, content-addressed assets, timing and camera marks. The builder verifies the native studio round trip before installing cues. Reusing an output directory fails safely. The Dev packaging step in [stage-motion-dev.sh](../../stage-motion-dev.sh) builds the nine rooms and portable sets via [shelf.mjs](shelf.mjs) in a fresh unsigned app. It installs the paired templates before code signing. AIC stays separate.

## Authoring decisions

* A scene input such as `{"kind":"sourceLayer","id":"host"}` follows that layer's source in the active look. An explicit source stays fixed. The compiler resolves the layer when revising the scene. Both orientations use the same logical input. An XY pad pairs a horizontal position input with a vertical slider in the same section. Cue values remain numeric for both axes.
* Each interior is a four-wall mesh environment in metres. The route starts on the presenter, turns past the west wall, rear and east wall, settles over the foreground piece and returns to the starting pose. The 720 frames are split across five editable show segments. Six saved views per layout support manual operation. Both render targets share the same underlying geometry. Portrait has independent mounts for the presenter, card and foreground piece. Keep the camera inside the walls. Distant scenery is built for viewing through the windows.
* Edit the room geometry in [loft.mjs](loft.mjs), [cook.mjs](cook.mjs) or [museum.mjs](museum.mjs). The inspector operates on the authored controls. Mesh internals are compiled from source. The positions are in [interior.mjs](interior.mjs), and [architecture.wgsl](architecture.wgsl) grades the result.
* The private motion builder takes a local WAV in its settings file. Run `node scripts/authoring/edition/build.mjs orchard /tmp/my-new-spot settings.json` with `{"audio":"/absolute/path/clip.wav","title":"My clip"}`. The first 450 texels hold low, mid and high attacks. The remaining 450 store strike strength, accumulated motion and time since the last transient. A frame samples both halves using the same source position even after seeking. The exported `source/accents.json` lists detected transients and `source/rundown.json` gives shot boundaries. The presenter is off by default in the spots. Select Reveal for the fourth act or Always for a presenter overlay throughout.
* Lighting uses a warm/cool balance, ceiling accents, local contact shading, restrained reflections and a highlight compression curve. The reference points were [area lighting](https://docs.blender.org/manual/en/latest/render/lights/light_object.html), [display transforms](https://docs.blender.org/manual/en/5.0/render/color_management/displays_views.html) and [material roughness and metallic response](https://dev.epicgames.com/documentation/en-us/unreal-engine/physically-based-materials-in-unreal-engine). The shaders and meshes run through Producer's native graph and Metal. No external scene engine is required.
* [Apple's Metal performance guidance](https://developer.apple.com/videos/play/wwdc2023/10125/) informed the use of shared geometry and reuse of existing render passes. Confirm performance on target devices. The live benchmark measures delivered pairs, cadence and timeline follow. The portable set benchmark measures a single layout with synthetic inputs. An encoded movie's sample rate is a separate check.

## Reproduce checks

Run the portable benchmark with `"$PRODUCER_DEV_BINARY" --benchmark-motion-set /tmp/kitchen-review/set kitchen`. To check the live room, run `"$PRODUCER_DEV_BINARY" --benchmark-graph-studio /tmp/kitchen-review/room 24 --program` on a Mac with FaceTime access. This runs in a scratch copy with camera on and microphone off. No public output is started. The camera-coverage check expects a visible camera on both outputs in every segment. A clean screen-only layout can intentionally fail coverage. Check the actual layout, paired frame count and clock values separately. Projects with a backing clip reserve three seconds of the 15-second duration for startup and timing checks.

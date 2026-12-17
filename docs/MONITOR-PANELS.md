# Monitoring live sources while editing

Leave the main Monitor on **Live program**. Open its gear and choose **+ Add monitor**. Click the new monitor’s feed name to choose a camera or **Timeline**. Repeat for a second camera. A desk holds the main Monitor and up to three additional monitors. If the center is full, the next monitor opens in the right dock.

The main Monitor keeps the on-canvas editing controls. Recording and streaming follow Program even when the operator switches to Timeline preview. Use the feed menu to remove an extra monitor, or **Edit panel layout** to move it. The desk saves each monitor's route. On small windows the center can switch to tabs.

| Feed | Picture | What changes when you select it |
| --- | --- | --- |
| Program | Current composited output | Only this panel's view |
| Preview | Pending preview when available | Only this panel's view |
| Timeline | Active editor sequence | All Timeline monitors share a playhead and one audio transport |
| Source | The input before layout and compositing | Only this panel's view. Add or reconnect the device in Sources |

Program, Preview and Timeline each offer Landscape, Portrait or Both. Inputs keep their native aspect ratio. A camera's input picture may differ from the cropped, graded shot on Program. A missing source retains its saved identity until it returns or the operator selects another feed.

## Workspace commands

Use the existing workspace operation with the room's input IDs. The additional panel IDs are `monitor2`, `monitor3` and `monitor4`. Place a panel before assigning its feed. These commands change the desk alone.

```json
{"op":"workspace","command":{"action":"placeCenter","panel":"monitor2","index":null}}
```

```json
{"op":"workspace","command":{"action":"routeMonitor","panel":"monitor2","route":{"target":{"source":"camera"},"view":"landscape"}}}
```

The other target values are `"program"`, `"preview"` and `"timeline"`. The view values are `"landscape"`, `"vertical"` and `"both"`. The main Monitor keeps its existing Live and Timeline controls. Changing a viewer never requests a Take or starts a device.

## Reproducing the private macOS performance check

1. Use a local Dev build with the native engine and bundled helpers. Give each revision its own Cargo target directory. This avoids reusing a native archive across changes to the Rust and Objective-C interface.
2. Use a new, private fixture directory with a copy of the saved project in `Editorial/current.json`, its media paths redirected to private copies, and the authored Motion assets. Leave the timeline preview cache empty. Never point this test at an active room.
3. Set `PRODUCER_NATIVE_ROOM_HOME` to the fixture directory and `PRODUCER_DEV_MOTION_BENCH` to `screen`. An empty file named `multiview` in the fixture requests three moving 1920 × 1080 signals. Add an empty `grid` file to use the routed center panels instead of the comparison strip.
4. Run the app in a graphical macOS session with Metal and an audio device. Let each run finish before starting a build or another test. The window exits after the last tab. Use a fresh directory each time because `screen.txt` appends to the previous log.
5. Check for one completed play record per open timeline, `prepared=false`, both 1080p orientations, nonzero counts for all three extra feeds and the closing `done` line. Report source readiness timeouts and gaps alongside rates. The source index contains individual decoded or independently decodable samples. It does not contain rendered grades, transitions or whole timeline previews.

The screen test drives scrub, exposure, transform and crop operations through the editor. It counts the first draw submission of each unique frame. This is later than decoder publication and earlier than display scanout. Audio timing compares with the playback clock. Hardware capture, streaming and acoustic sync need separate checks. Use the same layout and inputs on both builds for a performance comparison.

### Graphics workload

Pair a clean pass with a separate Motion pass. Use the same source clips,
cuts, grades and transitions. For the Motion pass, cover the cut with an
editable composition, animated text titles and timed word-highlight
captions. Leave the underlying video visible. Use identical copies of
that project for the two builds.

After running both copies in the four-panel test grid, check the private
run directories locally with the following command.

```sh
python3 scripts/check-motion-playback.py "$BEFORE_MOTION" "$AFTER_MOTION"
```

The check reports counts and drag timings for each tab and rejects a
missing graphics workload or unmeasured input. Keep the raw logs for
frame pacing, audio clock and source readiness. Compare both scrub latency
and the fraction of requests drawn. Report differences in background load.
The drag test changes the underlying clip while the graphics stay visible.
Exercise text entry, title moves, keyframe edits, mixed group undo and
preview versus output separately.

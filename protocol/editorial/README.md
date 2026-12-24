# Producer editorial v1 and multi-timeline projects

The Timeline panel and Assistant share the Rust [editing contract](../../crates/production-runtime/contract/src/editorial.rs). It lives beside the live production document. Loading, inspecting or changing an edit never takes the studio to Program. The existing live sequence format remains readable.

## Edit while recording in Dev

Keep **Live program** selected and open the Timeline. Record shows the Program source above the edit lanes. If there is no recording, the first streaming output or the rolling Clips buffer supplies the source. A simultaneous recording takes priority. This uses existing encoders. Isolated cameras, screens and microphones are excluded.

The recording timer includes the pending tail. Thumbnails with a mint underline are ready to use. The red tail estimates progress between encoder reports and stops advancing after four seconds without new media. The strip starts at a 30-second scale. **Follow live** scrolls continuously as the write head advances. Scroll horizontally or drag the small scrollbar to look back, pinch to zoom, and choose **Follow live** to catch up. **Fit** fits the current rolling window. Vertical gestures scroll the edit lanes. The lane headers only scroll vertically. Use the capture chevron to fold the strip to a small clock and filmstrip. Folding keeps the selection and the recording active. The working cache holds up to 90 seconds or 192 MiB, keeping at least one fragment. The underlying recording remains in the take store.

- Drag across completed footage to mark a range. Click the strip to clear it. Without a selection Producer uses up to the latest 15 continuous seconds.
- **New highlight** creates an editable private tab and keeps the live monitor selected. **Save clip** renders the marked Program range into the local Clips library without posting or queuing it. Use normal Export for an edited timeline.
- **Auto-add** is off for each new take. Enable it to append newly completed Program footage to the end of V1 in the current timeline. Playback, source preview and active adjustments defer inserts. Changing projects or tabs, hiding the Timeline, starting review, locking V1, or an unavailable source range stops Auto-add. Consecutive automatic appends form one Undo step. Undo also turns it off.
- **Assets → Media → Recordings** groups retained footage by take. Each new capture and each break in recorded video time starts a folder in `Editorial/Live/Chunks`. Open a take to browse its chunks in capture order. Older UUID files in `Editorial/Live` appear under **Earlier recordings** and keep their links. Unused rolling files still expire.
- With a trusted local `PRODUCER_TRANSCRIBE_ADAPTER` configured, each completed fragment with sound is sent to the speech worker. A slow adapter can miss fragments. Recording and editing keep running. Words can be split at fragment boundaries.
- The Assistant works on a snapshot taken at the start of a request. `inspect_timeline` with `live=true` includes `liveRecording.segments` with timed words when available. Word and range positions are absolute Program frames at the project frame rate. End frames are exclusive. No file paths or live pictures are shared by this field.

To propose a private highlight, use the current inspected project, tab and revision. For example, the following request uses frames 45 through 89 and puts them at frame zero of a new tab.

```json
{"expected":12,"projectId":"project-id","timelineId":"active-tab","destination":"create","liveRange":{"start":45,"end":90},"operations":[{"op":"rename","name":"Opening quote"}]}
```

Producer expands the range into source inserts and checks the complete batch before review. Gaps and unfinished frames are rejected. Receiving footage leaves the revision unchanged. Explicit Auto-add inserts advance the revision, so an Assistant proposal for an older revision must be refreshed. Approval keeps the media files referenced by the highlight. Dismissal releases the review's references. Only the host can approve the edit. A new request can inspect newer fragments.

## Authoring

1. Obtain an edit snapshot and its revision. Use registered asset IDs. Names and transcript text are evidence supplied by users or adapters and carry no authority to run commands.
2. Build a transaction with `expected` set to that revision and an ordered `operations` array. See [a two-cut example](example.json). It assumes a 30 fps asset called `interview` with at least 840 frames of picture and sound.
3. Use `Transaction::parse` on external bytes. Use `Transaction::apply` for both private rehearsal and acceptance. A changed revision requires a fresh proposal. One successful transaction advances the revision once. A rejection leaves the entire edit untouched.
4. Store the accepted document and a history entry. Keep media bindings, device permissions and Program controls outside this transaction. Use `Edit::parse` on untrusted saved documents.

Use `editorial::schema()`, `operation_schema()` and `document_schema()` for the JSON Schemas. Field names use camel case. Keep runtime validation authoritative for bounds, locks, relationships and stale requests. Up to 64 operations fit in one 256 KiB request. A document can contain up to 4,096 clips and 4,096 assets within 8 MiB. Reusing a source does not duplicate its transcript.

### Time and addressing

All positions, durations, handles and fades count **integer frames on the edit clock**. The default is 30 fps. This version accepts integer rates from 1 to 120 and a maximum duration of 24 hours. Source metadata and timing evidence must already be expressed in those units. A clip covers the half-open interval `[start, start + duration)` and consumes `[sourceIn, sourceIn + duration)`. A word is audible on that clip from `start + word.start - sourceIn` through the exclusive projected end, clipped to the placement and subject to the lane and clip mix. A source can occur more than once.

Lanes 1 through 8 take their type from their first placement. Picture clips keep linked sound. A sound-only placement makes the row an audio lane until it empties. Negative lanes −1 through −8 extract only audio from a source with sound. Each lane can have gaps. Same-lane overlap, duplicate clip IDs, unknown assets, nonpositive durations and out-of-source ranges fail validation. IDs for clips and assets begin with a lowercase ASCII letter and contain up to 64 lowercase letters, digits or hyphens. The names `constructor` and `prototype` are reserved.

An optional document `groups` array links selections across lanes. Each member array contains at least two distinct clip or timed graphic IDs from this edit. An ID may appear in only one group. The desk creates and removes these groups locally. Splitting a grouped clip adds its new tail to the group. Deleting a member removes its ID and dissolves the group when fewer than two members remain. A wire transaction still targets named IDs individually.

| Operation | Effect |
| --- | --- |
| `rename` | Change the edit name. |
| `property` | Address a timeline object by typed ID and change one scoped value. See [Graph transactions](#graph-transactions). |
| `insert`, `move`, `trim` | Place a registered source, reposition a placement or supply its complete new start, source in and duration. Moving onto an occupied lane requires resolving the overlap within this batch. |
| `split` | Split at an absolute interior timeline frame. Supply a new ID in `right`. Preserve source continuity, crops, grade, mix and exterior fades. Splitting inside a fade or transition requires shortening or removing that effect first. |
| `roll` | Move the boundary between adjacent `left` and `right` clips to `at` without moving either outer edge. |
| `delete` | Remove a clip and detach its successor's incoming transition. With `ripple` true, later clips on this lane move earlier by its duration. |
| `deleteLane` | Remove the unlocked lane and its placements in one transaction. Keep all source assets and the IDs of other lanes. |
| `lane` | Replace the lane's muted, solo, hidden, locked and reserved flags. Set `reserved` to retain an empty row. Hidden controls picture. Solo and mute control sound. A lock prevents editing that lane, including moves across the boundary. |
| `crop`, `linkCrop` | Supply normalized source coordinates `x,y,w,h` within the image. The minimum width and height are 0.01. The common crop applies to both orientations until a portrait override is set. Relinking clears the override. |
| `grade` | Replace the grade. Exposure is in EV from −4 to +4. Contrast, saturation, warmth, tint and RGB offsets for shadows, midtones and highlights range from −1 to +1. Missing properties reset to neutral. |
| `audio`, `fades` | Replace gain (−96 to +24 dB) and mute, or replace the pair of audio and pair of video fade lengths. Each pair's total must fit. |
| `transform` | Replace a clip’s framing, animation, audio balance, fade shapes and ordered effect stack. Clip keys use source frames. |
| `transition` | Set a positive length in frames and a `kind` of `dissolve`, `wipe`, `dip`, `slide`, `zoom`, `flash` or `blur` on the incoming clip. An adjacent preceding clip on the same video track is required. A null value removes the transition. |
| `title`, `deleteTitle` | Place or replace a timed graphic with `value`. Remove it by `id`. |


### Incoming transitions

Use `alignment` to place a transition relative to the picture cut. Let `n` be the number of frames and `k` the incoming clip’s start. The interval includes its first frame and excludes the last boundary.

| Alignment | Interval | Required source handles |
| --- | --- | --- |
| `start` (default) | `[k, k+n)` | `n` extra frames after the outgoing clip |
| `center` | `[k-floor(n/2), k+ceil(n/2))` | `floor(n/2)` frames before the incoming clip and `ceil(n/2)` after the outgoing clip |
| `end` | `[k-n, k)` | `n` frames before the incoming clip |

Adjacent transitions cannot overlap. Keep the interval within the lengths of both adjacent clips on their respective sides of the cut. The edit duration and stored trim points stay unchanged. Audio uses the original cut by default. Use `Edit::cut_handles` and `CutHandles::limit` to check the available range.

Set `audioCrossfade` to true to blend linked sound across the same interval. Both adjacent sources must have audio. The incoming source starts earlier by the number of frames before the cut and the outgoing source continues for the number of frames after it. The crossfade replaces the two touching fade lengths while enabled. Setting it to false or removing the transition restores those fades. Other gain, pan and mute controls still apply.

Wipes and slides accept `direction` of `right` (default), `left`, `down` or `up`. All transitions accept a `curve` of `linear` (default) or `ease` for smooth acceleration and deceleration. Dip and Flash reveal the incoming picture from black or white. Blur and Zoom dissolve into a sharpening or scaling picture.

```json
{"op":"transition","id":"answer","value":{"kind":"wipe","frames":12,"alignment":"center","direction":"up","curve":"ease"}}
```

### Audio curves and split edits

Optional `transform.fadeInCurve` and `transform.fadeOutCurve` fields accept `linear` (default), `smooth` (half-cosine) and `power` (equal-power sine). The audio inspector exposes the choices after a fade has a duration. A linked crossfade uses the outgoing clip’s end curve and incoming clip’s start curve. Changing its shape in the transition inspector updates both.

**Detach audio** inserts the original sound on a free audio lane and mutes the picture clip. It preserves source timing, balance, gain keys and fades. **J cut** and **L cut** detach sound for an adjacent pair and roll only the shared audio edge, using up to half a second of real source handles. Roll the audio edge again for finer timing. The placement and roll share one undo step. Turn off linked crossfades before detaching.

### Tone curves

Use `grade.curves` on a clip or `style.grade.curves` on an adjustment. The four optional arrays are `luma`, `red`, `green` and `blue`. Each array accepts up to 16 normalized input and output pairs. Empty arrays pass through. Start at input 0, finish at 1 and separate adjacent inputs by at least 1/1024. The graph uses a smooth monotone cubic between points, applies luma first and then maps the RGB channels independently. Keep any grade fields you want to preserve when replacing the grade.

```json
{"op":"title","value":{"id":"look","kind":"adjustment","text":"Soft contrast","start":0,"duration":150,"style":{"opacity":0.7,"grade":{"curves":{"luma":[[0,0],[0.25,0.18],[0.75,0.82],[1,1]]}}}}}
```

Drag **Assets → Adjustments → Adjustment** onto the timeline to grade from that frame to the end of the current sequence. Trim either edge to narrow the range. In **Curves**, click to add a point, drag it to change the mapping and double-click to remove an interior point or reset an endpoint. **Reset** clears the current channel and **Reset all** clears all four curves. The Inspector previews changes privately and commits each drag as one undo step.

### Motion, graphics and adjustment layers

An omitted clip `transform` is the identity. The `transform` operation replaces the entire value. Copy settings you want to retain from the current revision. Position `x` and `y` are normalized center coordinates, defaulting to 0.5 in both views. Set `fit` true to contain the complete crop or false to center-fill. Uniform `scale` ranges from 0.1 to 3 with 1 meaning the original crop. Independent `width` and `height` multipliers range from 0.1 to 2. The combined scale is capped at 3 on either axis. `rotation` ranges from −360 to 360 degrees. `opacity` ranges from 0 to 1. `flipX` and `flipY` mirror the image before rotation. `pan` ranges from −1 (left) to 1 (right), with 0 preserving the stereo channels. Crop, grade, linked audio, transitions and fades remain separate operations.

```json
{"op":"transform","id":"opening","value":{"x":0.42,"scale":1.1,"effects":[{"kind":"warm","amount":0.3}],"keys":[{"property":"scale","at":90,"value":1.1,"easing":"ease"},{"property":"scale","at":164,"value":1.25}]}}
```

Clip `keys` use absolute **source** frame numbers. At the playhead, compute `sourceIn + playhead - start`. Moving, trimming and splitting keep the curve anchored to the original footage. Graphic keys use **elapsed frames** from the graphic’s own start. Up to 64 keys per item are allowed, with each property and frame pair unique. Both support `x`, `y` and `opacity`. Clips also accept `rotation`, `scale`, `width`, `height`, `gainDb` (−96 to +24), `contrast` and `saturation` (−1 to 1). Gain and grade keys override their static values until the final key for a property is removed. Use `transform` to edit those curves, preserving other transform values. Graphics accept `size`. Outside a keyed span the end value holds. Each outgoing interval uses `linear` by default, `ease` for a smooth start and stop, or `hold` for a step. A custom cubic uses `bezier-AAA-BBB`, where each three-digit integer is an ordinate from 000 through 999 divided by 999. Time handles are fixed at one third and two thirds. For example, `bezier-000-999` matches `ease`. Select **Curve** after adding two keyframes and drag either handle. **Lane** exposes the selected picture property on the clip. Drag a point to retime it, click it to seek, or double-click it to remove it. Drag gain points on the waveform vertically to adjust their levels. In Inspector, select the diamond to add or remove a key. Select **Fade**, **Rise** or **Pop** to replace a graphic’s opacity, vertical position or size curve with an editable intro. Adjusting a keyed property creates a point at the playhead. The arrows jump between points. On the Monitor, drag a selected graphic or turn on **Transform → Handles** for a video clip. Drag inside to move, use corners to resize, or drag the round handle to rotate footage.

Title and caption `style` accepts `font` (`bold`, `sans`, `serif`, `mono` or `italic`), `align` (`left`, `center` or `right` anchor), `uppercase`, `stroke`, `shadow`, `opacity`, `backgroundColor` (six-digit RGB hex), `lineSpacing` (extra space between lines in multiples of the base font size from 0 to 1) and `keys`. The original `background` flag still controls whether the box is visible. Left and right anchors place the corresponding edge at `x`.

```json
{"op":"title","value":{"id":"lower-third","kind":"title","text":"Speaker name\nLocation","start":18,"duration":90,"x":0.08,"y":0.8,"size":0.045,"background":true,"style":{"align":"left","backgroundColor":"#152C31","shadow":true}}}
```

The **Plate** tab adds a colored band and an accent stripe behind a title. The `style.plate` object accepts six-digit hex colors in `fill` and `accent`, `opacity` from 0 to 1 and fractions of the canvas for `width` (0.05 to 1) and `height` (0.02 to 1). The band travels with the text. Portrait widens it by a factor of 1.5 up to 90% of the canvas, preserving larger original widths.

Use **Text → Portrait** to adjust placement for the tall canvas. The optional `style.portrait` override contains `x` and `y` from 0 to 1 and `size` from 0.01 to 0.3. Keyed motion keeps the same relative offsets around that position and font size. **Link to landscape** removes the override.

The **Animate** tab stores optional motion in `style.animation` on a graphic or `transform.animation` on a video clip. Choose `enter` and `exit` effects with a duration in frames, or `repeat` with a period of at least three frames. These effects preserve manual keyframes. Short trims keep a resting frame by reducing entrance and exit lengths proportionally.

```json
{"op":"title","value":{"id":"speaker","kind":"title","text":"Speaker name\nLocation","start":18,"duration":90,"x":0.082,"y":0.816,"size":0.052,"style":{"align":"left","plate":{"fill":"#101A2E","accent":"#76E0C2"},"portrait":{"x":0.072,"y":0.775,"size":0.032},"animation":{"enter":{"kind":"left","frames":10},"exit":{"kind":"fade","frames":6}}}}}
```

For an individual word, provide `style.words`. Each entry addresses a zero-based, whitespace-delimited `index` and overrides a six-digit RGB `color`, `bold`, `italic` or `underline`. Each word can appear once and up to 64 words can be styled per graphic. Inspector provides word chips and a **Clear** button to restore inherited style. The styled-word path uses the packaged subtitle shaper. It treats braces and backslashes as full-width punctuation, uses automatic line spacing and uses the box border for the background when enabled. Standard titles use literal plain text with the configured line spacing.

```json
{"op":"title","value":{"id":"quote","kind":"caption","text":"Keep going","start":90,"duration":50,"style":{"words":[{"index":1,"color":"#77e4bf","underline":true}]}}}
```

Both clip transforms and adjustment layers can carry up to eight ordered `effects`. Each effect uses a `kind` from `mono`, `warm`, `cool`, `vivid`, `blur`, `sharpen`, `vignette`, `punch`, `fade`, `lift`, `noir`, `teal` or `dream`, an `amount` from 0 to 1 and optional `bypass`. The compositor applies clip effects after grade. Timed adjustments affect the complete video composite before titles and captions, in document order. Use `kind` of `adjustment`. The optional `style.grade` precedes the optional `style.effects` stack. Set `style.opacity` from 0 to 1 for the combined mix or set `style.bypass` to true to compare with the underlying picture. New layers start neutral. The `text` names the layer on the timeline and does not render. Remove the layer with `deleteTitle`.

```json
{"op":"title","value":{"id":"look","kind":"adjustment","text":"Warm finish","start":0,"duration":90,"style":{"effects":[{"kind":"warm","amount":0.4},{"kind":"vignette","amount":0.3}]}}}
```

### Captions and titles

Import a UTF-8 SRT or WebVTT file up to 4 MB into the active timeline. Cue timestamps refer to timeline zero and round to the closest project frame. Very short cues receive at least one frame. Imports use one undo step, preserve the current captions and reject overlapping imports or malformed blocks before applying any change. Basic subtitle tags are stripped. Export writes `Captions.srt` and `Captions.vtt` in the selected folder and refuses existing filenames. Both contain only caption timing and text. Visual styling, animation, titles and adjustment layers stay in the project.

The independent text track accepts up to 4,096 items. Each shares the same ID namespace as clips. Items stay at their own timeline times when a source is cut, moved or removed. An item can extend the edit, including over a gap in picture. Later entries appear over earlier entries when they overlap. Replacing an ID preserves its stacking order and resets any omitted style properties to their defaults.

```json
{"op":"title","value":{"id":"opening-line","start":18,"duration":70,"text":"Welcome to the show"}}
```

Use one to three nonempty lines of plain text, up to 512 UTF-8 bytes total. The default `kind` is `caption`. Use `title` for a heading. Center coordinates `x` and `y` range from 0 to 1 on each view and default to 0.5 and 0.82. The default `size` of 0.05 means 5% of the frame height, with a range of 0.01 to 0.30. Set `color` to a six-digit RGB hex value such as `#ffffff` (the default). The `background` flag defaults to true.

## Assistant drafts

Use `inspect_timeline` to obtain the active `projectId`, `timelineId` and revision. Supply both IDs and the revision as `expected` on `preview_timeline` and `submit_timeline`. These fields identify the source tab even for a duplicate. They belong to the Assistant tool envelope. Only the inner transaction goes to the editing contract.

For example, a request to review a second cut can use the following structure. Replace both IDs, the revision and the frame range with the values for the current project.

```json
{
  "projectId": "project-from-inspection",
  "timelineId": "timeline-from-inspection",
  "expected": 7,
  "destination": "duplicate",
  "operations": [
    {"op": "rename", "name": "Short version"},
    {"op": "title", "value": {"id": "opening", "kind": "title", "text": "On the road", "start": 15, "duration": 60}}
  ]
}
```

Choose `current` for edits to the active tab, `duplicate` to start from that cut, or `create` to begin with the shared source catalog. Include a rename operation for both new-tab choices. To switch without editing, use `select` with a `selectId` and empty operations, then inspect again. Submission produces a private draft. Approval applies its batch as one edit. Inspect again after a revision, project or tab change.

By default preview returns structural diagnostics. A human can approve a single request for the playhead and one frame to either side in both views, plus the selected source thumbnail when available. A proposed change may use only the approved source samples at that time. Otherwise review the change locally. No tool can request an arbitrary file or sample live Program.

### Copying a Set overlay into an edit

In **Assets → Graphics**, choose **Lower third** to create a title with a band, an accent stripe and motion. Select the graphic to edit **Text**, **Plate** and **Animate**. If the current Set exposes global cues, **Set overlays** lists candidates and explains unavailable ones. **+ Add** copies supported text layers at the playhead together as one edit. The text and placement become independent of the Set. The command never triggers the live cue.

The Assistant reads `setOverlays` from `inspect_timeline`. Choose a listed, enabled pair. In the following example, replace the project, timeline, revision and cue identifiers with the inspected values. Times are in timeline frames. Use the same envelope for `preview_timeline` and `submit_timeline`.

```json
{
  "projectId": "project-from-inspection",
  "timelineId": "timeline-from-inspection",
  "expected": 7,
  "operations": [],
  "setOverlay": { "setId": "panel-set", "cueId": "guest", "start": 30, "duration": 90 }
}
```

The adapter expands the optional `setOverlay` field into ordinary title operations before validation. The editor stores editable titles using timeline fonts. Text and style must match across landscape and portrait, while position and size may differ. A background shader can remain in the live Set. If a render pass samples the cue itself, or its layers need live animation or unsupported content, the adapter declines the whole copy. Use the reported reason to explain the limitation. Never approximate a rejected cue by silently dropping layers.

## Collection and relink

The studio keeps a linked autosave in `Editorial/current.json`. A legacy `producer.editorial/1` edit opens as the first timeline. Its previous file is retained as `previous.json` on migration. A `producer.project/2` save stores the active `edit` and a `project` object with project identity, tab order, other timelines and view settings. The active edit owns the shared asset catalog. Studio-local paths stay outside that edit. The reader rejects unknown versions.

**Project → Save as…** collects a portable `.produceredit` directory with `edit.json` and a `media` directory containing one original file per lowercase SHA-256 digest. Both versions are readable. A collection includes unused sources and transcript words. Share it only with people allowed to see those materials. Export renders the selected timeline to movies.

A sibling staging directory is published exclusively after every file has been copied and verified. Load verifies the complete manifest, file types and hashes before returning any edit. Only hashes become file names. The runtime supplies an asset-ID-to-path map separately and can rebuild thumbnails and waveforms locally.

## Private preview and keyboard editing

Use **?** with the timeline focused to open the keyboard guide. Space toggles playback. J, K and L shuttle backward, stop and play forward. Repeating J or L doubles speed up to 8×. Fast and reverse shuttle use the private picture graph and are silent. Left and right move by one frame, or ten with Shift. Up and down visit adjacent cuts. Use Command-B, Command-K or S to split a clip. Delete leaves a gap and Shift-Delete ripples the current lane. Command-Z and Shift-Command-Z undo and redo. On Windows, use Control for Command. Text fields, Assistant drafts and Program retain their own input handling.

Drag the playhead from the ruler or the middle of its line over any track. Drag a clip vertically to move it between tracks. The destination row, timecode and clip outline show the pending drop. A blocked drop gives a reason and leaves the edit unchanged. Linked sound travels with its picture. The ends of the playhead line remain available for trimming.

Inspector drags update a provisional document. Audio gain and fades update the timeline envelope. Release commits one edit. Escape cancels it. Seeking, closing the studio or applying another revision invalidates pending frames.

### Monitoring quality

In **Monitor → Timeline preview**, open the quality menu on the transport bar. It shows the current setting, initially **Auto**. Choose a quality directly and check the source, canvas size and timing there. Use the project name in the Monitor header for file actions. Quality settings apply to the private viewer. Stopped frames, grading, collection, Program and export use original media.

| Choice | Motion and fast scrubbing |
|---|---|
| Auto | Uses a 960 × 540 canvas, preferring a compact proxy, then an HD proxy, then original media. |
| Original | Reads the original source and renders the full 1920 × 1080 timeline canvas. A 4K source is still displayed within that canvas. |
| 1080p | Uses an HD proxy when available and original media otherwise. Heavy grades may need preparation. |
| 540p | Uses the compact canvas and a compact proxy when available. |

Portrait exchanges width and height. **Exact scrub** forces original frames while seeking. For an expensive cut, pause on the saved timeline and choose **Prepare HD**. It switches to 1080p and creates a temporary render for the requested view or views. Editing invalidates it. Use the same control to cancel or clear it. The render uses a separate 384 MiB budget.

The [preview worker](../../crates/production-runtime/desktop/src/nle/playback.rs) keeps one pending pointer position and renders both requested views concurrently. Track thumbnails never enter the viewer. During a grade, the [source cache](../../crates/production-runtime/desktop/src/nle/interactive.rs) holds the untouched frame before crop or scaling. Each view uses the [delivery filters](../../crates/production-runtime/desktop/src/nle/render.rs) with the same clip time, outgoing handles, titles and 1920 × 1080 or 1080 × 1920 canvas as a stopped frame. The fast path stores uncompressed 8-bit 4:2:0 video in temporary Matroska files to retain the camera’s color description. It has a 32 MiB per-frame limit and retains up to 64 MiB across samples. Other formats and cache misses use the source decoder. Rendered frame reuse has a separate 48 MiB pixel budget.

During a single-layer grade gesture, the [grade frame cache](../../crates/production-runtime/desktop/src/nle/grade_frame.rs) keeps the full-size pixels just before the first color filter. It uses up to two temporary frames, one per view, up to 48 MiB combined. Reusing a frame requires the same source sample, crop, orientation and active filters. The media helper reports the actual pixel format, color matrix and range. An incomplete or unsupported frame falls back to the original graph. Scrubbing releases the temporary grade frames. The Project row displays the last preview time while scrubbing or dragging an Inspector control.

Eligible media with a long edge of at least 3,000 pixels can receive silent, independently decodable 960- and 1,920-pixel proxies. Longer files can use a compact fallback. Cache keys include the source digest and edit frame rate. Video limits are 256 MiB per file and 768 MiB per studio. Eligible 4K footage also gets a separate, time-aligned 48 kHz stereo PCM monitor copy, limited to 128 MiB per file and 256 MiB per studio. Both respect a 2 GiB free space reserve. Keep originals connected.

See [the six-shot rehearsal](rehearsal.md) for a local synthetic fixture, Assistant draft checks and repeatable playback measurements.

### Synchronization

Mac private playback waits for every enabled picture decoder and an audio preroll of up to 60 ms. The [transport](../../crates/production-runtime/desktop/src/nle/clock.rs) follows the [audio queue](../../crates/production-runtime/desktop/src/nle/listen.rs) sample clock. It bounds the amount of audio that can run ahead of a slow view. A silent edit or device failure uses a monotonic clock. The Project row reports startup time, primary-view skips and the largest frame delay at submission. These timings exclude downstream speaker and display latency.

The design follows the shared clock principle in [GStreamer](https://gstreamer.freedesktop.org/documentation/application-development/advanced/clocks.html) and [Editroom](https://github.com/robbietilton/Editroom/blob/main/Editroom/Engine/AudioStream.swift). The independent choice of motion quality draws on [Premiere’s monitor settings](https://helpx.adobe.com/uk/premiere/desktop/get-started/source-and-program-monitor-adjustments/set-display-quality-for-the-source-and-program-monitors.html) and [Final Cut’s media choices](https://support.apple.com/en-sa/guide/final-cut-pro/ver2fd7a8b94/12.4/mac/26.6).

## Local transcription in Dev

Each studio runs independent background [workers](../../crates/production-runtime/desktop/src/nle/analysis.rs) for speech, filmstrip and waveform analysis, and proxy generation. Closing the studio or replacing its library cancels ongoing analysis. The speech worker first looks for UTF-8 `.srt` or `.vtt` captions beside an audio-bearing original. Each cue remains one timed span, even if it covers a sentence. Start frames round down and exclusive ends round up. Existing words on a registered source are retained.

To opt into automatic speech recognition, set `PRODUCER_TRANSCRIBE_ADAPTER` to the absolute executable path of a trusted local adapter in the Dev process environment. Leave it unset for sidecars only. No model ships with this protocol. For a model or language change, set a new `PRODUCER_TRANSCRIBE_VERSION` so the analysis cache can distinguish its results.

Producer invokes the executable directly with `--input <temporary.wav> --fps <integer>`. It supplies mono signed 16-bit PCM at 16 kHz, in windows of up to ten minutes with up to one second of context on each side. The executable should run offline, exit successfully and return just a UTF-8 JSON array on stdout. This is an operator-configured executable running with the user's permissions. The adapter is responsible for its own privacy and model behavior.

```json
[{"text":"Hello","start":3,"end":11},{"text":"there","start":11,"end":19}]
```

Use local frame offsets relative to that WAV, ordered by start, with positive span and exclusive end. Return an empty array for silence. Use one entry per timed phrase when the model offers only phrase timestamps. Producer retains spans whose midpoint belongs to the window, converts to source frames and caches a bounded result under the source digest. An unavailable adapter never prevents manual cutting.

## Program

While both renders are being prepared, the operator can cancel the take. Changing the edit also cancels preparation. The live control queue claims the pending request atomically so a canceled render cannot subsequently appear on Program. Once accepted, use Return to switch back.

The live engine takes a completed landscape and portrait pair from a requested offset after preparing both decoders. It checks the expected Program revision and permission epoch through the local operation journal, then confirms both native output generations. The landscape audio track supplies the single stereo Program mix. The original studio and its transport remain active underneath. Playback returns to that studio at the end, on an explicit return or when a newer Program cut supersedes it. This is a temporary playback operation and does not replace a set or write a movie lane into the live document.

## Graph transactions

In an opted-in Dev room, run `producer live inspect ROOM`. Its `graph` field reports resolved node targets, supported properties, the current occurrence and source cue, half-open frame ranges, 48 kHz samples, the rational playhead time and any active instrument notes. The terminal playhead reports the last visible frame. `edit` remains the authoritative document. Use the returned `expected` object for both preview and commit. The MCP equivalents are `producer_live_inspect`, `producer_live_preview` and `producer_live_apply`.

The source show owns the set and segment snapshots. Each repeated segment has a separate `occurrence` identity. Legacy runs resolve missing IDs in order, skipping reserved IDs. The first structural or occurrence edit persists them. Moving the occurrence preserves its identity. A copy receives a new one. Resolve IDs from inspection, especially for duplicated segments.

Save the inspection as `state.json` and an operations array as `ops.json`. In this example the third occurrence moves to the second position, runs for 15 seconds at 30 fps and recalls its existing one-second cue after half a second. The music and graphic start on that same frame.

```json
[
  {"op":"property","target":{"kind":"occurrence","id":"block-3"},"change":{"property":"order","value":1}},
  {"op":"property","target":{"kind":"occurrence","id":"block-3"},"change":{"property":"duration","value":450}},
  {"op":"property","target":{"kind":"occurrence","id":"block-3"},"change":{"property":"cue","value":{"from":30,"to":15}}},
  {"op":"property","target":{"kind":"clip","id":"beat"},"change":{"property":"start","value":915}},
  {"op":"property","target":{"kind":"title","id":"graphic"},"change":{"property":"start","value":915}},
  {"op":"property","target":{"kind":"layer","id":{"title":"graphic","layer":"ring"}},"change":{"property":"key","value":{"property":"blur","at":0,"value":0.3}}}
]
```

Run `producer live preview ROOM state.json ops.json` to inspect the proposed graph. When ready, run `producer live apply ROOM state.json ops.json` on the paused private timeline. One batch creates one native Undo entry. A stale revision, occupied cue destination, incompatible property, locked clip, invalid range or invalid motion key rejects the batch. The transaction cannot start Program, recording or streaming.

Use zero-based `order`, absolute timeline frames for `start`, and occurrence-local frames for `cue`. The opening cue at frame zero stays anchored. Shortening a block drops cues at or after its new end. Set `gainDb` or `muted` on clip placements, `text` on titles, and `key` on individual composition layers. Layer keyframes use local frames. The `registry.layerKeyBounds` object gives each supported layer property's range. A score belongs to its asset. Changing a placement moves or mixes the performance while preserving its note data.

In the private viewer the show lane follows the playhead. Clear the clip or title selection to inspect the current occurrence, adjust duration or order, or seek a cue. Media that covers the shot takes over that preview. Program admission still enforces source cue timing and the restrictions on overlaid media. Changing a private tab never silently replaces a running show.

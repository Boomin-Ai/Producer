# Producer Motion browser preview

Use Node 22+ to preview trusted local compositions. Run these commands in this directory.

```sh
node pack.mjs Example.motion preview.html
node --test runtime.test.mjs
# Requires playwright-core and installed Chrome, or set CHROME_PATH.
node sample.mjs Example.motion samples 0 12 29
```

Open preview.html to scrub, play or change orientation. The sampler emits transparent PNGs at 1920×1080 and 1080×1920. It runs with network access disabled. This is a development preview and sampling tool. It does not install a composition on a native Producer timeline.

A .motion folder contains motion.json, animation.js, optional index.html body fragment, optional styles.css and optional flat assets/ directory. Files must be regular files and total at most 64 MiB.

```json
{"name":"Example","fps":30,"frames":90,"markers":[{"frame":12,"name":"cut"}],"props":{"title":"Producer"}}
```

```js
function render({clock, portrait, props, since}) {
  const clip = clock({start: 12, frames: 60})
  const beat = clip.clock({loop: 15})
  document.body.textContent = clip.active ? props.title : ""
  document.body.style.cssText = `
    font: 900 ${portrait ? 180 : 300}px sans-serif;
    text-align: center;
    color: ${since("cut") < 3 ? "white" : "cyan"};
    transform: translateY(${beat.frame * 4}px)
  `
}
```

Render must derive the entire picture from its input, including on backwards seeks. It can return a promise. The frame context also supplies frame, fps, time in seconds, width, height, markers and asset("assets/file.png") returning a data URL. Nested clock offsets, starts, durations and loops use frames. Rate is a multiplier. End frames are exclusive. Since returns elapsed frames after the most recent named marker, or Infinity before the first match.

For automated use await window.motion.ready, call window.motion.pause(), then await window.motion.seekFrame(12, true, {title:"Another take"}). True selects portrait. The player waits for render, document fonts and image decoding and samples CSS animations against the frame clock. Arbitrary timers, video and audio elements are outside this synchronization model.

Package JavaScript runs in an opaque-origin sandboxed iframe with restrictive resource policies. Only open code you trust. A sandbox does not prevent excessive CPU or memory usage.

### Native timeline cues

Run `node timeline.mjs Example.motion input.json new.json` on a copy of a local Producer project/2 current.json. The destination must be new. Keep the same media paths. Add cues.json beside motion.json, containing an array of entries such as

```json
[{"at":{"marker":"word/producer","index":0},"until":{"marker":"hook","offset":-1},"title":{"id":"intro","kind":"title","text":"Producer","x":0.5,"y":0.5,"size":0.1,"color":"#FFFFFF","background":false}}]
```

Start and exclusive end accept integer frames, named markers (including beats authored in motion.json), or lowercased transcript tokens from unmuted audio clips. Word starts use source frames and trimmed clip offsets at normal speed. Use the native title schema, including style.motion.composition for editable effects. Producer validates the resulting project on load. HTML graphics remain separate from native cues. Use sample.mjs for rendered artwork.

### Transparent sequences

Use trusted packages with Node 22+, playwright-core and local Chrome. Set CHROME_PATH for an alternate Chromium executable. Run from this directory.

```sh
node pack.mjs Product.motion timer.html
node render.mjs Product.motion timer-wide landscape
echo '{"product":"Pulse","task":"Script notes","minutes":10,"accent":"#FFAD89"}' > timer-props.json
node render.mjs Product.motion timer-tall portrait timer-props.json
MOTION_BROWSER_TEST=1 node --test render.test.mjs
```

Open timer.html, use Properties to change the copy, duration, accent or running state, and press Play. Clicking the timer button while paused previews the alternate button state until the next seek. The recorded action starts at the start marker when running is enabled.

Give each export a new output directory under an existing parent. The renderer writes 000000.png through the final frame inclusive and writes sequence.json only on success. The manifest gives width, height, fps, frames and the filename pattern. Use the same browser build, fonts and host for repeatable pixels. Each run uses a fresh offline browser context and the preview sandbox. Package code must still follow the frame clock contract above.

## Desktop Dev workflow

Create two matching sequences from a trusted package. Keep the package and its properties with the project. Attach to a **copy** of a project snapshot at the same fps.

```sh
mkdir sequences
node render.mjs Product.motion sequences/landscape landscape --layers
node render.mjs Product.motion sequences/portrait portrait --layers
node attach.mjs Product.motion sequences "$ROOM/MotionCache" original.json new.json
```

With `--layers`, layers.json lists elements in back-to-front order. Give each a name and a unique CSS selector. Increase padding for shadows or movement beyond the initial element bounds. Set step to the number of frames to hold each sample. Use 1 for continuous animation. Omit `--layers` on both runs for a single title.

Open the new snapshot in an isolated room. Each element is a title at frame zero. Move and trim it on the timeline. Adjust its position, scale and opacity in the Inspector. Change DOM elements and script in the package and rerun the three commands from the original snapshot. Keep MotionCache/web with the private room. Removing it requires regeneration. The editor never executes incoming JavaScript. Browser interaction is available in the HTML preview only.

For editable native graphics, use timeline.mjs and cues.json. A group has id, at, until and a group array of child cues in relative frames. Each instance gets independent prefixed title IDs. Use a marker on the parent and integer offsets for children. Grouping is resolved on import. For segment stingers, place an instance at each boundary. Confirm live output separately in the room.

## Review before delivery

Author a shot list with action, spoken phrase or beat marker and focus point per shot. Bind words to unclipped source time. Leave text, diagrams, media and sound on separate lanes. Verify first, middle and last frames in both aspects, including a backward seek and every cut. Inspect text wrapping and face framing. Check output frame counts, decoded audio parity and the editable project after reopening. State which controls require source edits and which cues were tested live.

### Synchronized canvas layers

Run `node render.mjs example.motion output/landscape landscape --canvases`
and repeat for portrait. Use one full-resolution canvas per selector in
`layers.json`, in back-to-front order. Draw transforms into each canvas.
The exporter reads raw RGBA artwork at a shared frame time and ignores CSS
compositing. Optional integer `start` (inclusive) and `end` (exclusive) set
the title span in frames. A positive integer `step` holds drawings starting
at the first active frame. Use attach.mjs as for split layers. Regenerate
the cache after changing the artwork.

### Native Inspector elements

Run `node elements.mjs source.json elements.json output.json` on a detached
project. Supply an array of recipes with a web title ID in `plane` and
native `titles` or `clips`. Use start frames relative to the plane's timeline
start, with any source trim already applied. Visual clips refer to assets
already registered in the source and occupy free positive lanes below
titles. Title order is preserved. Author the transforms for both views
explicitly, since web CSS and parent transforms are not inherited.
The original project stays intact. Validate the output in Producer before use.

### Convert CSS and scripted layers

For plain text and solid shapes, [convert](../../../docs/WEB-CONVERSION.md) samples the two layouts in Chromium and writes native, editable motion cues directly into a CLI authoring plan.

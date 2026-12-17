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

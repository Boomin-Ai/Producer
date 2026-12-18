# Native motion kit

Use these entries inside the `motion` array in a producer.author/1 plan. Select a plan-level `preset` of electric, editorial, citrus, ocean or noir. All generate editable native tracks. Use one ID per title or recipe and a start frame or the normal atBeat or atWord anchor.

```json
[
  {"id":"intro","recipe":"cascade","text":"ONE MORE TAKE","start":0,"duration":44,"size":0.09,"portrait":{"size":0.06}},
  {"id":"ripples","recipe":"ripple","color":"#70F4EF","start":44,"duration":32,"size":0.22,"count":3},
  {"id":"drop","recipe":"burst","start":76,"duration":22,"x":0.5,"y":0.4,"count":12},
  {"id":"turn","recipe":"orbit","start":98,"duration":48},
  {"id":"wipe","recipe":"shutter","start":140,"duration":12},
  {"id":"logo","text":"Producer","start":152,"duration":40,"keyframes":[{"offset":0,"opacity":0,"easing":"ease"},{"offset":0.2,"opacity":1}]},
  {"clip":"your-video-id","keyframes":[{"offset":0,"scale":1,"easing":"ease"},{"offset":0.5,"scale":1.14},{"offset":1,"scale":1}]}
]
```

Replace the clip ID with an existing unlocked visual clip ID. Each graphic recipe creates a single Motion title with independently editable layers, using normalized shared x and y. Choose 1–16 layers with count and a radius of 0.01–0.3 with size. Allow at least eight frames per recipe. Cascade makes one title per word with a four-frame stagger, up to twelve words. Allow four frames per word and keep the stacked words in frame. Avoid combining recipes with effect or keyframes.

For a single shape, use `shape` with disc, ring, box, capsule, polygon, radial, bounce, fill, sky, particle, flare, trail, burst, waves, ridge, grain, turbine or mercury. Example:

```json
{"id":"rim","shape":"ring","start":10,"duration":30,"keyframes":[{"offset":0,"size":0.01,"opacity":1,"easing":"ease"},{"offset":1,"size":0.34,"opacity":0}]}
```

## Importing declarative motion

Adapt Web Animations style numeric keyframes as JSON. Map offsets from 0 through 1 to the first and last visible frames. List points in increasing order. Combine properties at the same frame. Native easing to the next point is linear by default, or hold, ease or bezier-000-999 with two three-digit cubic ordinates. Clip keys are converted to source time. Each title, clip or shape layer supports up to 64 property keys. Existing animated clip properties are protected. Omit effect and exit on keyed cues.

- All targets accept x, y and opacity from 0 to 1.
- Text accepts size 0.01–0.30.
- Shapes additionally allow x and y from −1 to 2, size 0–4, angle ±3600 degrees, speed ±10, width and detail 0–1.
- Clips accept scale 0.1–3, width and height 0.1–2, rotation ±360 degrees, contrast and saturation ±1.

Convert CSS units, transformations and timing into these fields before import. Arbitrary CSS, browser script, nested DOM layout and masks still require the web renderer.

## Layered artwork

The CLI accepts an entire native composition as one named Motion clip. Each layer is selectable in Inspector. Use one composition for simultaneous primitives, drawn bottom to top. Separate titles have independent start times. Only the first active composition has a dedicated GPU slot on the fast path. Keep full-screen procedural effects sparse when driving two monitors.

```json
{"id":"transmission","text":"Signal","start":0,"duration":48,
 "composition":{"seed":31,"layers":[
   {"id":"dot","kind":"disc","size":0.09,"width":1,"detail":0,"color":"#E1FF42"},
   {"id":"scan","kind":"ring","width":0.04,"detail":1,"color":"#FFFFFF",
    "keyframes":[{"offset":0,"size":0.09,"opacity":1,"easing":"ease"},{"offset":1,"size":0.36,"opacity":0}]}
 ]}}
```

Use 1–16 layers with unique IDs of 1–32 ASCII letters, digits, underscores or hyphens. Use any shape name above for kind, optional color and accent in #RRGGBB, and the listed numeric shape properties. For each layer provide either normalized keyframes or native keys with integer local at, property, value and easing. Seed is an unsigned 32-bit integer. Disc and box size is the horizontal radius in fractions of the short dimension. Their width is the height to width ratio. Set detail to zero for a solid surface. Ring detail controls the fraction visible. Group x and y default to center, group size 0.1 means normal scale. Use portrait on the group to reposition or scale. Set group keyframes as for a title. The inspect command returns composition details and native keys. In new single-shape and recipe plans the parent now uses neutral scale. Reapplying older plans may therefore change size. Saved projects are unaffected.

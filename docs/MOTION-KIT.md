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

For motion blur on keyed transforms and creative blends between layers, see [Shutter blur and layer blending](MOTION-EFFECTS.md). The example includes a light sweep with two screen-blended lights and an additive reflection.

## Optical layers in Dev

Use these kinds in a composition. The same numeric layers render on the timeline, in exports and over a live Set. Size uses the short dimension of the output. Set speed explicitly to zero for static art. The Inspector exposes each active control under Layers.

| Kind | Size | Width | Detail | Speed |
| --- | --- | --- | --- | --- |
| ribbon | Half length of an S-shaped cubic stroke | Thickness divided by size | Reveal from left to right | Waves per second |
| neon | Half length of a rounded gradient stroke | Thickness divided by size | Glow strength and reach | Unused |
| iris | Horizontal radius of a soft elliptical mask | Height divided by width | Inward feather | Unused |
| prism | Radius of a conic gradient | Height divided by width | One to five repeats | Turns per second |
| haze | Radius of a diffused gradient | Height divided by width | Inward feather | Unused |

Iris clips all earlier layers within the same composition. Opacity sets mask strength. Size zero closes it completely at full strength. Later art, the camera and other clips stay untouched. Haze and neon simulate softness on their own geometry. They do not blur footage. New kinds require this Dev build.

## Paths, springs and lettering

These entries go in a plan’s motion array. The first draws a spinning color wheel behind an opening mask, then a light follows a cubic path with a spring pulse. The second staggers individual characters along two different baselines.

```json
[
  {"id":"lens","start":0,"duration":60,"composition":{"layers":[
    {"id":"dial","kind":"prism","color":"#EA5985","accent":"#311756","size":0.32,"width":1,"speed":0.12},
    {"id":"matte","kind":"iris","width":1,"detail":0.08,"keyframes":[{"offset":0,"size":0,"easing":"ease"},{"offset":0.3,"size":0.28}]},
    {"id":"spark","kind":"neon","width":0.12,"detail":1,"speed":0,"color":"#FAFBFF","accent":"#87FFFF",
     "keyframes":{"path":[[0.22,0.55],[0.48,0.1],[0.52,0.9],[0.78,0.45]],"spring":{"property":"size","from":0.01,"to":0.08}}}
  ]}},
  {"id":"brand","recipe":"lettering","text":"PRODUCER","font":"mono","size":0.07,"start":8,"duration":52,"stagger":2,
   "baseline":[[0.3,0.55],[0.45,0.4],[0.55,0.4],[0.7,0.55]],
   "portrait":{"size":0.04,"baseline":[[0.2,0.55],[0.4,0.48],[0.6,0.48],[0.8,0.55]]}}
]
```

Use a keyframes object instead of the point array for a path, spring, or both. Path takes four normalized XY pairs in start, control, control, end order. Spring animates one other supported property with cycles (0.25–4, default 2) and damping (2–16, default 6). Allow at least four frames per cycle plus one. Overshoots must stay inside the property range. For a camera move on an existing video, use a path with a spring on scale. The CLI samples these curves into at most 64 ordinary editable keys per target. Reauthor the plan to change control points or damping.

Lettering splits up to 24 graphemes into independent upright titles. Spaces advance the stagger without drawing. Allow four frames after the last start. Use span for a straight line or baseline for a cubic. Check spacing visually in both orientations, especially with proportional fonts.

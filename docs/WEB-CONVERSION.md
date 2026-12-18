# Convert browser motion to editable cues

Use Node 22+, installed Chrome (or CHROME_PATH) and playwright-core. Use trusted local packages only. Chrome runs offline in the existing sandboxed frame. The package can still consume CPU and memory. The resulting plan contains native numbers, text and colors. Producer needs no browser at playback for these converted layers.

```sh
node scripts/producer.mjs convert Signal.motion new-plan.json base-plan.json
node scripts/producer.mjs preview Rushes.produceredit new-plan.json
node scripts/producer.mjs apply Rushes.produceredit new-plan.json Signal.produceredit
```

Pass an author/1 plan containing your matching source hash and shot list to append the selected layers. Omit base-plan.json for a standalone template and fill in expected from inspect.sha256. Use a matching 30 fps timeline. Choose a new output path. Review in both monitors before delivery.

## Example package

Create the following five files in Signal.motion.

**motion.json**

```json
{"name":"Signal","fps":30,"frames":45}
```

**layers.json**

```json
[
  {"selector":"#bar","id":"bar","name":"Underline"},
  {"selector":"strong","id":"word","start":3,"end":45}
]
```

**index.html**

```html
<div id="bar"></div><strong>Producer</strong>
```

**styles.css**

```css
#bar,strong { position:absolute; left:50%; transform:translate(-50%,-50%) }
#bar { top:60%; height:12px; width:500px; border-radius:6px; background:#ddff43;
       animation: reveal 0.5s ease-out both }
@keyframes reveal { from { width:20px } to { width:500px } }
strong { top:46%; font:bold 110px system-ui; color:white }
@media (orientation:portrait) { strong { top:50%; font-size:92px } }
```

**animation.js**

```js
function render({frame}) {
  document.querySelector("strong").style.opacity=Math.max(0,Math.min(1,(frame-3)/8))
}
```

## What gets converted

- Select 1–128 unique HTML leaf elements per frame. Only selectors listed in layers.json are sampled. Place all shapes before text in paint order. Optional start and exclusive end are absolute frame numbers inside the package. Reuse a selector in disjoint spans with distinct IDs to change copy or color. Use step 1, up to 1,800 frames.
- Use flat sRGB fills, solid rectangles, equal pixel corner radii or 50% discs. A shape becomes a Motion composition with editable position on the parent and angle, radius, aspect and alpha on its art layer. Keep dimensions positive. Use CSS transform for 2D rotation and scale. Avoid negative scale and rotations of 180 degrees or more per frame.
- Use one transparent, single-line text element per title. Native fonts approximate web fonts and typography. Use uniform scaling without rotation, and keep font size within 1–30% of frame height. Keep all centers in frame. Review text widths, kerning, antialiasing and any overlapping transparent groups visually.
- Chromium evaluates CSS, Web Animations and deterministic render functions at each frame in both orientations. Portrait can have a different anchor and scale. Animate left/top in viewport percentages so the two trajectories have equal normalized offsets. Both layouts need the same opacity and shape parameters. Aspect-specific curves, animated color, nested clipping, canvas, filters, shadows, masks and gradients need the [web renderer](../scripts/producer-motion/v2/README.md). Unselected content, ancestor decoration and stacking contexts are outside the conversion. Recreate those separately.
- Numeric tracks are piecewise linear. Simplification tolerances are 0.0005 in normalized units, 0.1 degrees and 0.002 opacity. Each target allows 64 property keys. Split complex curves into shorter spans if conversion rejects them. Conversion checks common unsupported styles and rejects unrepresentable key tracks before writing. Visual equivalence requires checking the actual renders.

Use lowercase timeline IDs as documented in [Authoring](PRODUCER-AUTHORING.md) for each layers.json entry.

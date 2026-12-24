# Geometry recipes

Use the Dev author CLI to turn a word or an SVG silhouette into editable native paths, a moving 3D mark and a ring or wave of animated objects. The compiler places the mark on the measured outlines at specific frames. Both output cameras use the same scale on the short side.

## Try a four-second loop

Save this as `kinetic.json`.

```json
{
  "text": "PRODUCER",
  "bpm": 120,
  "layout": "halo",
  "finish": "gloss",
  "color": "#E4F4FF",
  "accent": "#16DCC6",
  "count": 28,
  "twist": 0.32
}
```

Inspect the expanded geometry and its eight landing points with `producer geometry kinetic.json`. With a 30 fps project, the hits fall on frames 0, 15, 30, 45, 60, 75, 90 and 105. Frame 120 starts the next loop.

Use a source project with no other geometry cues. The CLI keeps existing media, titles and tabs and adds the new composition at frame zero on a new tab. Choose a unique `id` if the timeline already contains an item called `kinetic`.

```sh
producer geometry kinetic.json Source.produceredit > plan.json
producer preview Source.produceredit plan.json
producer apply Source.produceredit plan.json Loop.produceredit
producer frame Loop.produceredit Proof 45
```

With a source argument, the command emits a `producer.author/1` plan bound to the inspected project revision. Dev MCP clients can call `producer_geometry` with `{"recipe":{"text":"PRODUCER","bpm":120}}` to get the same plan. Pass the result under `plan` to `producer_preview` and then to `producer_apply` with a new draft slug. Creating the plan does not open devices or write a project.

## Connect a camera and a show

Use `producer inspect Source.produceredit` to choose a video asset from `media`. Add its ID to the recipe, e.g. `"input": "host"`. Rerun geometry, preview and apply with a fresh draft destination. The timeline plays the file on the disc and reflects it in the bezel and the moving mark. Generate the set with the matching live role for that input slot.

```sh
producer set Loop.produceredit Rehearsal stage-loop --timed --with-timeline --sources=camera --show
```

The show option requires a 30 fps edit. Omit `--sources=camera` when the recipe has no input. The timed set supports one geometry cue, up to 16 simultaneous native layers and up to 64 compositions. Use a fresh destination for each build. The linked timeline and show run are private drafts.

## Tune the recipe

| Property | Meaning |
| --- | --- |
| `text`, `font` | A short word or phrase and an optional installed family. The default font stack starts with Arial Black and includes fallback families for other scripts. Text is shaped as a run to keep kerning and joining forms. |
| `path` | Use filled SVG path data instead of text. For example, `{"path":"M0 100 L50 0 L100 100 Z","contacts":3,"layout":"wave"}`. Open contours close automatically. No XML, links or external fonts are loaded. |
| `contacts` | 1–16. Defaults to the number of visible grapheme clusters for text and four for a path. Matching contours use their actual centers. Other shapes use visual columns and snap empty columns to the nearest ink. Arabic and Hebrew runs start on the right. |
| `bpm`, `beats` | 30–300 BPM. Optional offsets in beats, starting at zero, one per landing plus one loop end. For four hits try `[0,0.5,1.5,2,4]`. The compiler rounds each absolute beat to the nearest frame, with at least three frames between landings. |
| `fps` | 24–120, defaults to 30 without a project. The plan inherits source fps. |
| `baseline`, `width` | Lower edge relative to center, 0.21–0.34 short sides, and maximum span, 0.16–0.94. Height is capped at 0.165. |
| `radius`, `lift` | Mark radius 0.009–0.05 and hop height 0.03–0.22, in the same units. |
| `layout`, `count` | `halo`, `wave` or `none`. The first two expand to 1–48 editable instances and their own graph bindings. |
| `spread`, `twist`, `strength` | Fraction of the ring or row to fill, 0.1–1. Phase offset across that span, −2 to 2 turns. Field amplitude, 0–1. |
| `finish`, `environment` | Gloss, glass, chrome or flat using `"gloss"`, `"glass"`, `"chrome"` or `""`. Optional row-major 4×4 lighting probes of hex swatches, up to 16 probes. |
| `color`, `accent` | Hex `#RRGGBB` for the type and accents. |

The recipe remains the source for changing text, tempo or constraints. Preserve it alongside the project. Recompile from the original source after changing it. Moving a baked path in the inspector does not recalculate the mark trajectory. The player uses ordinary editable paths, native objects and signal bindings. Each path allows 32 anchors. The compiler reduces intricate contours and lists affected layer IDs in `simplified` in the standalone result. Preview unfamiliar scripts and fonts on the authoring machine. Scenes with over 16 independent outlines need a shorter word or simpler silhouette. The mark follows sampled parabolic arcs with support calculated against the projected contour. It does not simulate rigid body dynamics.

The bundled CLI supplies `@napi-rs/canvas` at authoring time. For checkout tests, install dependencies under `scripts/producer-motion` or set `PRODUCER_MOTION_HOST` to the app's `Contents/Resources/ProducerMotion`, then run `node --test scripts/authoring/geometry-kit.test.mjs`. The compiled composition carries the vector outlines so playback needs no font installation.

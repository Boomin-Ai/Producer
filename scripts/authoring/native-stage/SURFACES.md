# Lighting a native world

Give each shape a named material in a `producer.world/1` recipe. A hex colour
alone selects `plain`. [Construction](CONSTRUCTION.md) covers shape dimensions,
animation and batching. All dimensions below are in metres.

## A street lamp over wet asphalt

Save this as `lamp.json` and run `node scripts/producer.mjs world check lamp.json`
from the repository root. To compare daylight, set `light.night` to `false`
and remove `lightingTracks`. The ambient blue track below lifts the shadow
colour at the midpoint of the dolly.

```json
{
  "format":"producer.world/1",
  "id":"lamp-study",
  "title":"Street lamp study",
  "duration":6,
  "light":{"night":true,"haze":0.0025},
  "lightingTracks":{"ambientBlue":[[0,0.074],[3,0.15],[6,0.074]]},
  "materials":{
    "road":{"surface":"asphalt","color":"#343640","roughness":0.58},
    "steel":{"surface":"metal","color":"#748194","roughness":0.28,"metallic":0.72},
    "bulb":{"surface":"lamp","color":"#ffb467","emission":1.6,"engraving":[10,0]},
    "tower":{"surface":"window","color":"#435c73","roughness":0.23,"metallic":0.3,"engraving":[1.6,3.2]}
  },
  "nodes":[
    {"type":"box","position":[0,-0.1,0],"size":[80,0.2,80],"material":"road"},
    {"type":"cylinder","radius":0.09,"height":4,"position":[0,2,0],"material":"steel"},
    {"type":"sphere","radius":0.24,"position":[0,4,0],"material":"bulb"},
    {"type":"box","size":[16,22,8],"position":[0,11,-12],"material":"tower"}
  ],
  "camera":[
    {"time":0,"eye":[-4,2,8],"target":[0,2,0]},
    {"time":6,"eye":[3,3,6],"target":[0,2,0]}
  ]
}
```

## Material controls

`color` is sRGB hex. `roughness` ranges from 0.02 to 1 and defaults to 0.7.
A small value gives sharper highlights. `metallic` ranges from 0 to 1.
Use 0 for painted surfaces and stone, and values near 1 for bare metals.
`emission` ranges from 0 to 2 and brightens the surface in its own colour.
Metallic and emission both default to 0. Use a saturated colour and raise
emission for neon lettering. Choose `lamp` when the surrounding pavement
should also receive light.

The optional `engraving` pair controls the spacing of the pattern. Set a
component to zero to use the corresponding default. Positive values up to
256 are accepted. Very small repeat periods clamp to 0.01.

| Surface | What it adds | Default spacing |
| --- | --- | --- |
| `fur` | Short hair with filtered grain in the rest pose, diffuse wrap and a grazing sheen. Model longer strands for the silhouette. | None |
| `cornea` | Wet eye surface with a sharp moving highlight and environment reflection. Paint the iris using vertex colors. | None |
| `membrane` | Warm, approximate light transmission through thin tissue such as ears. | None |
| `plain` | Direct lighting and rough reflections. Useful for paint, trim, individually modelled panes and signs. | None |
| `brick` | Staggered courses, mortar and colour variation. | 0.26 × 0.085 |
| `window` | Glazing bars, spandrels and patterned interior lights on vertical walls. | 1.8 × 3.4 |
| `concrete` | Uneven aggregate and fine grain. | 1.25 × 1.25 |
| `asphalt` | Wet patches that catch the sky and nearby lamps. | 2.6 × 2.6 |
| `metal` | Panel seams and subtle changes between sheets. Set `metallic` separately. | 1.2 × 1.2 |
| `mirror` | Metal seams plus local reflections of moving actors on a horizontal surface. | 1.2 × 1.2 |
| `water` | Two moving wave scales on horizontal surfaces, timed from the scene clock. | 3.5 × 1.7 |
| `foliage` | Smaller variations and a backlit tint. | 0.22 × 0.22 |
| `lamp` | A pool of light beneath a static emissive fixture. | First component sets the radius, default 13 and limited to 1–64 |

Projection uses the first pose so a pattern follows the moving mesh. On a
close facade, place individual panes using `type: "facade"` and give the lit
panes an emissive `plain` finish. The `window` finish works best on large
simple walls where generating every pane as geometry would be expensive.

## Light, haze and reflections

The recipe's `light` object sets up the geometry pass. The direction points
towards the key light. Give it a nonzero vector with components between −1 and 1.
The renderer normalizes it. RGB values for direct and ambient illumination
are linear. Direction, key colour and haze can be set independently.

| Recipe field | Day | Night |
| --- | --- | --- |
| `light.night` | `false` | `true` |
| `light.direction` | `[-0.8,0.66,-0.45]` | `[-0.8,0.66,-0.45]` |
| `light.color` | `[1.88,1.58,1.19]` | `[0.13,0.2,0.32]` |
| `light.ambient` | `[0.174,0.234,0.319]` | `[0.025,0.037,0.074]` |
| `light.haze` | 0.0017 | 0.0025 |

These defaults apply to the empty base. Summit uses its daylight background
and terrain settings. Use `haze: 0` for clear air. A density of 0.002 puts
about 63% horizon colour into the image at 500 m. The horizon also picks up
the reflection probe and the direction of the key.

For a timed change, `lightingTracks` accepts `lightRed`, `lightGreen`,
`lightBlue` (0–4) and `ambientRed`, `ambientGreen`, `ambientBlue` (0–1).
Each track contains 2–128 increasing pairs of seconds and values. Interior
window lights and the night tint fade in as `lightGreen` falls from 0.86
to 0.24. The background and probe are selected at build time. Keep the
initial key colour consistent with the chosen day or night background.
At the geometry pass level, bind `emission`, `metallic`, `roughness` or RGB
tint to an object through the existing scene graph.

A geometry scene's `environment` is the digest of a 2:1 equirectangular PNG
in the room assets, up to 1024 × 512 and 2 MiB. The native renderer samples
a blurred mip level for rough surfaces. Reflections represent that probe or
an explicitly connected video source. Moving meshes do not appear in the
probe. The shader accumulates high dynamic range lighting in linear RGB
then compresses highlights for the existing 8-bit SDR output.

## Reflections on a moving platform

Use `"surface":"mirror"` on a level platform such as the train roof in
New York Elevated. Try `metallic` 0.73 and `roughness` 0.21. Change it to
`metal` for the same seams and lighting without a reflected actor.

Metal mirrors the current camera across the top of the first single-pose
mirror mesh. The plane follows the platform’s translation and scale. Keep
the deck horizontal. The pass draws moving meshes within 26 m of the eye,
measured to the nearest point on their bounding sphere. It skips bounds
larger than 8 m in radius. Each view uses a half-resolution colour buffer
and a roughness-dependent blur. Horizontal faces within 6 cm of the reference
height can receive this image. Distant scenery still uses the environment
probe. Use one height per scene. This effect has no recursion or wall mirrors.

## Shadows and stationary light

The native Metal renderer bakes one 2048 × 2048 directional depth map at
scene preparation. Static one-pose clips cast shadows. Clips with multiple
poses or animated transform bindings receive shadows without leaving a
frozen silhouette. The light direction stays fixed during playback.
Tighter sets give smaller shadow texels.

For street lighting, use separate compact fixtures with positive emission.
Keep the vertices of each bulb together and place bulb centres more than
2 m apart. The first 512 clusters feed a shared 512 × 512 light map. Spill
is approximate, fades with height, and can pass through walls. Moving bulbs
retain their visible emission. Animated colour and emission change the
visible fixture while its baked spill keeps the initial values.

## Vertex clip writers

The [construction compiler](construction.mjs) fills the existing 16-byte
pose record. Each record contains eight little-endian signed 16-bit words.
Using zero-based indices, word 3 selects the finish and word 7 supplies
optional additional emission from 0 to 32767, mapped to 0–2. Keep a
consistent finish on all three vertices and across poses. Extra emission
interpolates between poses. Position, normal, sRGB vertex bytes and the
index stream retain their original encoding.

| Word 3 | Finish |
| --- | --- |
| 0 | Original clip shading, including Summit |
| 1–3 | `plain`, `brick`, `window` |
| 4–6 | `concrete`, `asphalt`, `metal` |
| 7–9 | `water`, `foliage`, `lamp` |
| 10 | `mirror` |

Clips without the new finish codes use the original pipeline and allocate
neither the shadow map nor the lamp texture. Standard object emission now
also works on those clips.

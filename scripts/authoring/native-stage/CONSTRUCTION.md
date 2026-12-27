# Building a native 3D set

`buildGeometry({nodes, materials, duration, seed, fps})` in
[construction.mjs](construction.mjs) turns plain JSON data into Producer
geometry objects and a Map of binary assets. It runs synchronously in Node
during authoring. Playback uses Producer's indexed vertex clips, the geometry
depth buffer, lighting and timeline. No author script runs during playback.

Use metres, seconds and degrees. +Y points up, +X right and +Z toward a
camera looking down the negative Z axis. Solids are centred on the local
origin unless their coordinates define the shape. Save this example as
`arrival.json` and run `node scripts/producer.mjs world check arrival.json`
from the repository root. The lamps and hinged door travel with the car.

```json
{
  "format": "producer.world/1",
  "id": "arrival",
  "title": "Arrival",
  "duration": 12,
  "seed": 17,
  "camera": [
    {"time":0,"eye":[-9,2.1,5],"target":[-16,1.6,-4]},
    {"time":4,"eye":[0,2.1,6],"target":[1,1.6,-4]},
    {"time":7,"eye":[2,1.5,1],"target":[4.4,1.4,-3]},
    {"time":12,"eye":[9,3,6],"target":[19,1.6,-4]}
  ],
  "materials": {
    "shell": {"color":"#8899aa","surface":"metal","metallic":0.68,"roughness":0.29},
    "light": {"color":"#ffdb9f","emission":1.6},
    "glass": {"color":"#18293b","roughness":0.13,"metallic":0.38}
  },
  "nodes": [
    {"type":"box","size":[50,0.4,5],"position":[0,-0.2,0],"material":"#534f4b"},
    {"type":"group","id":"car","position":[-18,1.65,-4.15],"fps":5,
     "keyframes":[
       {"time":4,"position":[0,1.65,-4.15]},
       {"time":8,"position":[0,1.65,-4.15]},
       {"time":12,"position":[22,1.65,-4.15]}
     ],"curve":"smooth",
     "children":[
       {"type":"box","size":[12,3.1,2.8],"material":"shell","bevel":0.16},
       {"type":"box","size":[1.1,1.1,0.04],"position":[-4.8,0.35,1.42],
        "material":"glass","repeat":{"count":6,"step":[1.55,0,0]}},
       {"type":"box","size":[0.5,0.08,0.1],"position":[-5,1.18,1.42],
        "material":"light","repeat":{"count":5,"step":[2.5,0,0]}},
       {"type":"box","size":[1.1,2.25,0.08],"position":[4.5,-0.35,1.46],
        "material":"#c56935","pivot":[-0.55,0,0],"curve":"smooth",
        "keyframes":[{"time":4,"rotation":[0,0,0]},{"time":5,"rotation":[0,-85,0]},
                     {"time":7,"rotation":[0,-85,0]},{"time":8,"rotation":[0,0,0]}]}
     ]}
  ]
}
```

### Integrate with the studio source

```js
import {buildGeometry} from './construction.mjs'
const {objects,files} = buildGeometry(recipe)
const geometry = Object.fromEntries(objects.map(o => [o.id, o.mesh.vertexClip.digest+'.vclip']))
// Use geometry in studio.json, objects in the geometry pass's scene.
// Write each [filename, bytes] from files into the Studio/assets directory.
```

The world compiler supplies camera, light, environment, input panels and show
controls. Use the timeline clock for seekable motion. A world takes 1–60
whole seconds. When used directly, `buildGeometry` accepts `duration` from
0.01–600 seconds, subject to the frame limits below. `seed` defaults to 0
and accepts a signed 32-bit integer. The same
recipe and seed produce matching asset digests. No file references are read
from the recipe.

### Nodes, transforms and copies

* Give every node a `type`. A `group` only places children. Every primitive
  can also carry `children`. Optional `id` names the node for diagnostics
  and seeds its random choices. Use distinct sibling IDs to keep variations
  independent of list order. Producer object IDs are generated per batch.
* `position:[x,y,z]` translates in parent space. `scale` is a positive
  number or three positive components. `rotation:[x,y,z]` applies X, then Y,
  then Z, right handed. Scale and rotation take place around the local
  `pivot:[x,y,z]`. Defaults are identity. Nonuniform scales are supported
  throughout the hierarchy, including on articulated parts.
* Choose one copy mode per node. It copies the entire subtree.
  `repeat:{"count":32,"step":[0,0,-0.6],"turn":[0,0,0]}` includes copy zero
  and adds step and optional Euler turn times the zero-based index to each
  pose. Nest groups to make rows and columns.
* `instances:[{"position":[2,0,1]},{"position":[5,0,2],"rotation":[0,90,0],"scale":1.3,"material":"rust"}]`
  specifies offsets explicitly. Each entry adds position and rotation,
  multiplies scale and can replace the inherited material.
* `scatter:{"count":80,"size":[50,0,40],"yaw":[0,360],"scale":[0.7,1.3]}`
  samples uniform position offsets centred on the node in parent axes.
  Optional yaw and uniform scale ranges default to [0,0] and [1,1].
  Add `"materials":["rust","steel","#485652"]` to sample a finish per copy.
  Scatter permits overlap.
* `material` is an inherited named finish or a literal `"#rrggbb"`.
  Each entry in `materials` is a hex string or an object with `color`
  (8-bit sRGB hex), `roughness` (0.02–1), `metallic` (0–1),
  `emission` (0–2), `surface` and optional `engraving:[width,height]`
  in metres (0–256 per component). Default finish is #ffffff,
  roughness 0.7, metallic and emission 0, plain. Native surface names
  are `plain`, `brick`, `window`, `concrete`, `asphalt`, `metal`,
  `water`, `foliage` and `lamp`. Use a window surface on a simple distant
  tower. Use a facade for individually placed panes in close shots. For a
  static light fixture, try `{"color":"#ffbc66","surface":"lamp","emission":1.4,"engraving":[8,0]}`.
  The first engraving value sets the light radius in metres (1–64, default
  13). Moving fixtures retain emission. Only static fixtures contribute to
  the baked light map.

### Primitive fields

| type | Fields and conventions |
| --- | --- |
| box | Required `size:[width,height,depth]`. Optional rounded `bevel` radius below the shortest half-extent, `segments` per bevel from 1 to 8, default 2. |
| sphere | `radius` defaults to 1. Smooth indexed normals. `segments` around Y defaults to 24, `rings` pole to pole defaults to 12. Use scale for ellipsoids. |
| cylinder | Y aligned. `radius` and `height` default to 1. Optional `topRadius` for taper. `segments` defaults to 24, `caps` defaults to true. |
| lathe | Revolve a `profile` of [radius,y] pairs around Y, bottom to top. Positive radii. Make a rolled rim by adding close profile points. Same caps and segments as cylinder. |
| extrude | A closed local XY `profile` of [x,y] pairs, with `depth` centred along Z. Simple concave polygons work. Leave out the repeated closing point, holes and collinear turns. |
| tube | A `path` of [x,y,z] points and positive `radius`, with `segments` default 12. Smooth sides, optional `caps:false`. |
| sweep | Carry a closed XY `profile` along a 3D `path` with flat sides and optional `caps:false`. Like tube, uses transported section frames. Optional `up:[x,y,z]` sets the starting section's Y direction projected perpendicular to the path. Default +Y, with automatic fallback for vertical paths. |
| facade | A front-facing (+Z) grid of panes. See below. |
| mesh | Triangle data, optional vertex colors, normals and morph poses. See below. |
| obj | `text` is inline Wavefront OBJ data. See below. |

Provide enough path samples for a smooth bend. Avoid coincident points, exact
reversals and bends tighter than the section. Rotate an extrusion by -90°
around X to make a floor from a footprint. These are independent example nodes.

```json
[
  {"type":"extrude","depth":0.6,"profile":[[-2,0],[2,0],[2,1],[0,1],[0,3],[-2,3]]},
  {"type":"lathe","profile":[[0.32,0],[0.32,0.1],[0.21,0.17],[0.18,3.8],[0.24,3.9]]},
  {"type":"tube","radius":0.06,"path":[[0,0,0],[0,2,0],[0.06,2.14,0],[0.2,2.2,0],[3,2.2,0]]},
  {"type":"sweep","profile":[[-0.05,0],[0.05,0],[0.05,0.1],[-0.05,0.1]],
   "path":[[0,0,0],[0,0,4],[0.5,0,8],[2,0,12]]}
]
```

### Facades

```json
{"type":"facade","id":"east","position":[0,30,5.01],"size":[16,60],
 "columns":8,"rows":20,"gap":[0.45,0.75],"material":"glass",
 "lit":["light","#ffce91"],"litChance":0.34,"frame":"shell","frameWidth":0.08,"frameDepth":0.12}
```

Place the grid slightly in front of a wall. `size:[width,height]` spans all
cells. Each cell loses `gap:[x,y]` (default [0,0]) across its full width
and height. `lit` accepts a single finish or a list and applies it to a
seeded subset of panes (`litChance` defaults to 0.35). Omit `frame` for
four vertices per pane. Supplying a frame finish adds raised rails along
cell boundaries, with width 0.05 and depth 0.08 by default. For a skyline,
scatter groups combining a box and facade. Offset each face by at least
the clip's spatial precision to prevent z-fighting.

### Animation, joints and blend shapes

Give `keyframes` in strictly increasing seconds, using `time` and any
combination of position, rotation, scale and mesh `weights`. Values replace
the local pose. At zero the node starts at its base pose unless a zero key
overrides it. Omitted values carry over from the previous key. The last
pose holds. `curve` defaults to `linear`, with `smooth` for smoothstep
between keys. Euler angles are unwrapped, so a full spin ends at 360°.
Place a moving group at a joint, then offset rigid child meshes from it.
Every child key is evaluated at the same time as its parent.

`fps` sets the integer sampling rate for an animated branch, 1–120.
Default is up to 8 samples per second, adjusted down for long shows.
Producer interpolates positions and normals between samples at draw time.
For a repeating motion set `loopSeconds` on the branch root. The product
of this period and fps must be integral. Match endpoint and start poses to
avoid a visible seam. Descendants share the animated ancestor's clock.
To combine two different periods under one parent, author their keys
over a common period. For a normal nonrepeating action the compiler
includes a final held pose so the native clip cannot wrap during the show.

For a detailed translating vehicle, put its `nodes` inside a world actor.
The actor's `move` path drives all its parts using the native scene graph.
The body then needs just one pose. Reserve local keyframes for hinges,
steering, wheel spin and deformation. This actor can be added to `actors`
in the first example, with the same named materials.

```js
const trolley = {
  id:'trolley', position:[-8,0.5,0],
  move:[{time:6,position:[-1,0.5,0]},{time:12,position:[8,0.5,0]}],
  nodes:[
    {type:'box',material:'shell',size:[1.6,0.3,0.9],bevel:0.04},
    {type:'group',position:[-0.55,-0.27,0.48],repeat:{count:2,step:[1.1,0,0]},
      fps:12,loopSeconds:1.25,keyframes:[{time:1.25,rotation:[0,0,-360]}],
      children:[
        {type:'cylinder',rotation:[90,0,0],radius:0.23,height:0.08,material:'#292929'},
        {type:'box',position:[0,0,0.05],size:[0.04,0.38,0.02],material:'shell'}
      ]}
  ]
}
```

```json
{"type":"mesh","vertices":[[-1,0,0],[1,0,0],[1,2,0],[-1,2,0]],
 "indices":[0,1,2,0,2,3],"colors":["#473134","#473134","#dd9955","#dd9955"],
 "poses":{"bend":[[-1,0,0],[1,0,0],[1.3,2,0.5],[-0.7,2,0.5]],
          "lift":[[-1,0,0],[1,0,0],[1,2.4,0],[-1,2.4,0]]},
 "loopSeconds":2,"fps":12,"curve":"smooth",
 "keyframes":[{"time":1,"weights":{"bend":0.8,"lift":0.25}},
              {"time":2,"weights":{"bend":0,"lift":0}}]}
```

Use zero-based triangle indices wound counterclockwise from outside.
Positions are [x,y,z]. Supply a hex `colors` array to replace the material
color per vertex. Optional unit `normals` give explicit static shading.
Omit normals on morphing meshes. Normals are recomputed from incident
triangles at each pose. Duplicate vertices at hard creases. Each named
`poses` entry supplies absolute positions for every base vertex. Each
weight in [0,1] adds that fraction of the corresponding displacement
from the base. The weights are independent. Avoid collapsed triangles
at any sampled time.

`{"type":"obj","text":"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3"}`
imports a static surface. Supports triangle and convex quad faces, positive
and negative position indices and optional normals in v//vn or v/vt/vn
references. UVs, object names, smoothing groups and material directives
are ignored. Supply one construction finish per import. No MTL, image,
external mesh path or command is loaded. Triangulate complex faces first.

### Budgets and tuning

* One geometry pass accepts up to 128 native objects and 64 MiB of clips.
  `maxObjects` can reserve slots, e.g. 124 for four additional panels.
  Equal roughness, metallic, emission, engraving and animation clocks
  can batch together even across different colors or surface codes.
  Spatial partitions keep nearby parts together for precision and culling.
* A clip contains up to 65,535 vertices, 300,000 indices and 600 poses.
  Its byte count is 16 + 4 × indices + vertices × (4 + 16 × poses).
  Static geometry has one pose. A moving box costs 24 vertices before
  bevels. A ten-second movement at 6 fps has 61 poses. A two-second spin
  loop at 12 fps uses 24. Use fewer samples for long linear movements,
  short loops for rotors and more samples for fast turns. Keep stationary
  walls out of moving groups.
* The compiler rejects excessive input and invalid geometry with context.
  Keep object centres inside ±1,000 m. Coordinates within a batch use
  signed 16-bit quantization. A 65 m span represents about 1 mm per step.
  Keep submillimetre details out of kilometre-scale shapes.
* Run `node --test scripts/authoring/native-stage/construction.test.mjs`
  from the repository root to verify geometry and decode sample poses.

### Weighted skeletons

For deformable joints supply a mesh with `skin.joints` and `skin.weights`.
A joint accepts a bind-space pivot, optional earlier parent index, and the same
local transform channels, curve and keyframes as a node. Parent -1 is the root.
Weights are one list per vertex, each with 1–4 [jointIndex,weight] pairs adding
to one. Shape keys run before linear blend skinning. Normals are regenerated
from the deformed triangles. Omit explicit normals. Set fps and loopSeconds
on the mesh or its animated branch. The native clip retains sampled poses.
The original skeleton and curves remain editable in the recipe.

For example, for three vertices use a root and a hinged second joint.

```js
skin: {
  joints: [
    {},
    {parent:0, pivot:[0,1,0], keyframes:[{time:1, rotation:[0,0,35]}]}
  ],
  weights: [ [[0,1]], [[0,.5],[1,.5]], [[1,1]] ]
}
```

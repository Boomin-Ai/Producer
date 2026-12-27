# Bake a Blender mesh for a native set

The optional worker samples one animated mesh from a trusted local Blender
file. Producer reads the resulting geometry from the set package at playback.
Blender runs in a separate background process only during authoring.

## Check the host

Use Python 3.9 or later and a local Blender with the face corner normals API
(target Blender 4.2 or newer). The worker looks on PATH and in the usual macOS
application folder. Supply `--blender /path/to/blender` to choose the executable.

```sh
mkdir -p Stage/assets
python3 scripts/authoring/blender-bake.py Shot.blend Sculpture Stage/assets --preflight
```

Check `ready` in the JSON. Preflight validates the input path, output location,
timing arguments and executable availability without loading the project. Mesh
and topology checks happen when you bake. Use files you trust. The worker uses
[Blender's factory startup and disabled automatic script execution](https://docs.blender.org/manual/en/dev/advanced/command_line/arguments.html?highlight=command+line).
The background process still has access to local files. Bake any
Python-dependent animation into the source project first.

## Export and bind

```sh
python3 scripts/authoring/blender-bake.py Shot.blend Sculpture Stage/assets \
    --start 1 --frames 90 --fps 30 --scale 0.5
```

Choose a mesh by its exact name in the active view layer. This samples three
seconds, starting at Blender frame 1. Scene frame rate and subframes determine
the sampled poses. Producer loops from the last sample to the first. For a
seamless cycle, leave out a duplicate end pose.

The worker writes a new `<sha256>.vclip` to the existing staging directory.
It also accepts a new file path ending in `.vclip` for inspection. No existing
files are replaced. Use the returned `mesh` object as the value of an object's
`mesh` in a native set geometry pass, retaining the other material and transform
fields. Place the digest-named file in the set's `assets` directory before
packaging. Producer verifies the file by digest. The optional `phase` offset is
in seconds. This asset format is available to sets and shows using those sets.
The editorial geometry profile still accepts primitives only. Change poses in
Blender and rebake to a new digest. Set transforms, tint, roughness, metallic
amount and live lighting remain editable in Producer.

## Supported data and limits

- Evaluated world-space positions map from Blender XYZ to Producer X, Z, −Y.
  Reduce `--scale` if any coordinate approaches ±4. Positions use 1/8192 units.
- [Mesh face corners](https://docs.blender.org/api/current/bpy.types.Mesh.html?highlight=_sel)
  retain split normals and first-frame viewport diffuse colors. Material node
  graphs, images, animated colors, lights, cameras and bones stay in Blender.
- Triangles and corner order must stay constant. Triangulate before deformation
  when animated quads change diagonals. Realize instances and bake simulations
  before export. Degenerate normals, singular transforms and topology changes
  fail the bake.
- Maximum input file size is 512 MiB. Clips allow 2–600 samples at 1–120 fps,
  65,535 face corners and 100,000 triangles. This importer limits a bake
  to 32 MiB. A native scene accepts 64 MiB across distinct vertex clips. One clip requires
  `16 + 12 × triangles + (4 + 16 × frames) × corners` bytes.
- The process times out after 180 seconds. A failed bake leaves no partial
  published clip. Run `python3 -B scripts/authoring/test_blender_bake.py -v`
  for host checks and the optional Blender integration test.

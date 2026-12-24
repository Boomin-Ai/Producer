# Exchange stage worker

The Exchange is an editable set built from `exchange.json` and a local Cycles worker. The worker exports a studio plate, two monitor rectangles and a Blender project per angle and orientation. The score, segment state, live camera and graphics stay in Producer. Rebuilding the stage takes place off the live path.

Run from the repository root with Blender 4.2, macOS supplemental fonts and FFmpeg. Use a new output directory for a new revision. The scripts replace files with matching output names. The optional Blender worker executes local Python, so use the reviewed scripts here and a local recipe.

```sh
stage=scripts/authoring/stage
blender -b --factory-startup --disable-autoexec -t 3 --python-exit-code 1 \
  --python "$stage/exchange.py" -- --out ./House --long-edge 1280 --samples 22

blender -b --factory-startup --disable-autoexec -t 3 --python-exit-code 1 \
  --python "$stage/exchange.py" -- --out ./House/WideAngle --long-edge 1280 \
  --coverage .84 --frame 41 --samples 33

blender -b --factory-startup --disable-autoexec -t 3 --python-exit-code 1 \
  --python "$stage/mint.py" -- --out ./House --samples 13 --ffmpeg "$(command -v ffmpeg)"
```

## Edit and re-bake

- Copy `exchange.json` and supply the copy with `--recipe`. Edit the three title parts, colours, seed, lens in millimetres, exposure in stops, display rectangles or louver mechanics. The seed controls the skyline. The 30 fps louver animation uses eight integration steps per frame, with mass, drag, torsional stiffness and impulse scale exposed. `--frame` selects a pose between 1 and 150.
- The Program camera has a locked projection. `--coverage` moves the camera back, keeping the displays centered around the optical axis. Use `geometry.json` from that particular render. Each `wide` and `tall` entry contains `host` and `data` in normalized, top-left XYWH. Projection is checked to 0.51 output pixels before rendering. Physical placement still needs art direction when moving displays or changing the title.
- `--view wide` and `--view tall` render individual views. The default is both. Width and height follow the requested long edge and the native 16:9 and 9:16 framing.
- Optional `--host-image` and `--data-image` bind local PNG or JPEG stills to the actual emitter materials. The rendered image and .blend may then contain sensitive imagery or local paths. Keep those outputs private. The standard clean plates use neutral screen lighting and reflections. Their reflections do not change with live inputs.
- `--boom --frame 18` selects the alternate constrained camera. It tracks the marquee before settling on the studio. Use a separate output directory. The angled shot intentionally omits the rectangular compositor manifest. Edit geometry directly in `wide.blend` or `tall.blend` for further customization, then render again. Manual edits are local to that project and do not update the recipe.
- The mint worker creates a 48-frame loop around the Y axis, with a dwell on the obverse and a banked turn. `coin.blend` includes the animation, light cards, lettering, raised laurel, enamel and reeded edge. The transparent atlas `coin.png` uses row-major order and straight alpha. Read the dimensions and cadence from `coin.json`. The default frame cell is 264 square, with 8 columns and 6 rows. Set `--letter`, `--reverse`, `--head`, `--tail`, `--gold`, `--enamel` or `--signal` to change the die. `--study 0` renders only the first pose.
- Typeface lookup uses local macOS fonts with Blender's built-in font as a fallback. Alternate font metrics can affect letter spacing. No fonts are bundled.

Run `python3 -B -m unittest discover -s scripts/authoring/stage` to verify the recipe, projection math, spring response and spin timing. These tests require neither Blender nor a live camera.

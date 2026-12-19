# Shutter blur and layer blending

In Dev, select a Motion composition, open **Layers** and pick a layer. Set **Shutter** to **180°** to expose half a frame. At 30 fps that gives a 1/60 second exposure. Animate Position X, Position Y, Size or Angle, then scrub through the fastest part of the move and compare with **Off**. Choose a **Blend** mode on a layer that overlaps earlier artwork in the same composition.

## A light sweep

Paste this cue into the `motion` array of a [Producer authoring plan](MOTION-KIT.md). Two colored lights travel across a dark dial. The narrow reflection turns as it crosses the center. The last layer trims the artwork to a soft circle. Select each layer independently to adjust its timing and color.

```json
{
  "id": "light-sweep", "text": "Light sweep", "start": 0, "duration": 48,
  "composition": {
    "layers": [
      {"id":"dial","kind":"disc","size":0.32,"width":1,"detail":0,
       "color":"#1B2843","accent":"#0E1026"},
      {"id":"violet","kind":"haze","size":0.29,"width":1,"detail":1,
       "color":"#F1488B","accent":"#6314BC","blend":"screen","shutter":180,
       "keyframes":[{"offset":0,"x":0.34,"y":0.57,"easing":"ease"},{"offset":1,"x":0.66,"y":0.43}]},
      {"id":"blue","kind":"haze","size":0.24,"width":1,"detail":1,
       "color":"#61F5FF","accent":"#1768DE","blend":"screen","shutter":180,
       "keyframes":[{"offset":0,"x":0.66,"y":0.43,"easing":"ease"},{"offset":1,"x":0.34,"y":0.57}]},
      {"id":"glint","kind":"neon","size":0.41,"width":0.04,"detail":0.7,
       "color":"#D8F9FF","accent":"#FFCEE6","blend":"add","shutter":270,
       "keyframes":[{"offset":0.25,"x":0,"angle":58,"easing":"ease"},{"offset":0.75,"x":1,"angle":83}]},
      {"id":"rim","kind":"iris","size":0.32,"width":1,"detail":0.035}
    ]
  }
}
```

For a simple shape, set `shutter` directly on the cue. The `shutter` recipe in the motion kit is a separate wipe animation.

```json
{"id":"marker","shape":"disc","size":0.04,"start":0,"duration":30,"shutter":180,
 "keyframes":[{"offset":0,"x":0.15,"easing":"ease"},{"offset":1,"x":0.85}]}
```

## Blend modes

Layers draw from bottom to top in array order. Blending uses premultiplied display colors and preserves transparency. Only the layers in this composition contribute to the backdrop. A pass over empty space keeps the source color. Camera images, footage and neighboring titles stay outside the blend.

| `blend` | Use |
| --- | --- |
| `normal` | Keep the primitive's standard paint behavior. Emissive particles and flares retain their light response. |
| `screen` | Brighten overlapping colors for soft lights. Black leaves an opaque backdrop unchanged. |
| `multiply` | Tint and darken a surface with a translucent shadow. White leaves an opaque backdrop unchanged. |
| `add` | Sum light and clamp to the available alpha. Lower opacity to avoid clipping highlights. |
| `difference` | Subtract the darker channel from the brighter one. An opaque white layer inverts an opaque backdrop. |

Iris and path masks use normal masking only. A mask can have its own shutter angle. A later layer draws above the mask. To blend multiple shapes, author them together under `composition.layers`.

## Sampling and cost

`shutter` accepts integers from 0 to 360 degrees. Zero is the default. Four equally weighted samples cover a centered exposure. At 360° the samples fall at −3/8, −1/8, +1/8 and +3/8 frame relative to the playhead. The sampler evaluates the native key easing at each time and holds the nearest endpoint beyond the curve. Reversing direction or jumping to a frame requires no playback history.

The sampled properties are the layer's `x`, `y`, `size` and `angle` curves. The parent pose, procedural speed, opacity and shape parameters stay fixed during the exposure. To blur a spinning polygon, key its angle and set speed to zero. This effect applies to native Motion artwork only.

Static transforms use a single sample. Very fast motion can separate the four samples into visible steps. Shorten the exposure or extend the move if that happens. Full-frame procedural layers cost more to sample than small shapes. For a show, test the finished project in both orientations with the playback checks in [Motion workflow](MOTION-WORKFLOW.md).

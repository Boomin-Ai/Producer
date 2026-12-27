# Light Wheel

In Producer Dev, add **Light Wheel** from the Motion library, then select the 19-second clip. Open **Layers** in the Inspector. Select a control group to edit it. The diamond beside a number sets a key at the playhead.

Try changing the wheel color over the water around 14 seconds. Watch the reflection, spray and light on the surface change together. To animate the camera, set a zoom key here and a second one farther down the timeline. To fade the entire shot, use clip opacity. Wheel intensity controls the light source alone.

| Group | What you can change |
| --- | --- |
| Wheel | Emission color, radius, tube radius, travel speed, path bend, bank, intensity and horizontal or vertical framing |
| Shore | Shoreline placement, sand relief, waves, wake and reflection strength |
| Spray | Particle height and density |
| Lighting | Sky light, mist, exposure, glow and grain |
| Camera | Yaw, height, distance, zoom and camera travel |

Both views sample the same time, position and physical settings. Portrait has its own framing and focal length. Use the clip's portrait placement for a different crop. Cutting the clip preserves its source time and accumulated travel. The default crossing is at 5.8 seconds at 2.9 m/s. The shoreline stays at that distance when you change the speed.

## Authoring a project

Run this from the source checkout with an unused destination.

```sh
node scripts/producer-story.mjs draft examples/motion/light-wheel.json "$HOME/Movies/Wheel.produceredit"
```

The example uses a single composition. Its five layer kinds are `lightWheel`, `shore`, `spray`, `atmosphere` and `dolly`. Use at most one of each. Add overlays after the wheel. To animate wheel speed, set the wheel layer's `keys` to the following array.

```json
[
  {"at":0,"property":"speed","value":2.9,"easing":"ease"},
  {"at":120,"property":"speed","value":4.2,"easing":"linear"}
]
```

Travel is the integral of speed. When working with a trimmed clip, keep the serialized travelOrigin field. The Inspector's emission color is a color swatch. The 25 numeric properties can take keys. The camera path, particle model and lighting algorithm live in the built-in Metal effect. Projects store data and do not load custom shader code.

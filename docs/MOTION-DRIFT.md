# Drift · camera and action in Producer Motion

Select an Evolution or Light Wheel clip in Timeline preview. The controls are in Inspector → Layers. Click **Fly** while paused. **WASD** moves relative to the current camera, **Q/E** lowers or raises it, and dragging the picture or using the arrows aims. Hold Shift to move quickly or Z for fine positioning. Finish a move with the button, or press Escape to exit. **Key pose** stores the camera at this frame. Move the playhead, then fly and key again. **Reset to dolly** returns to the authored rig.

**Freeze world** holds procedural motion from the playhead. Scrub ahead and choose **Resume world** at the frame where action should pick up again. The Time layer accepts 0–4× world speed. Camera keys and deliberate edits to the shape, light or altitude still follow the timeline. The base camera tracks the actor. Flight controls offset it locally, so freezing the action is the easiest way to orbit a suspended spray.

## Authoring

A composition has one opaque actor, either `lightWheel` or `evolution`. An existing wheel can acquire Flight and Time on first use. Each control layer is unique. An actor and ordinary Motion titles can be composited together. The maximum remains 16 layers and 64 keys per layer. Store animation as property, frame, value and easing on the layer. For example, this composition holds movement at frame 75 for three seconds at 30 fps, while the camera crosses the glider.

```json
{"layers":[
  {"id":"actor","kind":"evolution","color":"#4BDFFF","speed":1.8,"detail":0.6,"blur":0.12},
  {"id":"camera","kind":"dolly","detail":0,"keys":[
    {"property":"angle","at":75,"value":-60,"easing":"ease"},
    {"property":"angle","at":165,"value":60}
  ]},
  {"id":"flight","kind":"flight","opacity":0,"speed":0},
  {"id":"time","kind":"clock","keys":[
    {"property":"speed","at":0,"value":1,"easing":"hold"},
    {"property":"speed","at":75,"value":0,"easing":"hold"},
    {"property":"speed","at":165,"value":1,"easing":"hold"}
  ]}
]}
```

| Layer | Mapping |
| --- | --- |
| Machine | Stage is detail × 5. Animate between Core, Walker, Rover, Glider, Boat and Sentinel. Speed is m/s, size scales the rig, blur × 10 is altitude in metres, color drives the optic and opacity sets emission. |
| Shore | Speed × 2.9 sets the transition distance in metres, width drives waves and detail drives wake. In Evolution, blur × 10 sets water level in metres. Raise it above the camera to dive. |
| Lighting | The Day, Clear, Sunset, Dusk and Storm swatches choose light rigs. Sky light, mist, exposure, glow and grain animate independently. |
| Camera | Dolly distance, height, yaw in degrees, lens and tracking motion. |
| Flight | X and Y use 0.5 as origin at 10 metres per unit. Speed stores forward offset in metres. Angle is yaw, detail maps to pitch, width × 2 sets lens magnification, and opacity blends the pose with the dolly. |
| Time | Speed integrates to elapsed world time. An independent product integral of actor speed and world rate determines metres travelled. |

The native compositor generates the moving joints, optics, material detail, particles and coast from the current sample. During interactive HD playback the coastline, secondary shadows and reflections use half linear resolution. The machine and spray render at output resolution. The cinema export resolves the full coast at output resolution. No imported movie, remote services or scene scripts are required.

This is a procedural actor with six connected configurations. It does not expose each piston as a timeline object, simulate a fluid volume or solve arbitrary robot dynamics. The lightweight ocean uses a height-dependent transition, surface normals and view-ray attenuation. The celestial light and distant land use an angular field.

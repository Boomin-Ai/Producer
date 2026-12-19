# Undertow in Producer Dev for Apple silicon

Use the Dev bundle's producer command. Each destination must be new.

```sh
./producer set --scene undertow Studio
./producer set-check Studio Proof
jq '.motionScene.components.aurelia.color = [0.1,0.85,1] |
    .motionScene.microphone.floorDb = -44' Studio/design.json > variant.json
./producer set --scene variant.json Variant
```

Open the room in Studio/room or use Studio/set as a portable authored Set. The show title is editable in Set Controls. Drift, Tide and Shoal change presenter framing. Studio/design.json holds the full authored source. Edit it and regenerate to a fresh destination to keep the old room intact. The JSON is a snapshot. Live edits in the room do not rewrite it.

## Scene version 1

An authorSet may include motionScene alongside ordinary looks, controller and layers. It fills the background behind the regular camera and text layers. The first native mesh is medusa. This is a procedural interpretation of Undertow and has no dependency on the original film, a browser or a pre-rendered movie.

- Set clock to live for continuous movement or timeline to follow the transport. Both outputs share the same time and microphone level.
- Use numbers or expressions for camera position, target and vertical field of view in degrees, instance position and radius, glow and deform. An expression evaluates as `base + amplitude * sin(2π * (seconds * speed / period + phase)) + voice * level`. Phase here is in turns. The renderer validates the whole range before mounting. Glow and deform must remain within 0–2.
- Define named components with mesh and RGB color. Give each instance a unique id, component, contraction phase in radians, and landscape and vertical placements. The native pass sorts up to 16 instances with depth, deforms the bells and strands on the GPU and draws particles. Use portraitCamera to override camera in portrait.
- The microphone block maps local peak level in dBFS from floorDb to fullDb with attackMs and releaseMs smoothing. It follows input gain and mute. Set the floor above room noise to reduce idle response. Music and remote guests do not drive the meter. This is level sensing and will also respond to nearby noise.

## Verification

set-check uses synthetic inputs. Compare frames 000 and 001 at the same instant to isolate the voice signal. The timing run uses both outputs. For a real FaceTime and default microphone test on macOS, use a private working directory and run the Dev executable directly.

```sh
PRODUCER_NATIVE_ROOM_HOME="$PWD/DeviceTest" \
  "./Producer Dev.app/Contents/MacOS/producer" --benchmark-motion-set \
  Studio/set undertow --live drift-landscape CameraProof 20
```

This opens the devices, measures Program frame delivery and writes two private stills and report.json. Keep those files local. No broadcast or audio recording is needed. Program publication counts measure the compositor, independent of how frequently the OS presents a window.

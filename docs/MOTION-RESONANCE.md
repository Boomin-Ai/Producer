# Resonance

Resonance is an authored live set for Producer Dev on Apple silicon. The host and guest are regular source slots. The kinetic hall is a native Metal pass under those slots. The two outputs share an animation clock, audio envelopes and cue timing, with independent framing.

## Try it in a private room

Open the Resonance demo via Open Resonance.command. Allow camera and microphone access for the live inputs. In Live program, open Inspector. Select the host to frame the camera, then choose Resonance (Set in a narrow panel) or deselect the host to tune the hall.

* Use Aperture for the circular close-up. Switch to Solo for a wider shot or Duet for a second participant. Assign a guest before taking Duet.
* Speak and pause while watching the Mic meter. Adjust Voice to tune the response without changing the audio mix. Music and Bass follow the program music mix, including pads and movie audio. A muted microphone supplies no voice response.
* Use Pulse light for an accent. Changes to the layout, a guest arriving and new raised hands also cue the stage. Pulse sets the accent strength.
* Switch between Brass, Pearl, Ruby and Violet. Tune the surface and light, then choose Drift, Push, Orbit or Still. Still locks the virtual viewpoint. Set Motion to zero to limit the movement of the stage itself.
* Reset restores the stage defaults. Adjustments affect both program outputs. Rehearse privately before going live.

## Build another variation

Run these commands from the Dev folder. Use new output directories.

    ./producer set --scene resonance Hall
    ./producer set-check Hall HallProof
    jq '.resonance.palette=2 | .resonance.camera=1' Hall/design.json > Ruby.json
    ./producer set --scene Ruby.json RubyHall

The design is an authoring snapshot. Subsequent Inspector changes belong to the room. The set check exercises fixtures. A device run is needed for actual camera and microphone timing.

The room protocol accepts one parameter per command, as shown below.

    {"op":"resonance","key":"palette","value":2}
    {"op":"resonance","key":"camera","value":1}
    {"op":"resonance","key":"trigger","value":1}

Palette and camera are zero-based, in the order shown above. The remaining design fields are roughness (0.05–1), light (0.2–2), reflection (0–1.5), haze (0–2), depth (0–1), motion (0–2), speed (0.1–2), voice, music and bass (0–3 each), and event (0–2). A trigger fires once and is never a saved setting. Send reset with value 1 to restore all defaults.

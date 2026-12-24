# From promo to live set in Dev

Use the executable inside "Producer Dev.app/Contents/Resources/ProducerMotion/author/producer" as producer. The wrapper includes Node, FFmpeg and the authoring tools. No checkout, API key or browser is required for native projects. Optional web conversion still needs installed Chrome and playwright-core. Use a new directory for every output. Use paths to .produceredit directories as SOURCE. Don't modify a running room's files.

1. Run `producer contract`, `producer inspect SOURCE` and `producer library list`. See PRODUCER-AUTHORING.md, MOTION-LIBRARY.md and MOTION-KIT.md for plans. Substitute `producer` for `node scripts/producer.mjs` in those guides.
2. Optional `producer pulse SOURCE music size 0.03 0.12` returns start, duration and up to 64 editable linear keyframes. Replace music with an audio clip ID. Use keyframes on a shape layer in a composition with the same duration, or use property scale on video. Supports size, width, detail, opacity, scale. Measures original audio within source trim before gain and effects, up to 1800 frames. Re-run after trimming or replacing the audio.
3. Run `producer preview SOURCE plan.json` then `producer apply SOURCE plan.json Promo.produceredit`. Include music explicitly if replacing shots. Use `producer review Promo.produceredit`.
4. Run `producer frame Promo.produceredit Still 42` for Wide.png and Tall.png at frame 42. Use `producer export Promo.produceredit Movies` to render both orientations through the app's native timeline renderer, with decoded video checks. Use `producer benchmark Promo.produceredit Playback` for private 30 fps simultaneous 1080p playback. Keep that window visible and run performance measurements alone.
5. For an editable camera show, run `producer set Promo.produceredit Show studio-name --timed --sources=camera --with-timeline --show` on a 30 fps edit with one geometry cue and one input. Open the linked source tab for materials and animation, then **Show run** for segment timing. See [Render Graph](MOTION-SCENE-GRAPH.md) for source roles, live preview and export.
6. For the compact badge layout, run `producer set Promo.produceredit Show studio-name` with 1–64 shape compositions without world/media bindings. Their artwork loops in chronological order in a header badge. Choose a legible show name and readable headlines. Camera, guest and screen sources replace recorded promo footage. There is no soundtrack on Program. The portable Set is Show/set. The editable input is Show/design.json. Run `producer set-check Show Rehearsal` for isolated rehearsal frames and timing. No real camera, broadcast or publishing is started by those commands.

## Open timeline

For an explicitly opted-in private Dev session (LIVE-EDIT.md), use `producer live inspect ROOM > state.json`, `producer live preview ROOM state.json ops.json`, then `producer live apply ROOM state.json ops.json`. Preview runs the native validator and returns the proposed document without committing. Apply is one Undo. Refresh state after each change. Example ops.json is [{"op":"rename","name":"Make the cut"}].

## Scoped agent tools

Run `producer serve-dev SOURCE DRAFT_DIRECTORY` as a local stdio MCP command with an existing private draft directory. It adds producer_library, producer_build and producer_frame to the six detached tools. Ask for frame 42 on the source or a slug created by producer_apply in this session. Both orientations return as images. Setting PRODUCER_AGENT_ROOM on this command also enables producer_live_inspect, producer_live_preview and producer_live_apply on the single opted-in room. Only grant this to a trusted agent. Omit that environment variable to keep the live timeline inaccessible. The ordinary serve command retains its original six tools.

## Repeatable playback test

Run `producer verify SOURCE NEW_DIR 3` for three independent simultaneous playback trials. The command records every trial under NEW_DIR and exits nonzero if any misses the target. Check summary.json for both drawn counts, draw gaps over 50 ms, scrub and edit latency, and audio drift. An audible project must use the audio clock without resyncs and stay within a frame. A single passing run cannot qualify the whole edit.

In Dev the UI test drives edits and scrubs at up to 60 inputs per second and uses
Studio's normal display heartbeat for playback. To also exercise the independent
16 ms timer throughout playback, run `PRODUCER_DEV_STRESS_TIMER=1 producer verify SOURCE STRESS_DIR 3`.
The same frame, pacing and audio checks apply. Report both runs separately.

Each view in a new Dev playback report includes a pacing object. The p95us, p99us
and maxUs fields measure intervals between first UI submissions in microseconds.
Each gapIntervals pair gives the one-based interval number and duration above
50 ms. These track UI submissions, not physical scan-out. Look at the missed
counts as well, since intervals only cover frames that actually reached the UI.

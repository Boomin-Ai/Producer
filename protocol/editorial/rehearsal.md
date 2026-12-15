# Rehearse the Edit desk

Run these checks from `crates/production-runtime/desktop` after setting up the native development toolchain. On Apple Silicon use the same packaged FFmpeg executable as the app. Set `LIVE_TEST_FFMPEG` to its absolute path. Use a local disk with several GiB free. Proxy generation reserves 2 GiB for the system.

## A portable workload

The [generator](../../crates/production-runtime/desktop/src/nle/rehearsal.rs) uses FFmpeg test patterns and tones. Each source is 3840 × 2160 H.264 at 24000/1001 fps with 48 kHz stereo PCM. The edit runs for 450 frames at 30 fps with portrait crops, color corrections, fades and a 15-frame dissolve. Media and autosave paths stay inside the new test directory. The generator refuses to replace an existing directory.

```sh
export PRODUCER_MONITOR_FIXTURE="$(mktemp -d)/six-shots"
cargo test --locked generate_six_shot_fixture -- --ignored --nocapture
cargo test --locked road_trip_project_round_trip -- --ignored
cargo test --locked local_assistant_six_shot_review -- --ignored
```

The first round trip checks source marks, tab identity, an independent duplicate, a lane move, a grade and a timed graphic. The second runs the Assistant tool handlers locally. It verifies six original and six changed images, shortens the duplicate, moves a clip, adds motion and a filter, authors timed text, rejects a second approval, undoes and redoes the batch and checks a reopened save against the equivalent manual edit. Neither test needs model credentials or sends media to a provider.

## Playback and delivery

On macOS run the following in the same shell. The benchmark builds disposable derivatives, checks the source and cached stereo mix at three seek positions, then measures silent picture playback to native surfaces.

```sh
export PRODUCER_MONITOR_BUILD_CACHE=1
export PRODUCER_MONITOR_REPEATS=3
export PRODUCER_MONITOR_QUALITY=540p
export PRODUCER_MONITOR_VIEW=landscape
cargo test --locked private_monitor_benchmark_offline -- --ignored --nocapture
export PRODUCER_MEDIA_PROJECT="$PRODUCER_MONITOR_FIXTURE"
export PRODUCER_MEDIA_EXPORT="$(mktemp -d)/movies"
cargo test --locked local_project_dual_delivery -- --ignored --nocapture
```

Unset `PRODUCER_MONITOR_VIEW` to exercise both views. Choose `1080p` to test an HD proxy. Add `PRODUCER_MONITOR_PREPARE_HD=1` to measure the preparation cost and prepared playback separately. Record preparation seconds, size, skips per view, both edge frames, startup, elapsed duration and worst clock error. Each seek trace includes 24 discontinuous positions, 32 consecutive frames, their reverse and a warm loop. Each repeat after that trace is another playback run.

Use `PRODUCER_MONITOR_STRICT=1` for a performance gate after initial measurement. It rejects missed pictures, startup of 150 ms or more and picture drift beyond the rounded frame budget. The default run reports performance even if the machine misses those targets. Every run checks first and last frames and fails if any cached PCM value differs from the source mix by more than one 16-bit step.

Surface submission excludes the window compositor and physical display. The offline clock excludes the output device. For comparisons keep the machine, source media, trim points, grades, transitions, title timing, visible views and output resolution fixed. Record device sync and input-to-display delay separately.

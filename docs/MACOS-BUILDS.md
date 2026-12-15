# macOS builds

The native Apple Silicon studio lives in `crates/production-runtime/desktop` on `main`. Intel Mac uses the Tauri desktop from [maintenance/tauri-0.4](https://github.com/Boomin-Ai/Producer/tree/maintenance/tauri-0.4). The [maintenance build contract](https://github.com/Boomin-Ai/Producer/blob/maintenance/tauri-0.4/docs/MACOS-BUILDS.md) records its native guest feature, physical camera qualification and installer procedure.

## Local setup

On an Apple Silicon Mac, install Rust, Xcode Command Line Tools and GitHub CLI, then authenticate GitHub CLI to read the engine artifact.

```sh
make setup
make check
make dev
```

Setup downloads the engine selected by `engine/obs.lock` and verifies its checksum, architecture, browser helpers, camera components and muxer. On a Mac with a bundled dev candidate in `$HOME/Documents/Codex/Producer Dev/Producer Dev.app`, `make dev` opens that bundle or brings its running instance forward. Set `PRODUCER_DEV_HOME` to choose another candidate directory. Use `make dev-compat` for an intentional second instance with a fresh studio under `Compatibility/`. Use `make dev-source` to compile and run the current Rust checkout. On machines without a configured bundle, `make dev` runs the checkout. Use the bundled candidate below to exercise the Chromium Studio Browser with its shipping helpers. Keep development and production profiles separate when testing capture ownership.

## Publication and concurrent work

Coordinate shared engine and signing work in issue [#131](https://github.com/Boomin-Ai/Producer/issues/131). Record the source SHA, engine lock, artifact hashes and actual physical acceptance for each candidate. For Apple Silicon, preserve the signed updater archive verified against the existing public key. The general Tauri release and its updater metadata are maintained on the maintenance branch.

Use `scripts/codesign-with-retry.sh` for explicit signing operations. It keeps
all signing arguments and secure timestamps, retrying only the exact Apple
“timestamp service is not available” diagnostic, at most three times with
5/15-second delays. Other diagnostics and signature failures stop immediately.
Never remove timestamps to recover a production signing outage.

Use `scripts/notarize-macos-artifact.sh` for accepted app/installer submissions.
It retries only known transient Apple ticket errors with fixed bounded
delays, and separately staples and validates unchanged accepted bytes.
Signature failures and unclassified errors fail closed. An Accepted result
alone does not prove that an offline ticket was attached. Preserve accepted
candidate bytes and sanitized status so a delivery outage does not require
recompiling the native app.

## Rune Apple Silicon candidate

The native candidate builds a fresh `Producer.app` using the desktop target's
macOS Info.plist and the root application artwork. It fetches the matching
arm64 engine artifact for `engine/obs.lock`, builds the camera plugin and
both system extensions from that lock's OBS revision, and stages the CEF
framework and recording muxer from the engine. The Studio Browser helpers
build against the matching pinned CEF SDK. RTC is built against the pinned
WebRTC SDK. The FFmpeg and GitHub CLI downloads are checksum-verified.

The candidate stages Producer Motion during bundle assembly. The script verifies
the Apple Silicon Node distribution by SHA-256 and installs the locked Canvas
modules with lifecycle scripts disabled. For a cached build, point
`PRODUCER_MOTION_NODE_ARCHIVE` to the same official Darwin arm64 tarball.
The worker runs without a JIT. Both native components are signed before the
host application. The candidate tests Wind, Orbit and Spoken in both frame
orientations and runs a pixel check after signing and after the isolated upgrade.
Run `bash scripts/producer-motion.sh check /path/to/Producer.app` to check a bundle.

On a clean Mac runner with Rust, Xcode CLI tools, GitHub CLI, npm, simde,
minisign, and access to the engine artifact, set `RUNNER_TEMP` to a scratch
directory and `VERSION` to the native crate version. Prepare and compile the
bundle with these commands.

```sh
bash scripts/native-silicon-candidate.sh build
GITHUB_ENV="$RUNNER_TEMP/chromium.env" bash scripts/chromium-dev.sh sdk
export PRODUCER_CEF_ROOT="$RUNNER_TEMP/chromium-sdk"
bash scripts/chromium-dev.sh helpers
bash scripts/native-silicon-candidate.sh test
bash scripts/native-silicon-candidate.sh compile
```

The staged bundle is under `$RUNNER_TEMP/native-stage/Producer.app`. The candidate workflow builds and verifies the bundle on an Apple Silicon runner.

The `sign` step signs the nested components and both camera providers, signs
the host app with its installation entitlement, checks the profile and camera
identities, and notarizes the app and DMG. Generation of an updater signature
uses `scripts/sign-native-updater.sh ARCHIVE` with the existing signing key.
It verifies the minisign signature against `shared/updater/producer.pub`
before writing the base64 signature envelope expected by existing installs.

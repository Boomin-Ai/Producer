#!/bin/bash
set -euo pipefail
desktop=crates/production-runtime/desktop
app="$RUNNER_TEMP/chromium-permission-test/Producer Chromium Dev.app"
mkdir -p "$(dirname "$app")"
cp -cR "$RUNNER_TEMP/native-stage/Producer Chromium Dev.app" "$app"
# Only the synthetic media devices and macOS hardware permission boundary
# differ in this test binary. The original archived app keeps its native devices.
PRODUCER_CEF_SITE_PERMISSION_FIXTURE=1 cargo build --locked --release --manifest-path "$desktop/Cargo.toml"
cp "$desktop/target/release/producer-native-room" "$app/Contents/MacOS/producer"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
xcrun swiftc "$desktop/scripts/chromium-input.swift" -o "$RUNNER_TEMP/permission-driver"
python3 scripts/test-chromium-permission.py "$app/Contents/MacOS/producer" "$RUNNER_TEMP/permission-driver"

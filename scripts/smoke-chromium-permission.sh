#!/bin/bash
set -euo pipefail
desktop=crates/production-runtime/desktop
overlay="$RUNNER_TEMP/permission-overlay"
case "${1:?expected build or run}" in
build)
  test "${PRODUCER_CHROMIUM_DEV:?}" = 1
  test -f "${PRODUCER_CEF_ROOT:?}/include/capi/cef_app_capi.h"
  PRODUCER_CEF_SITE_PERMISSION_FIXTURE=1 cargo build --locked --release --manifest-path "$desktop/Cargo.toml"
  mkdir -p "$overlay"
  tar -czf "$overlay/producer-fixture.tar.gz" -C "$desktop/target/release" producer-native-room
  ;;
run)
  delivery="$RUNNER_TEMP/chromium-delivery"
  app="$RUNNER_TEMP/Producer Chromium Dev.app"
  (cd "$delivery" && shasum -a 256 -c SHA256SUMS)
  tar -xzf "$delivery/Producer-Chromium-Dev-arm64.tar.gz" -C "$RUNNER_TEMP"
  test "$(plutil -extract CFBundleIdentifier raw -o - "$app/Contents/Info.plist")" = ai.boomin.producer.chromium-dev
  tar -xzf "$overlay/producer-fixture.tar.gz" -C "$overlay"
  cp "$overlay/producer-native-room" "$app/Contents/MacOS/producer"
  codesign --force --sign - "$app"
  codesign --verify --deep --strict "$app"
  xcrun swiftc "$desktop/scripts/chromium-input.swift" -o "$RUNNER_TEMP/permission-driver"
  extra=()
  if [[ -n "${POINTER_DRIVER:-}" ]]; then extra+=("$POINTER_DRIVER"); fi
  python3 scripts/test-chromium-permission.py "$app/Contents/MacOS/producer" "$RUNNER_TEMP/permission-driver" ${extra[@]+"${extra[@]}"}
  ;;
*) exit 64 ;;
esac

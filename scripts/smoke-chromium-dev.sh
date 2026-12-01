#!/bin/bash
set -euo pipefail
app="${RUNNER_TEMP:?}/native-stage/Producer Chromium Dev.app"
desktop=crates/production-runtime/desktop
# Rune needs Metal. With no GPU, verify the same native tab and packaged CEF
# subprocess in a separate copy of the delivered bundle and report that scope.
mode="${1:-auto}"
metal=$(xcrun swift -e 'import Metal; print(MTLCreateSystemDefaultDevice() == nil ? "absent" : "present")')
if [[ "$mode" == "camera" || "$mode" == "appkit" || "$mode" == "minimal" || ( "$mode" == "auto" && "$metal" == absent ) ]]; then
  echo "Smoke scope: AppKit Chromium harness, mode=$mode, Metal=$metal."
  extra_cflags=()
  if [[ "$mode" == "minimal" ]]; then extra_cflags=(-DNR_CEF_MINIMAL_CONTROL); fi
  if [[ "$mode" == "camera" ]]; then extra_cflags=(-DNR_CEF_CAMERA_FIXTURE); fi
  fixture="$RUNNER_TEMP/chromium-appkit-test/Producer Chromium Dev.app"
  mkdir -p "$(dirname "$fixture")"
  cp -cR "$app" "$fixture"
  app="$fixture"
  xcrun clang -arch arm64 -mmacosx-version-min=13.0 -fobjc-arc -fblocks -DPRODUCER_CEF ${extra_cflags[@]+"${extra_cflags[@]}"} \
    -I"${PRODUCER_CEF_ROOT:?}" -I"$desktop/native" -framework AppKit -framework AVFoundation \
    "$desktop/scripts/check-chromium-tab.m" "$desktop/native/chromium_tab.m" \
    -o "$app/Contents/MacOS/producer"
  codesign --force --sign - "$app"
  codesign --verify --deep --strict "$app"
else
  echo 'Smoke scope: complete packaged Rune studio and its embedded Chromium tab.'
fi
if [[ "$mode" == "camera" ]]; then
  python3 scripts/test-chromium-camera.py "$app/Contents/MacOS/producer"
else
  python3 scripts/test-chromium-dev.py "$app/Contents/MacOS/producer"
fi

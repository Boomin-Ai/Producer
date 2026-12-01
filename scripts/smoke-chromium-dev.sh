#!/bin/bash
set -euo pipefail
app="${RUNNER_TEMP:?}/native-stage/Producer Chromium Dev.app"
desktop=crates/production-runtime/desktop
# Rune needs Metal. With no GPU, verify the same native tab and packaged CEF
# subprocess in a separate copy of the delivered bundle and report that scope.
metal=$(xcrun swift -e 'import Metal; print(MTLCreateSystemDefaultDevice() == nil ? "absent" : "present")')
if [[ "$metal" == absent ]]; then
  echo 'Smoke scope: AppKit Chromium tab in packaged bundle (runner has no Metal device).'
  fixture="$RUNNER_TEMP/chromium-appkit-test/Producer Chromium Dev.app"
  mkdir -p "$(dirname "$fixture")"
  cp -cR "$app" "$fixture"
  app="$fixture"
  xcrun clang -arch arm64 -mmacosx-version-min=13.0 -fobjc-arc -fblocks -DPRODUCER_CEF \
    -I"${PRODUCER_CEF_ROOT:?}" -I"$desktop/native" -framework AppKit -framework AVFoundation \
    "$desktop/scripts/check-chromium-tab.m" "$desktop/native/chromium_tab.m" \
    -o "$app/Contents/MacOS/producer"
  codesign --force --sign - "$app"
  codesign --verify --deep --strict "$app"
else
  echo 'Smoke scope: complete packaged Rune studio and its embedded Chromium tab.'
fi
python3 scripts/test-chromium-dev.py "$app/Contents/MacOS/producer"

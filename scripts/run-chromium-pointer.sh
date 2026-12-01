#!/bin/bash
set -euo pipefail
desktop=crates/production-runtime/desktop
driver="$RUNNER_TEMP/pointer-driver"
xcrun swiftc "$desktop/scripts/check-pointer.swift" -o "$driver"
peer="$RUNNER_TEMP/Pointer Focus.app/Contents"
mkdir -p "$peer/MacOS"
cp "$driver" "$peer/MacOS/peer"
cat > "$peer/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>CFBundleIdentifier</key><string>dev.producer.test.pointer-focus</string><key>CFBundleName</key><string>Pointer Focus</string><key>CFBundleExecutable</key><string>peer</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>
PLIST
codesign --force --sign - "$peer/.."
"$peer/MacOS/peer" --focus-window &
export POINTER_FOCUS_PEER_PID=$!
trap 'kill "$POINTER_FOCUS_PEER_PID" || true' EXIT
case "$1" in
input)
  export POINTER_VIEW_MEASURE="$RUNNER_TEMP/measure-chromium.dylib"
  xcrun clang -fobjc-arc -g -dynamiclib -framework AppKit "$desktop/scripts/measure-chromium-view.m" -o "$POINTER_VIEW_MEASURE"
  codesign --force --sign - "$POINTER_VIEW_MEASURE"
  python3 scripts/test-chromium-input.py "$RUNNER_TEMP/Producer Chromium Dev.app/Contents/MacOS/producer" "$driver" --reactivation ;;
permission) POINTER_DRIVER="$driver" bash scripts/smoke-chromium-permission.sh run ;;
esac

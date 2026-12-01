#!/bin/bash
set -euo pipefail

: "${RUNNER_TEMP:?}"
stage="$RUNNER_TEMP/native-stage"
app="$stage/Producer Chromium Dev.app"
case "${1:?expected sdk or package}" in
sdk)
  spec="$RUNNER_TEMP/native-camera-source/CMakePresets.json"
  read -r version revision digest < <(python3 - "$spec" <<'PY'
import json, sys
with open(sys.argv[1]) as source:
    presets = json.load(source)["configurePresets"]
dependencies = next(entry for entry in presets if entry["name"] == "dependencies")
cef = dependencies["vendor"]["obsproject.com/obs-studio"]["dependencies"]["cef"]
print(cef["version"], cef["revision"]["macos-arm64"], cef["hashes"]["macos-arm64"])
PY
  )
  archive="cef_binary_${version}_macos_arm64_v${revision}.tar.xz"
  curl --fail --location --retry 3 "https://cdn-fastly.obsproject.com/downloads/$archive" -o "$RUNNER_TEMP/$archive"
  (cd "$RUNNER_TEMP" && printf '%s  %s\n' "$digest" "$archive" | shasum -a 256 -c -)
  sdk="$RUNNER_TEMP/chromium-sdk"
  mkdir -p "$sdk"
  tar -xJf "$RUNNER_TEMP/$archive" -C "$sdk"
  test -f "$sdk/include/cef_version.h"
  test -f "$sdk/include/capi/cef_app_capi.h"
  test -f "$sdk/Release/cef_sandbox.a"
  frameworks="$stage/Producer.app/Contents/Frameworks"
  version=$(plutil -extract CFBundleShortVersionString raw -o - "$sdk/Release/Chromium Embedded Framework.framework/Resources/Info.plist")
  staged_version=$(plutil -extract CFBundleShortVersionString raw -o - "$frameworks/Chromium Embedded Framework.framework/Resources/Info.plist")
  test "$staged_version" = "$version"
  {
    echo "PRODUCER_CEF_ROOT=$sdk"
    echo "PRODUCER_CEF_FRAMEWORKS=$frameworks"
    cargo metadata --locked --no-deps --format-version 1 --manifest-path crates/production-runtime/desktop/Cargo.toml |
      jq -er '.packages[] | select(.name == "producer-native-room") | "VERSION=" + .version'
  } >> "${GITHUB_ENV:?}"
  ;;
package)
  desktop=crates/production-runtime/desktop
  helper="$stage/Producer.app/Contents/Frameworks/Producer Browser Helper.app"
  mkdir -p "$helper/Contents/MacOS"
  cp "$desktop/macos/ChromiumHelper-Info.plist" "$helper/Contents/Info.plist"
  plutil -lint "$helper/Contents/Info.plist"
  executable="$helper/Contents/MacOS/Producer Browser Helper"
  xcrun clang -arch arm64 -mmacosx-version-min=13.0 -O2 -I"${PRODUCER_CEF_ROOT:?}" \
    "$desktop/native/chromium_helper.c" "$PRODUCER_CEF_ROOT/Release/cef_sandbox.a" \
    -lc++ -lpthread -lsandbox -framework AppKit -framework Cocoa -framework IOSurface \
    -o "$executable"
  test "$(lipo -archs "$executable")" = arm64
  # Chromium selects these role-specific bundles by name even with an
  # explicit browser_subprocess_path. Mirror the SDK's macOS helper suffixes.
  for role in Alerts GPU Plugin Renderer; do
    name="Producer Browser Helper ($role)"
    variant="$(dirname "$helper")/$name.app"
    mkdir -p "$variant/Contents/MacOS"
    cp "$executable" "$variant/Contents/MacOS/$name"
    info="$variant/Contents/Info.plist"
    cp "$helper/Contents/Info.plist" "$info"
    plutil -replace CFBundleExecutable -string "$name" "$info"
    plutil -replace CFBundleName -string "$name" "$info"
    identifier=$(printf '%s' "$role" | tr '[:upper:]' '[:lower:]')
    plutil -replace CFBundleIdentifier -string "dev.producer.chromium.helper.$identifier" "$info"
  done
  mv "$stage/Producer.app" "$app"
  plist="$app/Contents/Info.plist"
  plutil -replace CFBundleIdentifier -string ai.boomin.producer.chromium-dev "$plist"
  plutil -replace CFBundleName -string 'Producer Chromium Dev' "$plist"
  plutil -replace CFBundleDisplayName -string 'Producer Chromium Dev' "$plist"
  plutil -remove CFBundleURLTypes "$plist"
  # This test build uses the existing engine for studio operation. It must not
  # offer installation of the release app's camera system extensions.
  rm -rf "$app/Contents/Library/SystemExtensions"
  for name in producer-core producer-rtc ffmpeg gh; do
    codesign --force --sign - "$app/Contents/MacOS/$name"
  done
  engine="$(bash scripts/prepare-macos-engine.sh --arm64 --print-path)"
  CODESIGN_IDENT=- bash scripts/sign-macos-engine-bundle.sh "$app" "$engine"
  codesign --verify --deep --strict "$app"
  test "$(plutil -extract CFBundleIdentifier raw -o - "$plist")" = ai.boomin.producer.chromium-dev
  out="$RUNNER_TEMP/chromium-delivery"
  mkdir -p "$out"
  name=Producer-Chromium-Dev-arm64.tar.gz
  tar -czf "$out/$name" -C "$stage" 'Producer Chromium Dev.app'
  (cd "$out" && shasum -a 256 "$name" > SHA256SUMS)
  ;;
*) exit 64 ;;
esac

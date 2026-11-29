#!/bin/bash
# Sign an assembled macOS engine and its container, leaves first.
set -euo pipefail
APP="${1:?expected application bundle}"
STAGE="${2:?expected verified engine stage}"
IDENT="${CODESIGN_IDENT:--}"
CONTENTS="$APP/Contents"

# Inner→outer signing: leaf dylibs, then framework bundles, then plugin
# bundles, then the app itself. --force replaces the signatures the engine
# binaries arrived with (OBS's or a previous run's).
# Secure timestamps are required by notarization on every nested Mach-O.
# (Changed from --timestamp=none per the release-pipeline handoff note.)
# Local dev iteration: CODESIGN_TIMESTAMP=none skips the per-file network
# roundtrip to Apple's timestamp server (NEVER set it for release builds).
TS_FLAG="--timestamp${CODESIGN_TIMESTAMP:+=$CODESIGN_TIMESTAMP}"
sign() { bash "$(dirname "${BASH_SOURCE[0]}")/codesign-with-retry.sh" --force "$TS_FLAG" --options runtime --sign "$IDENT" "$@"; }
if [[ $IDENT == "-" ]]; then
  # ad-hoc signatures cannot carry the hardened runtime flag usefully in dev
  sign() { bash "$(dirname "${BASH_SOURCE[0]}")/codesign-with-retry.sh" --force --sign - "$@"; }
fi

# M-L7.1: CEF framework and helper apps sign before everything that loads
# them. Helper entitlements (JIT etc.) come from the artifact's signing/ dir
# and only apply under a real identity (hardened runtime).
if [[ -d "$CONTENTS/Frameworks/Chromium Embedded Framework.framework" ]]; then
  # Notarization requires EVERY nested Mach-O signed (v0.2.1 lesson: Apple
  # returns Invalid for CEF's inner Libraries/*.dylib) — sign leaves first,
  # then the framework bundle itself.
  find "$CONTENTS/Frameworks/Chromium Embedded Framework.framework" -name "*.dylib" -type f -print0 \
    | while IFS= read -r -d '' f; do sign "$f"; done
  sign "$CONTENTS/Frameworks/Chromium Embedded Framework.framework"
fi
if [[ -f "$CONTENTS/MacOS/obs-ffmpeg-mux" ]]; then
  sign "$CONTENTS/MacOS/obs-ffmpeg-mux"
fi
for helper in "$CONTENTS/Frameworks/"*" Helper"*.app; do
  [[ -d $helper ]] || continue
  ent=""
  case "$helper" in
    *"(GPU)"*) ent="$STAGE/signing/entitlements-helper.gpu.plist" ;;
    *"(Plugin)"*) ent="$STAGE/signing/entitlements-helper.plugin.plist" ;;
    *"(Renderer)"*) ent="$STAGE/signing/entitlements-helper.renderer.plist" ;;
    *) ent="$STAGE/signing/entitlements-helper.plist" ;;
  esac
  if [[ $IDENT != "-" && -f $ent ]]; then
    bash "$(dirname "${BASH_SOURCE[0]}")/codesign-with-retry.sh" --force "$TS_FLAG" --options runtime --entitlements "$ent" --sign "$IDENT" "$helper"
  else
    sign "$helper"
  fi
done
find "$CONTENTS/Frameworks" -maxdepth 1 -name "*.dylib" -print0 | while IFS= read -r -d '' f; do sign "$f"; done
sign "$CONTENTS/Frameworks/libobs.framework"
find "$CONTENTS/PlugIns" -maxdepth 1 -name "*.plugin" -print0 | while IFS= read -r -d '' p; do sign "$p"; done

# The system extension carries its OWN entitlements (its app group must match
# the host's). Re-signing with our identity re-points $(TeamIdentifierPrefix)
# at our team on both sides, which is what lets them find each other.
for ext in "$CONTENTS/Library/SystemExtensions/"*.systemextension; do
  [[ -d $ext ]] || continue
  ext_ent="$(cd "$(dirname "$0")" && pwd)/entitlements-camera-extension.plist"
  if [[ $IDENT != "-" && -f $ext_ent ]]; then
    # The inner executable carries its OWN Mach-O entitlements from the
    # upstream build (including an app group no profile of ours authorizes).
    # Signing only the bundle leaves those in place and the installer reads
    # the result as "code signature invalid" — sign the executable first.
    for exe in "$ext/Contents/MacOS/"*; do
      [[ -f $exe ]] || continue
      bash "$(dirname "${BASH_SOURCE[0]}")/codesign-with-retry.sh" --force "$TS_FLAG" --options runtime --entitlements "$ext_ent" --sign "$IDENT" "$exe"
    done
    bash "$(dirname "${BASH_SOURCE[0]}")/codesign-with-retry.sh" --force "$TS_FLAG" --options runtime --entitlements "$ext_ent" --sign "$IDENT" "$ext"
  else
    sign "$ext"
  fi
done
# The app itself needs the device-capture entitlements under hardened
# runtime — a real-identity build without them can hold a TCC grant it is
# not allowed to use.
APP_ENT="${3:-$(dirname "$0")/entitlements-app.plist}"
if [[ $IDENT != "-" && -f $APP_ENT ]]; then
  bash "$(dirname "${BASH_SOURCE[0]}")/codesign-with-retry.sh" --force "$TS_FLAG" --options runtime --entitlements "$APP_ENT" --sign "$IDENT" "$APP"
else
  sign "$APP"
fi

codesign --verify --deep --strict "$APP"
echo "assembled + signed: $APP (identity: $IDENT)"

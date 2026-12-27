#!/bin/bash
# Local Mac developer bundles. Never replace an existing player or install it.
set -euo pipefail
usage() {
  echo 'Usage: scripts/package-world-player.sh BIN PACKAGE arena|ride NEW.app [ICON.icns]' >&2
  exit 2
}
[[ $# -ge 4 && $# -le 5 && -x "$1/world-dev" && -f "$2/Studio/world.json" && $4 = *.app ]] || usage
case "$3" in arena|ride) ;; *) usage ;; esac
[[ ! -e "$4" && ! -L "$4" ]] || { echo 'Use a new player destination' >&2; exit 2; }
out=$(dirname "$4")
tmp=$(mktemp -d "$out/.player.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
bundle="$tmp/player.app/Contents"
mkdir -p "$bundle/MacOS" "$bundle/Resources"
cp -cp "$1/world-dev" "$1/"*.metal "$bundle/MacOS/"
cp -cR "$2/Studio" "$bundle/Resources/"
if [[ $# == 5 ]]; then cp -cp "$5" "$bundle/Resources/icon.icns"; fi
python3 - "$bundle" "$3" "$4" <<'PY'
import sys, plistlib, json, pathlib
root, mode, target = pathlib.Path(sys.argv[1]), sys.argv[2], pathlib.Path(sys.argv[3])
with (root/'Resources/Studio/world.json').open() as f:
    if mode not in json.load(f): raise SystemExit('Missing '+mode+' controller')
info = dict(CFBundleIdentifier='dev.producer.world.'+mode, CFBundleName=target.stem,
            CFBundleExecutable='world-dev', CFBundlePackageType='APPL', CFBundleVersion='1',
            LSMinimumSystemVersion='13.0', NSHighResolutionCapable=True,
            NSPrincipalClass='NSApplication', ProducerWorldMode=mode)
if (root/'Resources/icon.icns').is_file(): info['CFBundleIconFile']='icon.icns'
with (root/'Info.plist').open('wb') as f: plistlib.dump(info,f)
PY
mv "$tmp/player.app" "$4"
echo "$4"

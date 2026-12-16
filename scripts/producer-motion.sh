#!/bin/bash
# Stage only into a fresh unsigned bundle. Sign leaves before the app container.
set -euo pipefail
action=${1:?stage, sign or check}
app=${2:?path to staged Producer.app or Producer Dev.app}
scripts="$(cd "$(dirname "$0")" && pwd)"
[[ "$(uname -s)-$(uname -m)" == Darwin-arm64 && -d "$app/Contents/Resources" ]]
[[ "${app##*/}" == "Producer.app" || "${app##*/}" == "Producer Dev.app" ]]
dest="$app/Contents/Resources/ProducerMotion"
addon="$dest/node_modules/@napi-rs/canvas-darwin-arm64/skia.darwin-arm64.node"
case "$action" in
stage)
  [[ ! -e "$dest" && ! -e "$app/Contents/_CodeSignature" ]]
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  # Official Apple Silicon distribution. Never bundle the runner's system Node.
  release=node-v24.23.0-darwin-arm64
  archive="${PRODUCER_MOTION_NODE_ARCHIVE:-$tmp/node.tar.gz}"
  if [[ -z ${PRODUCER_MOTION_NODE_ARCHIVE:-} ]]; then
    curl --proto '=https' -fsSL --retry 3 --max-time 180 \
      "https://nodejs.org/dist/v24.23.0/$release.tar.gz" -o "$archive"
  fi
  printf '%s  %s\n' fceeebf57c1f4f18aa6aa92114e60e3a55fa8a31210fffac52a2886b24a957c6 "$archive" | shasum -a 256 -c -
  tar -xzf "$archive" -C "$tmp" "$release/bin/node" "$release/LICENSE"
  pkg="$tmp/ProducerMotion"
  mkdir "$pkg"
  cp "$scripts/producer-motion"/package{,-lock}.json "$pkg"
  (cd "$pkg" && npm ci --ignore-scripts --no-fund --no-audit --omit=dev --include=optional)
  mv "$tmp/$release/bin/node" "$pkg/node"
  mv "$tmp/$release/LICENSE" "$pkg/LICENSE-node"
  mv "$pkg" "$dest"
  ;;
sign)
  for leaf in "$addon" "$dest/node"; do
    bash "$scripts/codesign-with-retry.sh" --force --options runtime --timestamp --sign "${SIGN_IDENT:?}" "$leaf"
    codesign --verify --strict "$leaf"
  done
  ;;
check) ;;
*) exit 2 ;;
esac

[[ -s "$dest/LICENSE-node" && -s "$dest/node_modules/@napi-rs/canvas/LICENSE" ]]
for leaf in "$addon" "$dest/node"; do
  [[ "$(lipo -archs "$leaf")" == arm64 ]]
  # LC_ID_DYLIB in the Canvas bundle is its own build identifier, not a dependency.
  otool -l "$leaf" | awk '/cmd LC_(LOAD|LOAD_WEAK|REEXPORT)_DYLIB/ {dep=1}
    dep && $1=="name" {dep=0; if ($2 !~ /^\/(System\/Library|usr\/lib)\//) {print "Unexpected dependency", $2; exit 1}}'
done
# Exercise the same entry point and environment as the in-app worker, including
# after hardened signing and after the old updater installs the new archive.
(cd "$dest" && env -i LANG=en_US.UTF-8 ./node --jitless -e '
  const assert = require("node:assert/strict");
  const canvas = require("./node_modules/@napi-rs/canvas").createCanvas(1920,1080);
  const ctx = canvas.getContext("2d");
  ctx.fillStyle = "#ff7733";
  ctx.fillRect(0,0,8,8);
  assert.deepEqual(Array.from(ctx.getImageData(0,0,1,1).data), [255,119,51,255]);
  const png = canvas.toBuffer("image/png");
  assert.equal(png.readUInt32BE(16),1920);
  assert.equal(png.readUInt32BE(20),1080);
')

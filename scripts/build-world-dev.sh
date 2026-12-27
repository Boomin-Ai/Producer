#!/bin/bash
# Local, standalone Dev harness. The Producer desktop and engine stay untouched.
set -euo pipefail
[[ $# = 1 ]] || { echo 'Usage: scripts/build-world-dev.sh OUTPUT_BIN_DIRECTORY' >&2; exit 2; }
mkdir -p "$1"
out=$(cd "$1" && pwd -P)
cd "$(dirname "$0")/../crates/production-runtime/desktop/native"
scratch=$(mktemp -d "$out/.build-world.XXXXXX")
trap 'rm -rf "$scratch"' EXIT
python3 tests/flight-shaders.py "$scratch"
cp geometry.metal "$scratch/geometry.metal"
# Match the desktop platform adapter's framework list without building the desktop.
fw=$(sed -n '/for framework in \[$/,/\] {/p' ../build.rs | sed -n 's/ *"\(.*\)",/-framework \1/p')
xcrun clang -O2 -mmacosx-version-min=13.0 -fobjc-arc -fblocks -Wno-deprecated-declarations \
    $fw tests/flight.m gpu_scheduler.m -o "$scratch/world-dev"
mv "$scratch"/*.metal "$out/"
mv "$scratch/world-dev" "$out/"
echo "$out/world-dev"

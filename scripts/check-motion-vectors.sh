#!/bin/bash
set -eu
cd "$(dirname "$0")/../crates/production-runtime/desktop/native"
scratch=$(mktemp -d)
trap 'rm -f "$scratch/parity"; rmdir "$scratch"' EXIT
xcrun clang -O2 -fobjc-arc -fblocks -framework Metal -framework CoreText -framework AppKit \
  -framework QuartzCore -framework Foundation -framework CoreVideo -framework CoreMedia \
  -framework CoreGraphics tests/vector_parity.m gpu_scheduler.m motion_world.m -o "$scratch/parity"
"$scratch/parity"

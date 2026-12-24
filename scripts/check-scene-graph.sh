#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
scratch=$(mktemp -d)
trap 'rm -f "$scratch/scene" "$scratch/gimbal.json"; rmdir "$scratch"' EXIT
node scripts/producer.mjs reference gimbal-live > "$scratch/gimbal.json"
cd crates/production-runtime/desktop/native
xcrun clang -O2 -fobjc-arc -fblocks -framework Metal -framework QuartzCore \
  -framework Foundation -framework CoreVideo -framework CoreMedia -framework CoreGraphics \
  tests/scene_graph.m gpu_scheduler.m -o "$scratch/scene"
"$scratch/scene" "$scratch/gimbal.json"

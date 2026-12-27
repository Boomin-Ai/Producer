#!/bin/bash
# CPU only. Exercise the native renderer’s timeline sampler with public world data.
set -euo pipefail
cd "$(dirname "$0")/.."
scratch=$(mktemp -d)
trap 'rm -f "$scratch/scene" "$scratch/live.json"; rmdir "$scratch"' EXIT
node --input-type=module > "$scratch/live.json" <<'JS'
import {loadExample} from './scripts/authoring/native-stage/world-library.mjs'
import {compileWorld} from './scripts/authoring/native-stage/world.mjs'
const {source}=await compileWorld(await loadExample('break-shot-live'))
console.log(JSON.stringify(source.document.design.scene.objects.terrain.render.scene))
JS
cd crates/production-runtime/desktop/native
xcrun clang -O2 -fobjc-arc -fblocks -framework Metal -framework QuartzCore \
  -framework Foundation -framework CoreVideo -framework CoreMedia -framework CoreGraphics \
  tests/scene_graph.m gpu_scheduler.m -o "$scratch/scene"
"$scratch/scene" --physics "$scratch/live.json"

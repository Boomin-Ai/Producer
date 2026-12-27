#!/bin/bash
# macOS, independent of Cargo. Run bench first. Captures are a separate, untimed pass.
#   tests/light_wheel.sh bench  /tmp/proof
#   tests/light_wheel.sh stills /tmp/proof 0 148 300 454 569
#   tests/light_wheel.sh record /tmp/proof
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
native=$(dirname "$here")
if [[ $# -lt 2 ]]; then echo "usage: $0 {bench|stills|record} output-directory [still frames...]" >&2; exit 2; fi
mkdir -p "$2"
scratch=$(mktemp -d "${TMPDIR:-/tmp}/producer-wheel.XXXXXXXX")
trap 'unlink "$scratch/wheel" 2>/dev/null || :; unlink "$scratch/producer_effect_code.h" 2>/dev/null || :; rmdir "$scratch" 2>/dev/null || :' EXIT
if [[ -z "${WHEEL_INCLUDE:-}" ]]; then
  WHEEL_INCLUDE="$scratch"
  python3 - "$native/light_wheel.metal" "$scratch/producer_effect_code.h" <<'PY'
import pathlib,sys
base=pathlib.Path(sys.argv[1]).parent
data=b'\n'.join((base/(name+'.metal')).read_bytes() for name in ('light_wheel','evolution_machine','evolution_horizon','evolution_stage'))
pathlib.Path(sys.argv[2]).write_text('static const char producerWheelMSL[] = {' + ','.join(map(str,data)) + ',0};\n')
PY
fi
flags=(-O3 -mmacosx-version-min=13.0 -fobjc-arc -fblocks -DPRODUCER_COMPUTE_EFFECTS=1 -I"$native" -I"$WHEEL_INCLUDE")
sources=("$here/light_wheel.m" "$native/motion_compositor.m" "$native/motion_world.m" "$native/gpu_scheduler.m")
# During shader tuning, reuse the compiled world encoder if explicitly requested.
# Hash preprocessed text so included geometry sources and SDK changes invalidate it.
if [[ -n "${WHEEL_CACHE:-}" ]]; then
  mkdir -p "$WHEEL_CACHE"
  digest=$({ xcrun clang --version; xcrun clang "${flags[@]}" -E "${sources[2]}"; } | shasum -a 256 | cut -d' ' -f1)
  obj="$WHEEL_CACHE/motion_world-$digest.o"
  if [[ ! -f "$obj" ]]; then
    xcrun clang "${flags[@]}" -c "${sources[2]}" -o "$obj.$$.tmp"
    mv "$obj.$$.tmp" "$obj"
  fi
  sources[2]="$obj"
fi
xcrun clang "${flags[@]}" "${sources[@]}" \
  -framework Foundation -framework Metal -framework QuartzCore -framework CoreGraphics -framework CoreText \
  -framework ImageIO -framework AVFoundation -framework CoreMedia -framework CoreVideo -o "$scratch/wheel"
"$scratch/wheel" "$native/motion_compositor.metal" "$@"

#!/bin/bash
set -euo pipefail
app=${1:?"Expected Producer Dev.app staging path"}
[[ "${app##*/}" == "Producer Dev.app" ]]
app=$(cd "$app" && pwd -P)
scripts=$(cd "$(dirname "$0")" && pwd -P)
bash "$scripts/producer-motion.sh" stage "$app"
bash "$scripts/stage-authoring.sh" "$app"

motion="$app/Contents/Resources/ProducerMotion"
export PRODUCER_DEV_BINARY="${PRODUCER_DEV_BINARY:-$app/Contents/MacOS/producer}"
exec "$motion/node" --jitless "$scripts/authoring/edition/shelf.mjs" "$app"

#!/bin/bash
set -euo pipefail
app=${1:?"Expected Producer Dev.app staging path"}
[[ "${app##*/}" == "Producer Dev.app" ]]
bash "$(dirname "$0")/producer-motion.sh" stage "$app"
exec bash "$(dirname "$0")/stage-authoring.sh" "$app"

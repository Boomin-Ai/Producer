#!/bin/bash
# Build the optimized Summit fixture from the local authoring code only.
set -euo pipefail
cd "$(dirname "$0")/.."
seconds=${1:-20}
[[ "$seconds" =~ ^[1-9][0-9]{0,2}$ ]] && (( seconds <= 600 )) || { echo 'Expected 1–600 seconds' >&2; exit 2; }
if [[ -n "${PRODUCER_FLIGHT_PREVIEW:-}" ]]; then
  [[ "$PRODUCER_FLIGHT_PREVIEW" = /* && "$seconds" -le 20 ]] || { echo 'Use a new absolute directory and at most 20 seconds for video' >&2; exit 2; }
  mkdir "$PRODUCER_FLIGHT_PREVIEW"
fi
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
node --input-type=module - "$scratch" <<'JS'
import {summitSource,fastFlight} from './scripts/authoring/native-stage/valley.mjs'
import {mkdir,writeFile} from 'node:fs/promises'
const root=process.argv[2]
const {document,files}=await summitSource()
await mkdir(root+'/assets')
for(const [file,bytes] of files)await writeFile(root+'/assets/'+file,bytes)
await writeFile(root+'/studio.json',JSON.stringify(document))
await writeFile(root+'/camera-run.json',JSON.stringify(fastFlight()))
JS
# Reuse an existing host by setting PRODUCER_WORLD_DEV to its absolute path.
host=${PRODUCER_WORLD_DEV:-}
if [[ -z "$host" ]]; then
  host=$(bash scripts/build-world-dev.sh "$scratch/bin")
fi
if [[ -n "${PRODUCER_FLIGHT_PREVIEW:-}" ]]; then
  "$host" "$scratch" --capture "$PRODUCER_FLIGHT_PREVIEW" --seconds "$seconds"
else
  "$host" "$scratch" --measure "$seconds"
fi

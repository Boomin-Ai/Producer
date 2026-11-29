#!/bin/bash
# Keep the base64-wrapped minisign format consumed by installed Mac updaters.
set -euo pipefail
archive="${1:?expected an updater archive}"
repo="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
umask 077
printf '%s' "${PRODUCER_UPDATER_SECRET_KEY:?missing updater key}" | base64 -D > "$work/key"
printf '%s\n' "${PRODUCER_UPDATER_KEY_PASSWORD:-}" |
  minisign -S -s "$work/key" -m "$archive" -x "$work/signature"
minisign -V -p "$repo/shared/updater/producer.pub" -m "$archive" -x "$work/signature"
base64 -i "$work/signature" -o "$archive.sig"

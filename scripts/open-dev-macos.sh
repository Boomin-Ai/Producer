#!/bin/bash
set -eu
dev_home="${PRODUCER_DEV_HOME:-$HOME/Documents/Codex/Producer Dev}"
app="$dev_home/Producer Dev.app"
test -x "$app/Contents/MacOS/producer" || { echo "Missing dev candidate at $app" >&2; exit 1; }
case "${1:-open}" in
  open)
    # LaunchServices activates the existing instance, including on a second launch.
    exec /usr/bin/open -a "$app"
    ;;
  compatibility)
    # Use the same executable and a fresh room with its own IPC lock.
    mkdir -p "$dev_home/Compatibility"
    room=$(mktemp -d "$dev_home/Compatibility/Studio.XXXXXX")
    echo "Compatibility studio: $room"
    exec env PRODUCER_NATIVE_ROOM_HOME="$room" PRODUCER_DEV_OPEN_LOCAL_ROOM=1 "$app/Contents/MacOS/producer"
    ;;
  *) echo "Expected open or compatibility" >&2; exit 2 ;;
esac

"""Check Windows Studio browser visibility and guest continuity through its live control API.

Run with the dev Studio open on the same profile:
  python scripts/test-windows-browser-guests.py PRODUCER_EXE PROFILE

Open a Monkey lobby/match or a Discord channel with a remote camera before running.
"""
import argparse
import json
import os
import subprocess
import time


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe")
    parser.add_argument("profile")
    args = parser.parse_args()
    env = dict(os.environ, PRODUCER_NATIVE_ROOM_HOME=args.profile)

    def request(op):
        reply = subprocess.run([args.exe, "--request", json.dumps({"op": op})],
                               env=env, capture_output=True, text=True,
                               encoding="utf-8", check=True, timeout=15)
        result = json.loads(reply.stdout)
        if not result["ok"]:
            raise RuntimeError(result["error"])
        return result

    initial = request("browserGuests")
    monkey = initial["monkey"]["phase"] not in ("Closed", "LobbyLoading", "Unavailable")
    guests = {c["id"] for c in initial["discord"]["cameras"]}
    if not monkey and not guests:
        raise RuntimeError("Open a Monkey lobby or connect a Discord guest camera first")
    try:
        for visible in (True, False, True):
            request("browserShow" if visible else "browserHide")
            deadline = time.monotonic() + 4
            while request("browserGuests")["browserVisible"] != visible:
                if time.monotonic() >= deadline:
                    raise RuntimeError("Browser visibility did not change")
                time.sleep(0.1)
            # Check beyond the roster and stale-picture deadlines.
            for _ in range(10):
                time.sleep(0.35)
                state = request("browserGuests")
                if monkey and state["monkey"]["phase"] in ("Closed", "LobbyLoading", "Unavailable"):
                    raise RuntimeError("Lost Monkey session during visibility change")
                ids = {c["id"] for c in state["discord"]["cameras"]}
                if guests and (state["discord"]["scope"] != initial["discord"]["scope"] or not guests <= ids):
                    raise RuntimeError("Lost Discord guest during visibility change")
            print(f"visible={visible} Monkey={state['monkey']['phase']} Discord cameras={len(ids)}")
    finally:
        request("browserShow" if initial["browserVisible"] else "browserHide")


if __name__ == "__main__":
    main()

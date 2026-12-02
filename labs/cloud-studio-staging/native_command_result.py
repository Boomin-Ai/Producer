"""Return bounded RTC qualification data before Sandbox truncates command stdout."""
import json
import sys


def compact(op, reply):
    result = {key:reply[key] for key in ("ok", "error") if key in reply}
    if op == "rtcLink" and "link" in reply:
        result["link"] = reply["link"]
    if op == "state":
        state = reply.get("state", {})
        result.update(rtc=state.get("producerRtc"), guestAudio=state.get("guestAudioReceived"))
        result["engine"] = {name:state[name] for name in ("outputFrames","renderFrames","refusedFrames","skippedRenderDeadlines","sourceFrames","program","layout","activeSet","cpuP99Ms","nativeStatus","programKind","videoDrawSlotMasks") if name in state and not isinstance(state[name],dict)}
        if state.get("error") and not result.get("error"):
            result["error"] = state["error"]
    return result


if __name__ == "__main__":
    json.dump(compact(sys.argv[1], json.load(sys.stdin)), sys.stdout)

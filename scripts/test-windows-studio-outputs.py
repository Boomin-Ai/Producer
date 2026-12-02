"""Qualify Windows Studio against a deployed Linux Studio staging Worker.

Install the packaged Studio with rtc/ beside it, and provide FFmpeg on PATH, Python
with PyAV, NumPy, Pillow and psutil, and STUDIO_URL / STUDIO_KEY for the staging Worker.
Run: python scripts/test-windows-studio-outputs.py PRODUCER_EXE EVIDENCE_DIRECTORY
The Worker must have its Linux Studio artifact deployed. --refresh-staging restarts
that dedicated test Studio with freshly issued TURN credentials before pairing.
"""
import argparse
from contextlib import ExitStack
import hashlib
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import threading
import time

import psutil
from urllib.request import Request, urlopen
from urllib.error import HTTPError


def write(path, data):
    path.write_text(json.dumps(data, indent=2), encoding="utf-8")


def record_utilization(folder, done):
    previous = {}
    nvidia = shutil.which("nvidia-smi")
    with (folder / "utilization.jsonl").open("w", encoding="utf-8") as log:
        while not done.is_set():
            tick = time.monotonic()
            busy = []
            for process in psutil.process_iter(["pid", "name", "cpu_times"]):
                info = process.info
                if info["pid"] <= 4 or info["cpu_times"] is None:
                    continue
                cpu = info["cpu_times"].user + info["cpu_times"].system
                last = previous.get(info["pid"])
                previous[info["pid"]] = (tick, cpu)
                if last:
                    share = (cpu-last[1]) / (tick-last[0]) * 100 / psutil.cpu_count()
                    if share >= .5:
                        busy.append((round(share, 1), info["name"], info["pid"]))
            row = dict(unixTime=time.time(), systemCpuPct=psutil.cpu_percent(),
                       busiest=sorted(busy, reverse=True)[:12])
            if nvidia:
                metrics = subprocess.run([nvidia, "--query-gpu=utilization.gpu,utilization.encoder,utilization.decoder",
                                          "--format=csv,noheader,nounits"], capture_output=True, text=True)
                row["gpuEncoderDecoderPct"] = metrics.stdout.strip()
            print(json.dumps(row), file=log, flush=True)
            done.wait(2)


class Staging:
    def __init__(self):
        self.url = os.environ["STUDIO_URL"].rstrip("/")
        self.key = os.environ["STUDIO_KEY"]
        if not self.url.startswith("https://"):
            raise ValueError("Use the HTTPS staging Worker origin")

    def api(self, path, body=None):
        req = Request(self.url + path, data=json.dumps(body).encode() if body is not None else None,
                      headers={"Authorization": "Bearer " + self.key, "Content-Type": "application/json", "User-Agent": "producer-staging-qualifier/1"})
        try:
            with urlopen(req, timeout=240) as response:
                return json.load(response)
        except HTTPError as e:
            raise RuntimeError(f"Staging {path}: HTTP {e.code}") from e

    def request(self, op, **args):
        result = self.api("/native-command", dict(op=op, **args))
        if not result.get("ok"):
            raise RuntimeError(f"Linux Studio {op}: {result.get('error')}")
        return result

    def shot(self, look):
        if not self.api("/native-test-set", {"look": look}).get("ok"):
            raise RuntimeError(f"Linux Studio did not apply the {look} shot")

    def ice(self):
        servers = []
        for row in self.api("/turn", {})["iceServers"]:
            urls = row["urls"] if isinstance(row["urls"], list) else [row["urls"]]
            secure = [u for u in urls if u.startswith("turns:") and ":443?" in u]
            if secure:
                servers.append(dict(row, urls=secure[0]))
        if not servers:
            raise RuntimeError("Staging returned no TLS TURN relay")
        return {"iceServers": servers}

    def setup(self, root, refresh):
        if refresh:
            if not self.api("/native-rtc-setup", self.ice()).get("ok"):
                raise RuntimeError("Linux Studio RTC setup failed")
            try:
                self.request("quit")
            except RuntimeError:
                pass  # A stopped Studio also needs to be started.
            time.sleep(2)
            if not self.api("/native-restart", {}).get("ready"):
                raise RuntimeError("Linux Studio did not restart")
        write(root / "ice.json", self.ice())
        key = hashlib.sha256(("native-signaling/" + self.key).encode()).hexdigest()
        write(root / "rtc-signaling.json", {"origin": self.url, "createKey": key})


def wait_for(operation, description, seconds=45):
    end = time.monotonic() + seconds
    last = None
    while time.monotonic() < end:
        try:
            value = operation()
            if value:
                return value
        except (RuntimeError, subprocess.CalledProcessError) as e:
            last = e
        time.sleep(.5)
    raise RuntimeError(f"Timed out waiting for {description}") from last


def stop(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


def best_effort(method, *args, **kwargs):
    try:
        method(*args, **kwargs)
    except Exception as e:
        print(f"Cleanup {args}: {e}", file=sys.stderr)


def pair(host, guest, local, change_shot=None):
    def rtc(peer):
        reply = peer("state")
        return reply["state"]["producerRtc"] if peer is local else reply["rtc"]

    for peer in (host, guest):
        peer("rtcEnd")
    host("rtcStart", rehearsal=True)
    link = wait_for(lambda: host("rtcLink").get("link"), "invitation")
    guest("rtcStart", link=link, rehearsal=True)
    wait_for(lambda: rtc(host).get("admitReady"), "guest answer", 90)
    host("rtcAdmit")
    for peer in (host, guest):
        wait_for(lambda: rtc(peer).get("phase") == "connected", "RTC connection", 90)
        peer("rtcMedia", microphone=True, camera=True)
    host("rtcStage", enabled=True)
    initial = [rtc(peer).get("stats") or {} for peer in (host, guest)]
    for peer, baseline in zip((host, guest), initial):
        def receiving():
            current = rtc(peer).get("stats") or {}
            return all(current.get(k, 0) > baseline.get(k, 0) + 3
                       for k in ("receivedAudioBlocks", "receivedVideoFrames"))
        wait_for(receiving, "incoming audio and video at each Studio")
    wait_for(lambda: (rtc(guest).get("stats") or {}).get("decodedSize") == [1920, 1080], "guest 1080p return", 90)
    samples = {}
    for _ in range(2):
        for name, peer in (("host", host), ("guest", guest)):
            sample = {"t": time.monotonic(), **rtc(peer)["stats"]}
            if name in samples:
                first = samples[name]
                seconds = sample["sampleMonotonicSeconds"] - first["sampleMonotonicSeconds"]
                if seconds <= 0:
                    raise RuntimeError(f"{name} reported stale media counters")
                sample["audioBlocksPerSecond"] = round((sample["receivedAudioBlocks"] - first["receivedAudioBlocks"]) / seconds, 2)
                sample["videoFramesPerSecond"] = round((sample["receivedVideoFrames"] - first["receivedVideoFrames"]) / seconds, 2)
                if "sourceVideoFrames" in sample and "sourceVideoFrames" in first:
                    sample["sourceFramesPerSecond"] = round((sample["sourceVideoFrames"] - first["sourceVideoFrames"]) / seconds, 2)
                if name == "host":
                    sample["freshProgramFps"] = round((sample["sentFreshProgramFrames"] - first["sentFreshProgramFrames"]) / seconds, 2)
                if min(sample["audioBlocksPerSecond"], sample["videoFramesPerSecond"]) <= 0:
                    raise RuntimeError(f"{name} stopped receiving media")
            samples[name] = sample
        if "videoFramesPerSecond" not in samples["host"]:
            time.sleep(6)
            if change_shot:
                change_shot()
            time.sleep(6)
    return samples


def setup_receiver(root, port):
    account = "local-test"
    digest = hashlib.sha256(b"dev.producer.native.live-destinations\x00" + account.encode()).hexdigest()
    creds = root / ".credentials"
    creds.mkdir()
    # Store only our loopback receiver key, in the format used by Windows Studio.
    code = """
    Add-Type -AssemblyName System.Security
    $b = [Text.Encoding]::UTF8.GetBytes('proof')
    $v = [Security.Cryptography.ProtectedData]::Protect($b,$null,'CurrentUser')
    [IO.File]::WriteAllBytes($env:RECEIVER_CREDENTIAL,$v)
    """
    subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", code],
                   env=dict(os.environ, RECEIVER_CREDENTIAL=str(creds / (digest + ".dpapi"))), check=True)
    server = f"rtmp://127.0.0.1:{port}/live"
    write(root / "live-destinations.json", [dict(id="qa", label="Local playback check", server=server,
                                                vertical=False, credential=account)])
    write(root / "broadcast-channels.json", ["qa"])
    return server + "/proof"


def run(args):
    out = args.evidence.resolve()
    out.mkdir(parents=True, exist_ok=False)
    root = out / "studio"
    root.mkdir()
    (root / ".producer-rtc-qualification").touch()
    staging = Staging()
    with ExitStack() as stack:
        if nvidia := shutil.which("nvidia-smi"):
            driver_log = stack.enter_context((out / "nvenc-sessions.txt").open("wb"))
            sessions = subprocess.Popen([nvidia, "encodersessions", "-l", "2"],
                                        stdout=driver_log, stderr=subprocess.DEVNULL)
            stack.callback(stop, sessions)
        done = threading.Event()
        sampler = threading.Thread(target=record_utilization, args=(out, done), daemon=True)
        sampler.start()
        stack.callback(sampler.join, 5)
        stack.callback(done.set)
        for filename in ("ice.json", "rtc-signaling.json"):
            stack.callback((root / filename).unlink, missing_ok=True)
        staging.setup(root, args.refresh_staging)
        env = dict(os.environ, PRODUCER_STAGING_REHEARSAL="1", PRODUCER_NATIVE_ROOM_HOME=str(root), PRODUCER_NO_AUTO_CAPTURE="1",
                   PRODUCER_DEV_OPEN_LOCAL_ROOM="1", PRODUCER_STAGING_ICE_FILE=str(root / "ice.json"))
        exe = args.binary.resolve()
        def local(op, **kwargs):
            reply = subprocess.run([exe, "--request", json.dumps(dict(op=op, **kwargs))],
                                   env=env, capture_output=True, timeout=25)
            if reply.returncode or not reply.stdout:
                raise RuntimeError(f"Studio CLI {op} exited {reply.returncode}")
            result = json.loads(reply.stdout)
            if not result.get("ok"):
                raise RuntimeError(f"Windows Studio {op}: {result.get('error')}")
            return result

        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            url = setup_receiver(root, sock.getsockname()[1])
        log = stack.enter_context((out / "studio.log").open("wb"))
        app = subprocess.Popen([exe], env=env, stderr=log, stdout=log)
        stack.callback(stop, app)
        wait_for(lambda: local("state"), "local Studio")
        remote = staging.request
        stack.callback(best_effort, remote, "rtcEnd")
        stack.callback(best_effort, local, "rtcEnd")
        for track, w, h in [("landscape", 1920, 1080), ("vertical", 1080, 1920)]:
            local("canvasSize", target=track, width=w, height=h)
        local("runSegment", show="classic", segment="interview")
        def desk(action, **kwargs):
            return local("studioAudio", command=dict(action=action, **kwargs))
        ids = []
        for name, hz in (("music", 913), ("effect", 1301)):
            wav = out / (name + ".wav")
            subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i",
                            f"sine=frequency={hz}:duration=85:sample_rate=48000", wav], check=True)
            ids.append(desk("import", kind=name, path=str(wav))["item"]["id"])
        receiver_log = stack.enter_context((out / "receiver.log").open("wb"))
        receiver = subprocess.Popen(["ffmpeg", "-loglevel", "warning", "-listen", "1", "-i", url,
                                     "-c", "copy", out / "received.flv"], stderr=receiver_log)
        def finish_receiver():
            try:
                receiver.wait(timeout=5)
            except subprocess.TimeoutExpired:
                stop(receiver)
        stack.callback(finish_receiver)
        time.sleep(.5)
        settings = local("clipsStatus")["clips"]["settings"]
        local("clipsConfigure", settings=dict(settings, seconds=60, memoryMb=256, output="landscape"))
        for start_op, stop_op, kwargs in [("broadcastStart", "broadcastStop", {}),
                                         ("record", "record", {"enabled": True}),
                                         ("clipsEnable", "clipsEnable", {"enabled": True})]:
            local(start_op, **kwargs)
            stack.callback(best_effort, local, stop_op, **({"enabled":False} if kwargs else {}))
        results = {}
        for title, host, guest in [("linuxHost", remote, local), ("windowsHost", local, remote)]:
            change_shot = None
            if title == "linuxHost":
                staging.shot("opening")
                def change_shot():
                    staging.shot("interview")
            results[title] = pair(host, guest, local, change_shot)
            write(out / "connections.json", results)
            if failure := local("clipsStatus")["clips"].get("error"):
                raise RuntimeError(f"Clips failed while pairing {title}: {failure}")

        desk("loadDeck", deck="a", id=ids[0], play=True)
        desk("trigger", id=ids[1])
        start = time.monotonic()
        changed = False
        rows = []
        while time.monotonic() - start < 67:
            time.sleep(2)
            elapsed = time.monotonic() - start
            if elapsed >= 51 and not changed:
                local("showLayout", show="classic", segment="interview",
                      layout={"landscape":"discussion-landscape", "vertical":"discussion-vertical"})
                changed = True
            state = local("state")["state"]
            clip = local("clipsStatus")["clips"]
            stream = local("broadcastStatus")["broadcast"]
            rows.append(dict(seconds=round(elapsed, 2), recording=state["recording"], clipReady=clip["ready"],
                             clipError=clip.get("error"), streamError=stream.get("error"),
                             destinations=stream["destinations"], layout=state.get("programLayout"),
                             guestAudio=state.get("guestAudioReceived"), guestVideo=state.get("guestVideoReceived"),
                             localReceiveAt=time.monotonic(), localReceive=state["producerRtc"].get("stats"),
                             linuxReceive=remote("state")["rtc"].get("stats"), linuxReceiveAt=time.monotonic()))
            write(out / "samples.json", rows)
            if not state["recording"] or not clip["enabled"] or clip.get("error") or stream.get("error"):
                raise RuntimeError(f"Concurrent output failure: {rows[-1]}")
        received_rates = {}
        for receiver_name in ("localReceive", "linuxReceive"):
            first, last = rows[0], rows[-1]
            interval = last[receiver_name]["sampleMonotonicSeconds"] - first[receiver_name]["sampleMonotonicSeconds"]
            received_rates[receiver_name] = {
                kind: (last[receiver_name][counter] - first[receiver_name][counter]) / interval
                for kind, counter in (("videoFps", "receivedVideoFrames"), ("audioBlocksPerSecond", "receivedAudioBlocks"))
            }
            if first[receiver_name].get("sourceVideoFrames") is not None:
                received_rates[receiver_name]["sourceFps"] = (
                    last[receiver_name]["sourceVideoFrames"] - first[receiver_name]["sourceVideoFrames"]
                ) / interval
            if receiver_name == "localReceive":
                received_rates[receiver_name]["freshProgramFps"] = (
                    last[receiver_name]["sentFreshProgramFrames"] - first[receiver_name]["sentFreshProgramFrames"]
                ) / interval
        write(out / "rtc-rates.json", received_rates)
        markers = staging.api("/native-audio-markers")
        write(out / "linux-received-audio.json", markers)
        remote_mix_ok = (abs(time.time() - markers["updatedUnix"]) <= 8
                         and markers["markerHz"] == [541, 913, 1301]
                         and markers["djAndSoundboardSeconds"] >= 40
                         and markers["absoluteOverlapSeconds"] >= 54
                         and markers["longestInteriorSilenceSeconds"] <= .51
                         and markers["matchedSeconds"][0] <= .5)
        local("clipsSave")
        wait_for(lambda: list((root / "clips").glob("*.mp4")), "saved clip")
        local("record", enabled=False)
        local("clipsEnable", enabled=False)
        local("broadcastStop")
        receiver.wait(15)
    verifier = Path(__file__).with_name("verify-windows-output-playback.py")
    subprocess.run([sys.executable, verifier, out], check=True)
    for direction, endpoints in results.items():
        if endpoints["host"]["freshProgramFps"] < 27 or endpoints["guest"]["videoFramesPerSecond"] < 27:
            raise RuntimeError(f"{direction} did not deliver 27 fresh program frames per second: {endpoints}")
    if received_rates["localReceive"]["freshProgramFps"] < 27:
        raise RuntimeError(f"Windows program source fell behind under load: {received_rates}")
    if any(rate["videoFps"] < 27 or rate["audioBlocksPerSecond"] < 90 for rate in received_rates.values()):
        raise RuntimeError(f"Incoming Studio media fell behind during the output run: {received_rates}")
    if not remote_mix_ok:
        raise RuntimeError("Linux guest did not receive the expected mix-minus program return")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("evidence", type=Path, help="A new directory for this run")
    parser.add_argument("--refresh-staging", action="store_true")
    run(parser.parse_args())

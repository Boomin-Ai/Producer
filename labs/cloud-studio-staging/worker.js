import nativePeer from "./native_peer.py";
import rtcIO from "./studio_rtc_io.py";
import rtcVideo from "./studio_rtc_video.py";
import compactResult from "./native_command_result.py";
import startup from "./native_startup.py";
import testSet from "./native_test_set.json";
import markers from "./studio_markers.py";
import dtlsFix from "./studio_dtls.py";
import { getSandbox } from "@cloudflare/sandbox";
export { Sandbox } from "@cloudflare/sandbox";
import broker from "./stage-signaling.js";
export {SignalRoom} from "./stage-signaling.js";
import host from "./host.py";
import guestSource from "./guest.mjs";
import runnerSource from "./run.mjs";
async function installLinuxPeerTransport(box) {
  // The staged 4af2196 peer delegates DTLS framing to aiortc 1.14.
  const path = "/tmp/native-rtc";
  const dir = await box.exec("mkdir -p /tmp/native-rtc");
  if (!dir.success) throw new Error("Could not prepare Linux Studio transport");
  await box.writeFile(path + "/studio_rtc_io.py", rtcIO);
  await box.writeFile(path + "/studio_rtc_video.py", rtcVideo);
  const native = "/tmp/native-studio-4af2196/rtc/producer-rtc.py";
  const present = await box.exec("test -f " + native);
  if (present.success) {
    await box.writeFile(native, nativePeer);
    await box.writeFile(native.replace("producer-rtc.py","studio_dtls.py"),dtlsFix);
  }
  await box.writeFile(path + "/studio_dtls.py", dtlsFix);
  await box.writeFile(path + "/studio_markers.py", markers);
  await box.writeFile(path + "/sitecustomize.py", startup);
}
export default {
  async fetch(request, env) {
    if (!env.RUN_KEY) return new Response("Unavailable",{status:503});
    const pathName=new URL(request.url).pathname;
    const brokerKey=Buffer.from(await crypto.subtle.digest("SHA-256",new TextEncoder().encode("native-signaling/"+env.RUN_KEY))).toString("hex");
    if(pathName==="/sessions" || pathName.startsWith("/r/")) return broker.fetch(request,{ROOMS:env.ROOMS,CREATE_KEY:brokerKey});
    if (
      !env.RUN_KEY ||
      request.headers.get("Authorization") !== "Bearer " + env.RUN_KEY
    )
      return new Response("Forbidden", { status: 403 });
    try {
      const box = getSandbox(env.Sandbox, "studio", { sleepAfter: "5m" });
      const path = new URL(request.url).pathname;
      if (request.method === "POST" && path === "/turn") {
        if (!env.TURN_KEY_ID || !env.TURN_KEY_API_TOKEN)
          return new Response("Staging TURN credentials are missing", {
            status: 503,
          });
        const response = await fetch(
          "https://rtc.live.cloudflare.com/v1/turn/keys/" +
            encodeURIComponent(env.TURN_KEY_ID) +
            "/credentials/generate-ice-servers",
          {
            method: "POST",
            headers: {
              Authorization: "Bearer " + env.TURN_KEY_API_TOKEN,
              "Content-Type": "application/json",
            },
            body: JSON.stringify({ ttl: 600 }),
          },
        );
        if (!response.ok)
          return new Response(
            "TURN credential service returned " + response.status,
            { status: 502 },
          );
        const { iceServers } = await response.json();
        return Response.json(
          { iceServers },
          { headers: { "Cache-Control": "no-store" } },
        );
      }
      if(path==="/native-audio-markers") {
        if(request.method==="GET") {
          const result=await box.exec("cat /tmp/native-received-marker-levels.json");
          return Response.json(result.success?JSON.parse(result.stdout):{windows:0}, {headers:{"Cache-Control":"no-store"}});
        }
        if(request.method==="POST") {
          await installLinuxPeerTransport(box);
          return Response.json({ready:true});
        }
        return new Response("Unsupported",{status:405});
      }
      if(path==="/native-diagnostics"){
        const info=await box.exec("ps -eo pid,ppid,comm,nlwp,%cpu,rss --sort=-%cpu | head -18; cat /sys/fs/cgroup/cpu.max /sys/fs/cgroup/cpu.stat /sys/fs/cgroup/memory.max; ls /dev/dri 2>/dev/null || true; tail -c 800 /tmp/native-runtime.log");
        return Response.json({output:info.stdout});
      }
      if (path === "/native-test-set" && request.method === "POST") {
        const {look}=await request.json();
        if (!["opening","interview","classic"].includes(look)) return new Response("Unknown fixture look",{status:400});
        const cmd=look==="classic" ? {op:"runSegment",show:"classic",segment:"interview"} :
          {op:"setMount",id:"studio-duet",layout:{landscape:look+"-landscape",vertical:look+"-vertical"}};
        const compact=Buffer.from(compactResult).toString("base64");
        const result=await box.exec(`cd /tmp/native-studio-4af2196 && PRODUCER_NATIVE_ROOM_HOME=/tmp/native-profile ./producer-native-room --request '${JSON.stringify(cmd)}' | python3 -c "$(echo ${compact}|base64 -d)" setMount`);
        return Response.json(result.success?JSON.parse(result.stdout):{error:"Could not select the Studio test look"},{status:result.success?200:500});
      }
      if (path === "/native-command" && request.method==="POST") {
        const cmd=await request.json();
        if(!["state","rtcStart","rtcLink","rtcMedia","rtcStage","rtcAdmit","rtcEnd","quit"].includes(cmd.op))return new Response("Unsupported",{status:400});
        const encoded=Buffer.from(JSON.stringify(cmd)).toString("base64");
        const compact=Buffer.from(compactResult).toString("base64");
        const res=await box.exec(`cd /tmp/native-studio-4af2196 && PRODUCER_NATIVE_ROOM_HOME=/tmp/native-profile ./producer-native-room --request "$(echo ${encoded}|base64 -d)" | python3 -c "$(echo ${compact}|base64 -d)" ${cmd.op}`);
        if(!res.success)return Response.json({error:res.stderr.slice(-400)},{status:503});
        const result=JSON.parse(res.stdout);
        return Response.json(result);
      }
      if(path==="/native-rtc-setup" && request.method==="POST"){
        const cfg=await request.json();
        await box.writeFile("/tmp/native-profile/rtc-signaling.json",JSON.stringify({origin:new URL(request.url).origin,createKey:brokerKey}));
        await box.writeFile("/tmp/native-profile/ice.json",JSON.stringify(cfg));
        const res=await box.exec("(chmod 600 /tmp/native-profile/ice.json /tmp/native-profile/rtc-signaling.json && apt-get install -qq -y libportaudio2 >/tmp/native-audio.log && python3 -m pip install --quiet --target /tmp/native-rtc cryptography==50.0.2 pyOpenSSL==26.4.0 aiortc==1.14.0 sounddevice==0.5.3 numpy==2.2.6 pillow==12.1.1 >/tmp/native-python.log 2>&1)",{timeout:180000});
        if(res.success) await installLinuxPeerTransport(box);
        return Response.json({ok:res.success},{status:res.success?200:500});
      }
      if (path === "/native-restart" && request.method === "POST") {
        await installLinuxPeerTransport(box);
        await box.exec(`python3 -c 'import json,pathlib; p=pathlib.Path("/tmp/native-profile/room.json"); d=json.loads(p.read_text()); d.get("inputs",{}).pop("camera",None);d.get("inputs",{}).pop("microphone",None);p.write_text(json.dumps(d))' `);
        const current=await box.exec("pgrep -x producer-native >/dev/null; cd /tmp/native-studio-4af2196 && PRODUCER_NATIVE_ROOM_HOME=/tmp/native-profile ./producer-native-room --request '{\"op\":\"state\"}' >/dev/null");
        if(current.success)return Response.json({ready:true});
        await box.startProcess("cd /tmp/native-studio-4af2196 && mkdir -p /tmp/native-font/Fonts && ln -sf /usr/share/fonts/truetype/dejavu/DejaVuSans.ttf /tmp/native-font/Fonts/segoeui.ttf && ln -sf /usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf /tmp/native-font/Fonts/segoeuib.ttf && export WINDIR=/tmp/native-font XDG_RUNTIME_DIR=/tmp/native-runtime PRODUCER_NATIVE_ROOM_HOME=/tmp/native-profile PRODUCER_DEV_OPEN_LOCAL_ROOM=1 PRODUCER_NO_AUTO_CAPTURE=1 PRODUCER_STAGING_ICE_FILE=/tmp/native-profile/ice.json PYTHONPATH=/tmp/native-rtc && mkdir -p $XDG_RUNTIME_DIR && chmod 700 $XDG_RUNTIME_DIR && ./producer-native-room --serve-studio >/tmp/native-runtime.log 2>&1",{processId:"native-retry-"+Date.now()});
        const status=await box.exec("(cd /tmp/native-studio-4af2196; for i in $(seq 1 12); do PRODUCER_NATIVE_ROOM_HOME=/tmp/native-profile ./producer-native-room --request '{\"op\":\"state\"}' >/dev/null 2>&1 && exit 0; sleep 1; done; tail -c 1400 /tmp/native-runtime.log; exit 1)");
        return Response.json({ready:status.success,diagnostic:status.stdout},{status:status.success?200:503});
      }
      if (path === "/native-status" && request.method === "GET") {
        const result=await box.exec("cd /tmp/native-studio-4af2196 && PRODUCER_NATIVE_ROOM_HOME=/tmp/native-profile ./producer-native-room --request '{\"op\":\"state\"}' >/dev/null");
        if(!result.success)return Response.json({error:result.stderr.slice(-600)},{status:503});
        return Response.json({ready:true});
      }
      if (path === "/native-studio" && request.method === "POST") {
        const url = new URL(await request.text());
        if (url.protocol !== "https:" || !url.hostname.endsWith(".blob.core.windows.net") && !url.hostname.endsWith(".actions.githubusercontent.com")) return new Response("Invalid artifact host",{status:400});
        await box.writeFile("/tmp/native-artifact-url",url.href);
        await box.mkdir("/tmp/native-fixture",{recursive:true});
        await box.writeFile("/tmp/native-fixture/set.json",JSON.stringify(testSet));
        const run=await box.exec(`(set -eu
          umask 077
          mkdir -p /tmp/native-studio-4af2196/rtc /tmp/native-profile
          curl -fsS "$(cat /tmp/native-artifact-url)" -o /tmp/native-artifact.zip
          rm -f /tmp/native-artifact-url
          python3 -c 'import zipfile,pathlib; z=zipfile.ZipFile("/tmp/native-artifact.zip"); [(pathlib.Path("/tmp/native-studio-4af2196")/dest).write_bytes(z.read(next(p for p in z.namelist() if p.endswith("/"+dest)))) for dest in ["producer-native-room", "rtc/producer-rtc.py", "rtc/studio_dtls.py", "rtc/studio_rtc_io.py", "rtc/studio_rtc_video.py"]]'
          cd /tmp/native-studio-4af2196
          echo '07502ca92ef9d3a6ccd5458d58f0acd8160f903a5f9dd7554333887769ad3824  producer-native-room' | sha256sum -c -
          echo '602e41607021b31f95638511b88503d27392ffb7d02c6797157398b4ea4435b9  rtc/producer-rtc.py' | sha256sum -c -
          echo '2c50c18f3796e2be2e7b3fd3ebeedf89671eb5f66a36de12a92e4f41bd1d8242  rtc/studio_dtls.py' | sha256sum -c -
          echo 'b48f39d41424efe1b539b06d2472224a482ce76390f6e6b3f9096b54579d909a  rtc/studio_rtc_io.py' | sha256sum -c -
          echo '549452ecd26fdb78e15c2f4617d18e39f362ef9b4b8f9f1951a2da131c6e1587  rtc/studio_rtc_video.py' | sha256sum -c -
          chmod 700 producer-native-room
          apt-get update -qq
          DEBIAN_FRONTEND=noninteractive apt-get install -qq -y xvfb xauth libasound2 libxkbcommon-x11-0 libwayland-client0 mesa-vulkan-drivers libegl1 ffmpeg >/tmp/native-deps.log
          export PRODUCER_NATIVE_ROOM_HOME=/tmp/native-profile PRODUCER_DEV_OPEN_LOCAL_ROOM=1 PRODUCER_NO_AUTO_CAPTURE=1
          xvfb-run -a ./producer-native-room --snap /tmp/native-studio.png --tree /tmp/native-tree.json --frames 30 --size 1280x800
          test -s /tmp/native-studio.png
          if ! python3 -c 'import json; assert "studio-duet" in json.load(open("/tmp/native-profile/room.json"))["production"]["sets"]' 2>/dev/null; then
            ./producer-native-room --import-authored-set /tmp/native-fixture studio-duet
          fi)
        `,{timeout:180000});
        if(!run.success)return Response.json({error:run.stderr.slice(-1400)},{status:500});
        await installLinuxPeerTransport(box);
        await box.startProcess("cd /tmp/native-studio-4af2196 && mkdir -p /tmp/native-font/Fonts && ln -sf /usr/share/fonts/truetype/dejavu/DejaVuSans.ttf /tmp/native-font/Fonts/segoeui.ttf && ln -sf /usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf /tmp/native-font/Fonts/segoeuib.ttf && export WINDIR=/tmp/native-font XDG_RUNTIME_DIR=/tmp/native-runtime PRODUCER_NATIVE_ROOM_HOME=/tmp/native-profile PRODUCER_DEV_OPEN_LOCAL_ROOM=1 PRODUCER_NO_AUTO_CAPTURE=1 PRODUCER_STAGING_ICE_FILE=/tmp/native-profile/ice.json PYTHONPATH=/tmp/native-rtc && mkdir -p $XDG_RUNTIME_DIR && chmod 700 $XDG_RUNTIME_DIR && ./producer-native-room --serve-studio >/tmp/native-runtime.log 2>&1",{processId:"native-studio-4af2196"});
        return Response.json({build:"4af2196",rendered:true});
      }
      if (request.method === "POST" && path === "/stop") {
        await box.destroy();
        return new Response("Stopped");
      }
      if (request.method === "POST" && path === "/prepare") {
        const bytes = await request.arrayBuffer();
        if (bytes.byteLength > 24000000)
          return new Response("Too large", { status: 413 });
        const digest = Buffer.from(
          await crypto.subtle.digest("SHA-256", bytes),
        ).toString("hex");
        if (digest !== env.PRODUCER_CORE_SHA256)
          return new Response("Build digest mismatch", { status: 422 });
        await box.writeFile(
          "/tmp/producer-core",
          Buffer.from(bytes).toString("base64"),
          { encoding: "base64" },
        );
        await box.writeFile("/tmp/host.py", host);
        const result = await box.exec(
          "chmod +x /tmp/producer-core && /tmp/producer-core layout-fixture >/tmp/layout.json && /tmp/producer-core validate /tmp/layout.json && python3 -m pip install --target /tmp/rtc --disable-pip-version-check --quiet aiortc==1.14.0 aiohttp==3.13.3 pillow==12.1.1 numpy==2.2.6",
          { timeout: 150000 },
        );
        if (!result.success)
          return Response.json(
            { error: result.stderr, output: result.stdout.slice(-500) },
            { status: 500 },
          );
        await box.startProcess(
          "PYTHONPATH=/tmp/rtc python3 /tmp/host.py >/tmp/host.log 2>&1",
          { processId: "studio" },
        );
        const health = await box.exec(
          "(for i in {1..8}; do curl -fsS http://localhost:8080/stats && exit 0; sleep 1; done; cat /tmp/host.log; exit 1)",
        );
        if (!health.success)
          return new Response(health.stdout, { status: 500 });
        return Response.json({
          ready: true,
          digest: JSON.parse(result.stdout).digest,
        });
      }
      if (path === "/start-local-guest" && request.method === "POST") {
        await box.writeFile("/tmp/guest.mjs", guestSource);
        await box.writeFile("/tmp/run.mjs", runnerSource);
        const script = [
          "set -eu",
          "cd /tmp",
          "curl -fsSL https://dl.google.com/linux/direct/google-chrome-stable_current_amd64.deb -o chrome.deb",
          "apt-get update -qq",
          "DEBIAN_FRONTEND=noninteractive apt-get install -qq -y /tmp/chrome.deb >/tmp/guest-install.log",
          "npm install --silent --no-save --prefix /tmp playwright-core@1.65.1",
          "STUDIO_LOCAL_CHROME=/usr/bin/google-chrome STUDIO_ICE='[]' STUDIO_URL=http://127.0.0.1:8080 node /tmp/run.mjs",
        ].join("\n");
        await box.writeFile("/tmp/local.sh", script);
        await box.startProcess(
          "bash /tmp/local.sh >/tmp/guest.log 2>&1; echo $? >/tmp/guest-exit",
          { processId: "guest" },
        );
        return new Response("Started");
      }
      if (path === "/guest-result") {
        const result = await box.exec(
          "tail -c 20000 /tmp/guest.log; if test -f /tmp/guest-exit; then echo EXIT=$(cat /tmp/guest-exit); fi",
        );
        return new Response(result.stdout);
      }
      if (["/offer", "/stats", "/protocol/fixture", "/protocol/layout"].includes(path))
        return box.containerFetch(
          new Request(request.url, {
            method: request.method,
            body: request.method === "POST" ? await request.text() : undefined,
            headers: { "Content-Type": "application/json" },
          }),
          8080,
        );
      return new Response("Missing", { status: 404 });
    } catch (e) {
      return new Response(e.message, { status: 500 });
    }
  },
};


import { chromium } from "playwright-core";
import { readFile, writeFile } from "node:fs/promises";
import { setTimeout as sleep } from "node:timers/promises";
import { startGuest, sampleGuest } from "./guest.mjs";
const base = process.env.STUDIO_URL;
const auth = { Authorization: "Bearer " + process.env.STUDIO_KEY };
const managed = !process.env.STUDIO_LOCAL_CHROME;
async function studio(path, body) {
  const r = await fetch(base + path, {
    method: body === undefined ? "GET" : "POST",
    headers: auth,
    body,
  });
  if (!r.ok)
    throw new Error(
      path + " " + r.status + " " + (await r.text()).slice(0, 1000),
    );
  return r;
}
let browser;
const samples = [];
try {
  if (process.argv[2])
    console.log(
      "Linux validation",
      await (await studio("/prepare", await readFile(process.argv[2]))).text(),
    );
  console.log("Linux studio", await (await studio("/stats")).text());
  browser = process.env.STUDIO_LOCAL_CHROME
    ? await chromium.launch({
        executablePath: process.env.STUDIO_LOCAL_CHROME,
        args: [
          "--no-sandbox",
          "--autoplay-policy=no-user-gesture-required",
          "--disable-features=WebRtcHideLocalIpsWithMdns",
        ],
      })
    : await chromium.connectOverCDP(
        "wss://api.cloudflare.com/client/v4/accounts/" +
          process.env.CF_ACCOUNT +
          "/browser-run/devtools/browser",
        {
          headers: { Authorization: "Bearer " + process.env.CF_BROWSER_TOKEN },
        },
      );
  const context = await browser.newContext();
  const page = await context.newPage();
  await page.goto("about:blank");
  // Resume the AudioContext from an actual browser gesture.
  await page.setContent("<button>Join studio</button>");
  await page.evaluate(
    () =>
      (document.querySelector("button").onclick = () => {
        window.joined = true;
      }),
  );
  await page.click("button");
  const iceServers = managed
    ? (await (await studio("/turn", "")).json()).iceServers
    : JSON.parse(process.env.STUDIO_ICE || "[]");
  const offer = await page.evaluate(startGuest, {
    iceServers,
    iceTransportPolicy: managed ? "relay" : "all",
  });
  if (managed && !offer.sdp.includes(" typ relay"))
    throw new Error("Managed Chrome gathered no TURN relay candidate");
  // aiortc selects a single TURN URL. Prefer TLS on 443 for container egress.
  const hostServers = managed
    ? (await (await studio("/turn", "")).json()).iceServers.flatMap((server) => {
        const urls = [server.urls].flat();
        const url = urls.find(
          (url) => url.startsWith("turns:") && url.includes(":443?"),
        );
        return url ? [{ ...server, urls: url }] : [];
      })
    : iceServers;
  if (managed && !hostServers.length)
    throw new Error("No TURN/TLS endpoint on port 443");
  const answer = await (
    await studio("/offer", JSON.stringify({ offer, iceServers: hostServers }))
  ).json();
  await page.evaluate(
    (answer) => guest.pc.setRemoteDescription(answer),
    answer,
  );
  const readyUntil = Date.now() + 30000;
  while (
    Date.now() < readyUntil &&
    (await page.evaluate(sampleGuest)).frames === 0
  )
    await sleep(1000);
  const first = await page.evaluate(sampleGuest);
  if (!first.frames)
    throw new Error(
      "No decoded program frames: " +
        JSON.stringify(first) +
        "; host " +
        (await (await studio("/stats")).text()),
    );
  async function clockOffset(read){
    let best;
    for(let i=0;i<7;i++){const before=Date.now();const stamp=await read();const after=Date.now();
      if(!best || after-before<best.span) best={offset:stamp-(before+after)/2,span:after-before};
    }
    return best;
  }
  const guestClock=await clockOffset(()=>page.evaluate(()=>Date.now()));
  const hostClock=await clockOffset(async()=>(await (await studio("/stats")).json()).clockMs);
  const hostMinusGuest=hostClock.offset-guestClock.offset;
  const signedMs=n=>((Math.round(n)+0x800000)&0xffffff)-0x800000;
  const start = performance.now();
  let last = { chrome: first, host: await (await studio("/stats")).json() };
  while (performance.now() - start < 180000) {
    await sleep(
      Math.min(10000, Math.max(1, 180000 - (performance.now() - start))),
    );
    const sample = {
      seconds: (performance.now() - start) / 1000,
      chrome: await page.evaluate(sampleGuest),
      host: await (await studio("/stats")).json(),
    };
    sample.clockUncertaintyMs=(hostClock.span+guestClock.span)/2+2;
    sample.guestToProducerMs=signedMs(sample.host.hostReceivedMs-sample.host.guestMark-hostMinusGuest);
    sample.producerToWebMs=signedMs(sample.chrome.sampledMs-sample.chrome.hostMark+hostMinusGuest);
    if(samples.length===0 || sample.seconds>=179) await page.screenshot({path:samples.length?"program-return-final.png":"program-return-first.png"});
    samples.push(sample);
    console.log(JSON.stringify(sample));
    if (
      sample.chrome.state !== "connected" ||
      !(sample.chrome.roundTripFrameAgeMs>=0 && sample.chrome.roundTripFrameAgeMs<3000) ||
      Math.abs(sample.host.guestToneHz-440)>30 ||
      (managed && sample.chrome.candidateType !== "relay") ||
      sample.chrome.frames <= last.chrome.frames ||
      sample.chrome.packets <= last.chrome.packets ||
      Math.abs(sample.chrome.toneHz - 660) > 35 ||
      sample.host.audible <= last.host.audible ||
      sample.host.video <= last.host.video
    )
      throw new Error("Media failed at " + sample.seconds);
    last = sample;
  }
  console.log("PASS: one guest, 180 seconds");
} finally {
  try {
    await browser?.close();
  } finally {
    if (!process.env.STUDIO_LOCAL_CHROME)
      console.log(await (await studio("/stop", "")).text());
    await writeFile("samples.json", JSON.stringify(samples, null, 2));
  }
}


"use strict";
const $ = (s) => document.querySelector(s),
  all = (s) => [...document.querySelectorAll(s)];
const live = [$("#host"), $("#guest")],
  cutting = $("#cutting"),
  scrub = $("#seek"),
  film = $("#film"),
  save = $("#save"),
  start = $("#start"),
  end = $("#end");
let lens = "both",
  format = "tall",
  moving = !matchMedia("(prefers-reduced-motion:reduce)").matches,
  active = true,
  drag = false,
  ready = false;
const swap = (attr, v) =>
  all("[data-" + attr + "]").forEach((el) => el.setAttribute("aria-pressed", el.dataset[attr] === v));
const ic = (name) => '<svg><use href="#' + name + '"/></svg>';
const frames = [];
for (let i = 0; i < 18; i++) {
  const el = document.createElement("i");
  frames.push(el);
  $(".strip").append(el);
  el.style.backgroundPosition = (Math.floor((i * 12) / 18) / 11) * 100 + "% center";
}
function refreshStrip() {
  frames.forEach(
    (el, i) =>
      (el.style.backgroundImage =
        "url(" +
        (lens === "host" || (lens === "both" && (i < 5 || i > 12))
          ? "/assets/showtime/host-strip.jpg"
          : "/assets/showtime/guest-strip.jpg") +
        ")"),
  );
}
refreshStrip();
function crop(c, v, x, y, w, h, z = 1, offset = 0) {
  if (v.readyState < 2) return;
  const ratio = Math.max(w / v.videoWidth, h / v.videoHeight) * z,
    sw = w / ratio,
    sh = h / ratio;
  const sx = Math.min(
    v.videoWidth - sw,
    Math.max(0, (v === live[0] || v.dataset.n === "host" ? 0.375 : 0.53) * v.videoWidth - sw / 2),
  );
  const sy = Math.max(0, Math.min(v.videoHeight - sh, (v.videoHeight - sh) * 0.38 + offset));
  c.drawImage(v, sx, sy, sw, sh, x, y, w, h);
}
function scene(canvas, videos, shot) {
  // Preserve the last frame until both inputs are ready after a seek.
  if (videos.some((v) => v.readyState < 2 || v.seeking)) return;
  const c = canvas.getContext("2d", { alpha: false }),
    w = canvas.width,
    h = canvas.height,
    t = h > w,
    duo = shot === "both";
  c.fillStyle = "#17322d";
  c.fillRect(0, 0, w, h);
  if (duo) {
    if (t) {
      crop(c, videos[0], 0, 0, w, 637, 1.12);
      crop(c, videos[1], 0, 643, w, 637, 1.0);
    } else {
      crop(c, videos[0], 0, 0, 637, h, 1.06);
      crop(c, videos[1], 643, 0, 637, h, 1);
    }
  } else crop(c, videos[shot === "host" ? 0 : 1], 0, 0, w, h);
  const top = c.createLinearGradient(0, 0, 0, 210);
  top.addColorStop(0, "#0008");
  top.addColorStop(1, "#0000");
  c.fillStyle = top;
  c.fillRect(0, 0, w, 210);
  const g = c.createLinearGradient(0, h - 260, 0, h);
  g.addColorStop(0, "#0000");
  g.addColorStop(1, "#021513c4");
  c.fillStyle = g;
  c.fillRect(0, h - 260, w, 260);
  c.fillStyle = "#fff";
  c.font = "660 " + (t ? 31 : 25) + "px tight,Arial";
  c.textAlign = "left";
  c.fillText("Studio Sessions", t ? 90 : 82, t ? 66 : 58);
  c.save();
  c.translate(t ? 55 : 49, t ? 54 : 49);
  c.rotate(((videos[0].currentTime || 0) * Math.PI) / 24);
  c.fillStyle = "#d6ff74";
  for (let i = 0; i < 8; i++) {
    c.rotate(Math.PI / 8);
    c.fillRect(-3, -22, 6, 44);
  }
  c.restore();
  const title = "The creative process";
  c.fillStyle = "#d6ff74";
  c.beginPath();
  if (c.roundRect) c.roundRect(30, h - (t ? 147 : 123), t ? 242 : 205, t ? 46 : 38, 5);
  else c.rect(30, h - (t ? 147 : 123), t ? 242 : 205, t ? 46 : 38);
  c.fill();
  c.fillStyle = "#101e17";
  c.font = "670 " + (t ? 23 : 19) + "px tight,Arial";
  c.fillText("IN CONVERSATION", t ? 46 : 45, h - (t ? 115 : 97));
  c.fillStyle = "white";
  c.font = "580 " + (t ? 63 : 55) + "px tight,Arial";
  c.fillText(title, 29, h - (t ? 34 : 29), w - 52);
}
// Keep the existing draft and submission ID when a visitor closes and reopens Services.
const form = $("#inquiry"),
  feedback = $("#result");
let submission;
form.oninput = () => {
  submission = null;
  feedback.textContent = "";
};
form.onsubmit = async (event) => {
  event.preventDefault();
  const fields = $("fieldset", form);
  if (fields.disabled) return;
  const body = new URLSearchParams(new FormData(form));
  if (!body.get("brief").trim()) {
    feedback.textContent = "Please describe your show.";
    form.elements.brief.focus();
    return;
  }
  submission ??= crypto.randomUUID();
  body.set("submission_id", submission);
  fields.disabled = true;
  feedback.textContent = "Sending…";
  try {
    const r = await fetch(form.action, { method: "POST", body });
    if (r.status === 422) {
      feedback.textContent = "Check your name, email and show description.";
      return;
    }
    if (r.status === 429) {
      feedback.textContent = "Please wait a while before sending another inquiry.";
      return;
    }
    if (!r.ok || !(await r.json()).accepted) throw Error();
    form.reset();
    submission = null;
    feedback.textContent = "Thanks! We received your production request.";
  } catch {
    feedback.textContent = "We couldn’t confirm delivery. Your details are still here. Please try again.";
  } finally {
    fields.disabled = false;
  }
};

function planShow() {
  if (!$("#services").open) $("#services").showModal();
}
$("#contact").onclick = planShow;
function followHash() {
  if (["#services", "#services-sheet"].includes(location.hash)) planShow();
  if (["#production-protocol", "#show-release"].includes(location.hash))
    location.replace("/protocol/v1/" + (location.hash === "#show-release" ? "#show-execution" : ""));
  if (["#studio", "#projects"].includes(location.hash)) $("#workflow").scrollIntoView();
}
window.addEventListener("hashchange", followHash);
followHash();
async function openInstaller() {
  $("#install").showModal();
  try {
    const r = await fetch("/download/meta.json");
    if (!r.ok) return;
    const { platforms } = await r.json();
    if (!platforms || !Object.keys(platforms).length) return;
    for (const link of all('#install a[href^="/download/"]')) {
      const build = platforms[link.pathname.split("/").pop()];
      link.hidden = !build;
      if (build?.version) link.querySelector("span").textContent = "v" + build.version;
    }
  } catch {
    /* Stable installer routes stay usable when metadata is offline. */
  }
}
all("[data-download]").forEach((el) => (el.onclick = openInstaller));
// The first six seconds are common to both source clips. Local blob URLs
// keep seeking independent of byte-range support at the CDN edge.
const duration = 6;
const caption = $(".caption"),
  hint = caption.textContent;
const clipStatus = $("#clip-status");
const wide = $("#wide"),
  tall = $("#tall"),
  play = $("#play"),
  clock = $("#time");
const track = $(".track"),
  editor = $("#edit");
const cuts = all("[data-lens]");
const setMessage = (text) => {
  caption.textContent = text;
};
const previews = new Map();
async function loadSource(v) {
  const path = v.dataset.path;
  if (!previews.has(path)) {
    const request = fetch(path, { signal: AbortSignal.timeout(15000) })
      .then(async (response) => {
        if (!response.ok || !response.headers.get("content-type")?.startsWith("video/"))
          throw Error("No video");
        return URL.createObjectURL(await response.blob());
      })
      .catch((e) => {
        previews.delete(path);
        throw e;
      });
    previews.set(path, request);
  }
  const url = await previews.get(path);
  if (v.src !== url) {
    v.src = url;
    v.load();
  }
}
function waitForMedia(v, event, timeout = 6000) {
  return new Promise((resolve, reject) => {
    function done(e) {
      clearTimeout(timer);
      v.removeEventListener("error", done);
      v.removeEventListener(event, done);
      if (e?.type === event) resolve();
      else reject(Error("Media unavailable"));
    }
    const timer = setTimeout(done, timeout);
    v.addEventListener(event, done);
    v.addEventListener("error", done);
  });
}
const decoded = (v) => (v.readyState >= 2 ? Promise.resolve() : waitForMedia(v, "loadeddata"));
const setTime = (videos, t) => videos.forEach((v) => (v.currentTime = t));
function updateIcon() {
  play.innerHTML = ic(moving ? "pause" : "playicon");
  play.setAttribute("aria-label", moving ? "Pause preview" : "Play preview");
}
function playing() {
  const run = moving && !drag && active && !document.hidden && ready;
  updateIcon();
  if (!run) {
    live.forEach((v) => v.pause());
    return;
  }
  Promise.all(live.map((v) => v.play())).catch((e) => {
    if (e.name === "AbortError" || !moving) return;
    moving = false;
    playing();
    setMessage("Press play to start the demo.");
  });
}
function position(t) {
  scrub.value = t;
  track.style.setProperty("--x", Math.min(t / duration, 1) * 100 + "%");
  clock.firstChild.nodeValue = "00:0" + Math.min(duration, Math.floor(t)) + " ";
}
function jump(t) {
  setTime(live, t);
  position(t);
}
function draw() {
  scene(wide, live, lens);
  scene(tall, live, lens);
}
let last = 0;
function cycle(now) {
  requestAnimationFrame(cycle);
  if (document.hidden || now - last < 31) return;
  last = now;
  if (ready && active && !drag && moving) {
    if (live[0].currentTime >= 5.98 || live[0].ended) {
      jump(0);
      playing();
    }
    if (!live[1].seeking && Math.abs(live[1].currentTime - live[0].currentTime) > 0.12)
      live[1].currentTime = live[0].currentTime;
    position(live[0].currentTime);
    if (!cutting.open) draw();
  }
  if (cutting.open && clipReady && !sizing) {
    if (clips[0].currentTime >= Number(end.value) || clips[0].ended) {
      if (exportJob) stopExport();
      else replay();
      return;
    }
    scene(film, clips, lens);
  }
}
async function prepare() {
  play.disabled = true;
  cuts.forEach((el) => (el.disabled = true));
  try {
    await Promise.all([
      document.fonts.ready,
      ...live.map(async (v) => {
        v.muted = true;
        await loadSource(v);
        await decoded(v);
      }),
    ]);
    live.forEach((v) => (v.onseeked = draw));
    ready = true;
    draw();
    jump(1.48);
    $("#cut").disabled = scrub.disabled = false;
    cuts.forEach((el) => (el.disabled = false));
    setMessage(hint);
    playing();
  } catch {
    moving = false;
    updateIcon();
    setMessage("The demo couldn’t load. Press play to retry.");
  } finally {
    play.disabled = false;
  }
}
new IntersectionObserver(([e]) => {
  active = e.isIntersecting;
  playing();
}).observe($(".console"));
document.addEventListener("visibilitychange", () => {
  if (document.hidden && exportJob) cancelExport("Keep this tab open while saving. Please try again.");
  playing();
});
play.onclick = () => {
  moving = !moving;
  setMessage(hint);
  if (!ready) prepare();
  else playing();
};
scrub.onpointerdown = (e) => {
  drag = true;
  scrub.setPointerCapture(e.pointerId);
  playing();
};
scrub.oninput = () => jump(+scrub.value);
scrub.onlostpointercapture = () => {
  drag = false;
  playing();
};
cuts.forEach(
  (b) =>
    (b.onclick = () => {
      lens = b.dataset.lens;
      swap("lens", lens);
      draw();
      refreshStrip();
    }),
);
all("dialog").forEach((d) => {
  d.querySelector(".close").onclick = () => d.close();
  d.addEventListener("click", (e) => {
    if (e.target !== d) return;
    const r = d.getBoundingClientRect();
    if (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom) d.close();
  });
});
$("#info").onclick = () => $("#about").showModal();
all("[data-demo]").forEach(
  (el) =>
    (el.onclick = async () => {
      const id = el.dataset.demo;
      swap("demo", id);
      all("#evidence img,#evidence video").forEach((item) => {
        item.hidden = item.id !== id;
      });
      const selected = $("#" + id);
      $("#realcap").textContent = selected.getAttribute("alt") || selected.getAttribute("aria-label");
      if (id !== "edit") {
        editor.pause();
        return;
      }
      try {
        await loadSource(editor);
        if (!editor.hidden) await editor.play();
      } catch {
        if (!editor.hidden) $("#realcap").textContent = "Select the timeline preview to play it.";
      }
    }),
);
$("#evidence").onclick = () => {
  const item = $("#evidence img:not([hidden]),#evidence video:not([hidden])");
  const media = item.cloneNode();
  media.removeAttribute("id");
  if (media.tagName === "VIDEO") {
    media.controls = true;
    media.muted = true;
    media.autoplay = true;
    media.currentTime = item.currentTime;
    if (!media.src) media.src = item.dataset.path;
    item.pause();
  }
  $("#zoom .media").replaceChildren(media);
  $("#zoom").showModal();
};
$("#zoom").onclose = () => {
  $("#zoom .media").replaceChildren();
  if (!editor.hidden) editor.play().catch(() => {});
};
// Clip editing has independent playheads so the live demo can keep running.
let clips = [],
  clipReady = false,
  sizing = false,
  exportJob = null,
  outfile,
  queue = 0;
const types = ["video/mp4;codecs=avc1.42001f", "video/mp4", "video/webm;codecs=vp8", "video/webm"];
const type = window.MediaRecorder && types.find((t) => MediaRecorder.isTypeSupported(t));
const supported = Boolean(type && film.captureStream);
function setRange() {
  const a = Number(start.value),
    b = Number(end.value);
  $(".time").textContent = (b - a).toFixed(1) + " seconds";
  start.nextElementSibling.textContent = a.toFixed(1);
  end.nextElementSibling.textContent = b.toFixed(1);
}
function replay() {
  if (!clipReady || !cutting.open) return;
  setTime(clips, +start.value);
  clips.forEach((v) =>
    v.play().catch((e) => {
      if (e.name !== "AbortError" && cutting.open)
        clipStatus.textContent = "Playback paused. Adjust the trim points to retry.";
    }),
  );
}
function orient() {
  swap("format", format);
  film.width = format === "wide" ? 1280 : 720;
  film.height = format === "wide" ? 720 : 1280;
  if (clipReady) scene(film, clips, lens);
}
all("[data-format]").forEach(
  (b) =>
    (b.onclick = () => {
      format = b.dataset.format;
      orient();
    }),
);
$("#cut").onclick = async () => {
  if (!ready) return;
  const id = ++queue;
  cutting.showModal();
  clipStatus.textContent = "";
  const at = Math.min(3, Math.max(0, +scrub.value - 1.5));
  start.value = at;
  end.value = +start.value + 3;
  orient();
  setRange();
  save.disabled = true;
  clips = live.map((v) => {
    const item = v.cloneNode(true);
    item.removeAttribute("id");
    item.dataset.n = v.id;
    item.muted = true;
    item.playsInline = true;
    item.onseeked = () => {
      if (id === queue && clipReady && sizing) scene(film, clips, lens);
    };
    item.load();
    return item;
  });
  try {
    await Promise.all(clips.map(decoded));
    if (queue !== id || !cutting.open) return;
    clipReady = true;
    replay();
    save.disabled = !supported;
    if (!supported) clipStatus.textContent = "This browser can preview the clip. Try Chrome to save it.";
  } catch {
    if (id === queue) clipStatus.textContent = "Close this window and reopen the clip to retry.";
  }
};
for (const el of [start, end]) {
  el.oninput = () => {
    if (+end.value - +start.value < 0.5) el.value = el === start ? +end.value - 0.5 : +start.value + 0.5;
    sizing = true;
    setRange();
    clips.forEach((v) => {
      v.pause();
      v.currentTime = el === start ? +start.value : +end.value - 0.04;
    });
  };
  el.onchange = () => {
    sizing = false;
    replay();
  };
  el.onpointercancel = el.onchange;
}
function lock(state) {
  for (const el of all("#cutting input,#cutting button:not(.close)")) el.disabled = state;
  save.disabled = state || !supported;
  save.innerHTML = state ? "Saving clip…" : ic("down") + "Save clip";
}
function releaseExport() {
  const job = exportJob;
  if (!job) return;
  exportJob = null;
  clearTimeout(job.timeout);
  if (job.recorder?.state === "recording") job.recorder.stop();
  job.stream?.getTracks().forEach((t) => t.stop());
  sizing = false;
  lock(false);
  replay();
}
function cancelExport(message = "Couldn’t save this clip. Try again with this tab open.") {
  releaseExport();
  clipStatus.textContent = message;
}
function stopExport() {
  if (exportJob?.recorder?.state !== "recording") return;
  sizing = true;
  clips.forEach((v) => v.pause());
  exportJob.recorder.stop();
}
function deliver(job) {
  if (exportJob !== job) return;
  if (!job.parts.length) {
    cancelExport();
    return;
  }
  const data = new Blob(job.parts, { type: job.recorder.mimeType });
  releaseExport();
  if (outfile) URL.revokeObjectURL(outfile);
  outfile = URL.createObjectURL(data);
  const a = document.createElement("a");
  a.href = outfile;
  a.download =
    "Studio Sessions - " +
    (format === "wide" ? "Landscape" : "Portrait") +
    (data.type.includes("mp4") ? ".mp4" : ".webm");
  a.textContent = "Download again";
  clipStatus.replaceChildren(a);
  a.click();
}
save.onclick = async () => {
  if (!clipReady || exportJob || !supported) return;
  const job = { parts: [] };
  exportJob = job;
  sizing = true;
  lock(true);
  clipStatus.textContent = "";
  const from = Number(start.value);
  job.timeout = setTimeout(
    () => {
      if (exportJob === job) cancelExport();
    },
    (+end.value - from) * 1000 + 5000,
  );
  try {
    await Promise.all(
      clips.map(async (v) => {
        v.pause();
        if (!v.seeking && v.readyState >= 2 && Math.abs(v.currentTime - from) < 0.001) return;
        v.currentTime = from;
        if (v.seeking) await waitForMedia(v, "seeked", 3000);
        await decoded(v);
      }),
    );
    if (exportJob !== job) return;
    scene(film, clips, lens);
    job.stream = film.captureStream(25);
    const recorder = new MediaRecorder(job.stream, { mimeType: type, videoBitsPerSecond: 3600000 });
    job.recorder = recorder;
    recorder.ondataavailable = (e) => {
      if (e.data.size) job.parts.push(e.data);
    };
    recorder.onerror = () => {
      if (exportJob === job) cancelExport();
    };
    recorder.onstop = () => deliver(job);
    recorder.start();
    sizing = false;
    await Promise.all(clips.map((v) => v.play()));
  } catch {
    if (exportJob === job) cancelExport();
  }
};
cutting.onclose = () => {
  queue++;
  clipReady = false;
  releaseExport();
  sizing = false;
  clips.forEach((v) => {
    v.pause();
    v.removeAttribute("src");
    v.load();
  });
  clips = [];
  if (outfile) {
    URL.revokeObjectURL(outfile);
    outfile = null;
  }
  draw();
};
requestAnimationFrame(cycle);
prepare();

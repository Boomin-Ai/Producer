"use strict";
// Bookmarks from the original Protocol launch.
if (["#production-protocol", "#show-release"].includes(location.hash))
  location.replace("/protocol/v1/" + (location.hash === "#show-release" ? "#show-execution" : ""));
const $ = (q, el = document) => el.querySelector(q),
  all = (q, el = document) => [...el.querySelectorAll(q)];
const icon = (n) => '<svg aria-hidden="true"><use href="#' + n + '"/></svg>';
const v = $("#scene"),
  seek = $("#seek"),
  bar = $("#rail"),
  play = $("#playbutton"),
  shot = $(".hero");
const sheet = $("#sheet"),
  inside = $("#showcase"),
  desk = $("#desk");
const versions = { amber: "Amber", ice: "Ice", violet: "Violet" };
let light = "amber",
  frame = matchMedia("(max-width:700px)").matches ? "tall" : "wide",
  moment = 128 / 30,
  playing = false,
  tracking = false;
let switching = false,
  previous = null,
  lastCount = 0,
  lastLight,
  inView = true;
function pressed(buttons, prop, val) {
  for (const b of buttons) b.setAttribute("aria-pressed", b.dataset[prop] === val);
}
function filmstrip() {
  const count = Math.max(6, Math.min(38, Math.round(((bar.clientWidth / bar.clientHeight) * 9) / 16)));
  if (count === lastCount && light === lastLight) return;
  lastCount = count;
  lastLight = light;
  const frames = $("#frames");
  frames.replaceChildren();
  for (let j = 0; j < count; j++) {
    let f = document.createElement("b");
    f.style.backgroundImage = "url(/assets/studio/" + light + "-strip.jpg)";
    f.style.backgroundPosition = (Math.round((j / (count - 1)) * 37) / 37) * 100 + "% 50%";
    frames.append(f);
  }
}
function position(s) {
  moment = Math.min(569 / 30, Math.max(0, s));
  const f = Math.round(30 * moment);
  seek.value = f;
  seek.setAttribute("aria-valuetext", moment.toFixed(1) + " of 19 seconds");
  bar.style.setProperty("--progress", (100 * f) / 569 + "%");
  $("#clock").firstChild.nodeValue = "00:" + String(Math.floor(moment)).padStart(2, "0") + " ";
}
function refreshPlay() {
  const active = playing && inView && !sheet.open && !document.hidden && !tracking;
  play.innerHTML = icon(active ? "pause" : "play");
  play.setAttribute("aria-label", (active ? "Pause" : "Play") + " Light Wheel");
  if (!active) v.pause();
  else if (!switching) {
    const current = sources.get(v);
    v.play().catch((error) => {
      if (current === sources.get(v) && error.name !== "AbortError") {
        playing = false;
        refreshPlay();
      }
    });
  }
}
function updateStudio() {
  const type = $("details[open]")?.dataset.img || "wheel";
  const images = { wheel: light === "amber" ? "motion" : light, score: "score", depth: "depth" };
  desk.src = "/assets/studio/" + images[type] + "-studio.jpg";
  desk.alt =
    { wheel: "Light Wheel", score: "Hot Wax", depth: "Undertow" }[type] +
    " in Producer Dev with both formats side by side";
}
// A cold Pages response can ignore Range and start at frame zero.
// Give the browser a seekable source for each short demo. Keep just the
// current version per player and cancel unfinished transfers on switches.
const sources = new WeakMap();
function releasePreview(player) {
  const current = sources.get(player);
  if (!current) return;
  current.controller.abort();
  player.pause();
  player.onloadedmetadata = null;
  player.onerror = null;
  player.removeAttribute("src");
  player.load();
  if (current.url) URL.revokeObjectURL(current.url);
  sources.delete(player);
}
async function preview(player, path, onReady) {
  releasePreview(player);
  const source = { controller: new AbortController() };
  sources.set(player, source);
  const { signal } = source.controller;
  player.setAttribute("aria-busy", "true");
  const failed = () => {
    if (signal.aborted) return;
    player.removeAttribute("aria-busy");
    if (player === v) {
      switching = false;
      playing = false;
      refreshPlay();
      $("#announce").textContent = "Preview unavailable. You can still download this project.";
    } else {
      $(".info p", inside).textContent = "Preview unavailable. Try another format or reopen this project.";
    }
  };
  try {
    const response = await fetch(path, { signal });
    if (!response.ok) throw Error();
    const file = await response.blob();
    if (signal.aborted) return;
    source.url = URL.createObjectURL(file);
    player.onerror = failed;
    player.onloadedmetadata = () => {
      if (signal.aborted) return;
      player.removeAttribute("aria-busy");
      onReady();
    };
    player.src = source.url;
    player.load();
  } catch {
    failed();
  }
}
function loadScene() {
  switching = true;
  shot.classList.toggle("tall", frame === "tall");
  pressed(all("[data-frame]"), "frame", frame);
  pressed(all("[data-color]"), "color", light);
  document.documentElement.style.setProperty(
    "--glow",
    $("[data-color=" + light + "]").style.getPropertyValue("--color"),
  );
  const prefix = "/assets/studio/" + light + (frame === "tall" ? "-v" : "");
  v.pause();
  v.muted = true;
  v.poster = prefix + ".jpg";
  preview(v, prefix + ".mp4", () => {
    v.currentTime = moment;
    switching = false;
    refreshPlay();
  });
  all(".downloadShot").forEach((a) => {
    a.href = "/assets/studio/" + light + ".zip";
    a.download = "Light Wheel - " + versions[light] + ".zip";
  });
  filmstrip();
  updateStudio();
  $("#announce").textContent = versions[light] + " light in " + (frame === "wide" ? "landscape" : "portrait");
}
let refresh;
function tick() {
  if (v.paused) return;
  if (!tracking && !switching && !v.seeking) position(v.currentTime);
  refresh = requestAnimationFrame(tick);
}
v.onplay = () => {
  cancelAnimationFrame(refresh);
  tick();
};
v.onpause = () => cancelAnimationFrame(refresh);
all("[data-color]").forEach(
  (b) =>
    (b.onclick = () => {
      if (light !== b.dataset.color) {
        light = b.dataset.color;
        loadScene();
      }
    }),
);
all("[data-frame]").forEach(
  (b) =>
    (b.onclick = () => {
      if (frame !== b.dataset.frame) {
        frame = b.dataset.frame;
        loadScene();
      }
    }),
);
play.onclick = () => {
  if (!playing && moment > 18.94) {
    v.currentTime = 0;
    position(0);
  }
  playing = !playing;
  refreshPlay();
};
seek.onpointerdown = (e) => {
  tracking = true;
  seek.setPointerCapture(e.pointerId);
  v.pause();
};
seek.oninput = () => {
  position(Number(seek.value) / 30);
  if (!switching) v.currentTime = moment;
};
function release() {
  if (tracking) {
    tracking = false;
    refreshPlay();
  }
}
seek.onpointerup = release;
seek.onpointercancel = release;
seek.onlostpointercapture = release;
new ResizeObserver(filmstrip).observe(bar);
new IntersectionObserver(([event]) => {
  inView = event.isIntersecting;
  refreshPlay();
}).observe(shot);
document.addEventListener("visibilitychange", refreshPlay);
position(moment);
loadScene();
const menu = $(".menu"),
  nav = $("nav");
function navOpen(open) {
  menu.setAttribute("aria-expanded", open);
  nav.classList.toggle("on", open);
  menu.innerHTML = icon(open ? "close" : "menu");
}
menu.onclick = () => navOpen(!nav.classList.contains("on"));
document.addEventListener("click", (e) => {
  if (nav.classList.contains("on") && !e.composedPath().includes(menu)) navOpen(false);
});
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") navOpen(false);
});
for (const panel of all("details")) {
  panel.addEventListener("toggle", () => {
    if (panel.open) {
      for (const o of all("details")) if (o !== panel) o.open = false;
    }
    updateStudio();
  });
}
function show(title, body, css = "") {
  previous = document.activeElement;
  sheet.className = css;
  if (typeof body === "string") inside.innerHTML = body;
  else inside.replaceChildren(body);
  sheet.setAttribute("aria-label", title);
  sheet.showModal();
  sheet.scrollTop = 0;
  refreshPlay();
  $(".exit").focus({ preventScroll: true });
}
sheet.addEventListener("close", () => {
  releasePreview($("video", inside));
  inside.replaceChildren();
  refreshPlay();
  previous?.focus({ preventScroll: true });
});
$(".exit").onclick = () => sheet.close();
sheet.onclick = (e) => {
  if (e.target === sheet) sheet.close();
};
$("#zoomin").onclick = () =>
  show(
    desk.alt,
    '<img class="desk-large" src="' + desk.getAttribute("src") + '" alt="' + desk.alt + '">',
    "zoomed",
  );

function downloads() {
  const content = $("#install").content.cloneNode(true);
  const links = all(".options a", content);
  show("Download Producer", content, "compact");
  // Stable routes work even if metadata is temporarily unavailable.
  fetch("/download/meta.json")
    .then((r) => (r.ok ? r.json() : null))
    .then((data) => {
      if (!data?.platforms || !Object.keys(data.platforms).length) return;
      for (const link of links) {
        const build = data.platforms[link.pathname.split("/").pop()];
        link.hidden = !build;
        if (build?.version) $("span", link).textContent = "v" + build.version;
      }
    })
    .catch(() => {});
}
all("[data-download]").forEach((button) => (button.onclick = downloads));

// Preserve a draft, including its idempotency key, across closing and reopening.
const plan = $("#plan").content.firstElementChild;
const form = $("#inquiry", plan),
  feedback = $("#result", plan);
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
  show("Plan a show", plan, "compact");
}
$("#contact").onclick = planShow;
if (location.hash === "#services-sheet") planShow();
const films = {
  ink: [
    "Hot Wax",
    "Watch the eye become a record and the record become a piano. Download the project to change the cuts, shapes and timing.",
  ],
  depth: [
    "Undertow",
    "Follow a jellyfish through the current. Open the project to edit the bell, trailing strands and particles in separate layers.",
  ],
  mercer: [
    "Mercer Studio",
    "In Producer on Apple silicon, open Library and choose Mercer Studio for the set, or After Hours to run the show. Add your camera and cue each shot on the timeline.",
  ],
};
all("[data-example]").forEach(
  (b) =>
    (b.onclick = () => {
      const key = b.dataset.example,
        [name, copy] = films[key];
      let vf = frame;
      const action =
        key === "mercer"
          ? '<a class="mainbtn" href="/download/macos">Get for Apple silicon ' + icon("download") + "</a>"
          : '<a class="mainbtn" download="' +
            name +
            '.zip" href="/assets/studio/' +
            key +
            '.zip">' +
            icon("download") +
            "Get project</a>";
      show(
        name,
        '<video controls playsinline preload="metadata" aria-label="' +
          name +
          '"></video><div class="info"><h3>' +
          name +
          "</h3><p>" +
          copy +
          '</p><div class="choices"><div class="modes" role="group" aria-label="Preview format"><button aria-label="Landscape preview" data-view="wide">' +
          icon("wide") +
          '</button><button aria-label="Portrait preview" data-view="tall">' +
          icon("tall") +
          "</button></div>" +
          action +
          "</div></div>",
      );
      const screen = $("video", inside);
      let ts = 0,
        resume = true;
      function switchFormat() {
        pressed(all("[data-view]"), "view", vf);
        screen.poster = "/assets/studio/" + key + ".jpg";
        preview(screen, "/assets/studio/" + key + (vf === "tall" ? "-v" : "") + ".mp4", () => {
          screen.currentTime = ts;
          if (resume) screen.play().catch(() => {});
        });
      }
      all("[data-view]").forEach(
        (b) =>
          (b.onclick = () => {
            if (b.dataset.view === vf) return;
            vf = b.dataset.view;
            if (screen.readyState >= 1) {
              ts = screen.currentTime;
              resume = !screen.paused;
            }
            switchFormat();
          }),
      );
      switchFormat();
    }),
);

let hint;
document.addEventListener("click", (e) => {
  if (!e.target.closest("a[download]")) return;
  const target = sheet.open ? $(".info p", inside) : $("#saved");
  target.textContent = "Unzip the project and open the .produceredit file in Producer.";
  if (!sheet.open) {
    clearTimeout(hint);
    hint = setTimeout(() => (target.textContent = ""), 4800);
  }
});

const handle = "attniscurrency";
const showTitle = "Attention Is Currency";
const canonical = "https://producer.dev/" + handle;
const endpoint = "/api/guest-appearances/" + handle;
const audio =
  "https://api.substack.com/feed/podcast/74176475/fd6d8295f52d2eb8205c2d53ed6ae1c8.mp3";
const apple =
  "https://podcasts.apple.com/us/podcast/why-im-starting-a-podcast/id1605600283?i=1000580139001";
const cover = "/assets/attention-is-currency.jpg";
const title = "Attention Is Currency with Kleveland Bishop";
const description =
  "Listen to Attention Is Currency and request a guest appearance with Kleveland Bishop.";
const uuid =
  /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
const escape = (v) =>
  String(v).replace(
    /[&<>"']/g,
    (c) =>
      ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[
        c
      ],
  );

function page(req, heading, content, status = 200, publicShow = false) {
  const headers = {
    "Content-Type": "text/html; charset=utf-8",
    "Cache-Control": "no-store",
    "Referrer-Policy": "no-referrer",
    "X-Content-Type-Options": "nosniff",
    "Content-Security-Policy":
      "default-src 'none'; img-src 'self'; style-src 'self'; font-src 'self'; media-src https://api.substack.com https://substackcdn.com; base-uri 'none'; form-action 'self'; frame-ancestors 'none'",
  };
  if (!publicShow) headers["X-Robots-Tag"] = "noindex, noarchive";
  const meta = publicShow
    ? `<link rel="canonical" href="${canonical}"><meta property="og:url" content="${canonical}"><meta property="og:site_name" content="Producer"><meta property="og:type" content="website"><meta property="og:title" content="${title}"><meta name="description" content="${description}"><meta property="og:description" content="${description}"><meta property="og:image" content="https://producer.dev${cover}"><meta property="og:image:alt" content="Attention Is Currency podcast artwork"><meta name="twitter:card" content="summary_large_image">`
    : "";
  const html = `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>${escape(heading)} · Producer</title>${meta}<link rel="stylesheet" href="/appearance.css"></head><body><header><a href="/"><img src="/chair.png" width="28" height="28" alt="">Producer</a></header><main>${content}</main><footer><a href="/">Producer · Open-source creator studio</a></footer></body></html>`;
  return new Response(req.method === "HEAD" ? null : html, { status, headers });
}

export function showLanding(req, options = {}) {
  const {
    id = crypto.randomUUID(),
    name = "",
    email = "",
    topic = "",
    error = "",
    status = 200,
  } = options;
  return page(
    req,
    title,
    `<section class="intro"><div><h1>${showTitle}</h1><p class="by">Hosted by Kleveland Bishop</p><a class="button" href="#appear">Request a guest appearance</a></div><img class="cover" src="${cover}" width="600" height="600" alt="Attention Is Currency podcast cover"></section>
  <section><h2>Why I’m starting a podcast</h2><p>September 21, 2022 · Audio episode</p><audio controls preload="none" src="${audio}" aria-label="Listen to Why I’m starting a podcast"></audio><a href="${apple}">Listen on Apple Podcasts</a></section>
  <section id="appear"><h2>Be a guest</h2><p>What would you like to talk about? Kleveland reviews each request and follows up by email to arrange a time.</p>
  ${error ? `<p role="alert"><strong>${escape(error)}</strong></p>` : ""}
  <form method="post" action="${endpoint}#appear"><input type="hidden" name="id" value="${escape(id)}"><label>Your name<input autocomplete="name" name="name" maxlength="100" value="${escape(name)}" required></label><label>Email<input type="email" autocomplete="email" name="email" maxlength="254" value="${escape(email)}" required></label><label>What would you bring to the show?<textarea name="topic" maxlength="1500" required>${escape(topic)}</textarea></label><button>Send appearance request</button></form></section>`,
    status,
    !error,
  );
}

function message(req, heading, body, status) {
  return page(
    req,
    heading,
    `<h1>${heading}</h1><p>${body}</p><a href="/${handle}">Back to the show</a>`,
    status,
  );
}

async function readForm(req) {
  const origin = req.headers.get("Origin");
  const sameSiteForm =
    origin === "null" && req.headers.get("Sec-Fetch-Site") === "same-origin";
  if (origin !== new URL(req.url).origin && !sameSiteForm)
    return new Response(null, { status: 403 });
  if (
    req.headers.get("Content-Type")?.split(";")[0] !==
    "application/x-www-form-urlencoded"
  )
    return new Response(null, { status: 415 });
  const length = Number(req.headers.get("Content-Length"));
  if (!(length > 0 && length <= 24576))
    return new Response(null, { status: 413 });
  return new URLSearchParams(await req.text());
}

async function submit(req, env) {
  const form = await readForm(req);
  if (form instanceof Response) return form;
  const value = (k) => (form.get(k) || "").trim();
  const id = value("id"),
    name = value("name"),
    email = value("email"),
    topic = value("topic");
  if (
    !uuid.test(id) ||
    !name ||
    name.length > 100 ||
    !topic ||
    topic.length > 1500 ||
    email.length > 254 ||
    !/^[^\s@<>,;]+@[^\s@<>,;]+\.[^\s@<>,;]+$/.test(email)
  ) {
    return showLanding(req, {
      name,
      email,
      topic,
      id: uuid.test(id) ? id : crypto.randomUUID(),
      error: "Check your name, email and topic, then send your request again.",
      status: 422,
    });
  }
  const retry = () =>
    showLanding(req, {
      name,
      email,
      topic,
      id,
      error: "We couldn’t deliver your request to the host. Please try again.",
      status: 503,
    });
  const db = env.INQUIRIES;
  if (!db || !env.ATTN_GUEST_INBOX || !env.RESEND_API_KEY) return retry();
  const day = new Date().toISOString().slice(0, 10);
  const digest = await crypto.subtle.digest(
    "SHA-256",
    new TextEncoder().encode(
      day + ":" + (req.headers.get("CF-Connecting-IP") || ""),
    ),
  );
  const sender = Array.from(new Uint8Array(digest), (x) =>
    x.toString(16).padStart(2, "0"),
  ).join("");
  const key =
    crypto.randomUUID().replaceAll("-", "") +
    crypto.randomUUID().replaceAll("-", "");
  try {
    await db
      .prepare(
        `INSERT INTO guest_appearances (id,show_handle,name,email,topic,sender_hash,review_key)
      SELECT ?,?,?,?,?,?,? WHERE (SELECT count(*) FROM guest_appearances WHERE sender_hash=? AND created_at>=datetime('now','-1 hour'))<5
      ON CONFLICT(id) DO NOTHING`,
      )
      .bind(id, handle, name, email, topic, sender, key, sender)
      .run();
    const row = await db
      .prepare("SELECT * FROM guest_appearances WHERE id=? AND show_handle=?")
      .bind(id, handle)
      .first();
    if (!row)
      return message(
        req,
        "Try again later",
        "Too many requests have come from this connection recently.",
        429,
      );
    if (row.email !== email || row.name !== name || row.topic !== topic)
      return message(
        req,
        "Start a new request",
        "Open the show page again to send a different request.",
        409,
      );
    if (!row.host_notified) {
      const review = new URL(endpoint + "/review/" + row.review_key, canonical)
        .href;
      const sent = await fetch("https://api.resend.com/emails", {
        method: "POST",
        headers: {
          Authorization: "Bearer " + env.RESEND_API_KEY,
          "Content-Type": "application/json",
          "Idempotency-Key": "guest-appearance/" + id,
        },
        body: JSON.stringify({
          from: "Boomin <connect@boomin.ai>",
          to: [env.ATTN_GUEST_INBOX],
          subject: "Guest request for Attention Is Currency",
          text:
            "You have a guest appearance request for Attention Is Currency. Open your private review link to read the pitch and approve or decline it.\n\n" +
            review,
        }),
        signal: AbortSignal.timeout(12000),
      });
      if (!sent.ok) return retry();
      await db
        .prepare("UPDATE guest_appearances SET host_notified=1 WHERE id=?")
        .bind(id)
        .run();
    }
    return Response.redirect(
      new URL(endpoint + "/received", req.url).href,
      303,
    );
  } catch {
    return retry();
  }
}

async function review(req, env, key) {
  const db = env.INQUIRIES;
  if (!db)
    return message(
      req,
      "Try again later",
      "The guest inbox is temporarily unavailable.",
      503,
    );
  const row = await db
    .prepare(
      "SELECT name,email,topic,decision FROM guest_appearances WHERE review_key=? AND show_handle=?",
    )
    .bind(key, handle)
    .first();
  if (!row)
    return message(
      req,
      "Request unavailable",
      "Check the private link in your email.",
      404,
    );
  if (req.method === "POST") {
    const form = await readForm(req);
    if (form instanceof Response) return form;
    const decision = form.get("decision");
    if (!["approved", "declined"].includes(decision))
      return new Response(null, { status: 422 });
    const changed = await db
      .prepare(
        "UPDATE guest_appearances SET decision=? WHERE review_key=? AND show_handle=? AND decision IN ('pending',?)",
      )
      .bind(decision, key, handle, decision)
      .run();
    if (!changed.meta.changes)
      return message(
        req,
        "Decision already recorded",
        "Reopen the private review link to see the current decision.",
        409,
      );
    return Response.redirect(req.url, 303);
  }
  const controls =
    row.decision === "pending"
      ? `<form class="review-actions" method="post"><button name="decision" value="approved">Approve</button><button class="secondary" name="decision" value="declined">Decline</button></form>`
      : `<p><strong>${row.decision === "approved" ? "Approved" : "Declined"}</strong></p>`;
  return page(
    req,
    "Guest appearance request",
    `<p>${showTitle}</p><h1>Guest request</h1><h2>${escape(row.name)}</h2><p class="topic">${escape(row.topic)}</p>${controls}<p><a href="mailto:${escape(encodeURIComponent(row.email))}">Email ${escape(row.name)}</a> to follow up.</p>`,
  );
}

export async function guestAppearanceRoute(req, env, path) {
  if (path !== endpoint && !path.startsWith(endpoint + "/")) return null;
  if (path === endpoint)
    return req.method === "POST"
      ? submit(req, env)
      : new Response(null, { status: 405, headers: { Allow: "POST" } });
  if (path === endpoint + "/received" && ["GET", "HEAD"].includes(req.method))
    return message(
      req,
      "Request sent",
      "Kleveland will review your guest pitch. If it’s a fit, he’ll email you to arrange a time.",
      200,
    );
  const key = path.slice((endpoint + "/review/").length);
  if (path.startsWith(endpoint + "/review/") && /^[0-9a-f]{64}$/.test(key)) {
    if (!["GET", "HEAD", "POST"].includes(req.method))
      return new Response(null, {
        status: 405,
        headers: { Allow: "GET, HEAD, POST" },
      });
    return review(req, env, key);
  }
  return message(req, "Page unavailable", "Check the link and try again.", 404);
}

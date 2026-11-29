const handle = "attniscurrency";
const showTitle = "Attention Is Currency";
const canonical = "https://producer.dev/" + handle;
const endpoint = "https://api.boomin.ai/v1/connect/show-appearances/" + handle;
const audio =
  "https://api.substack.com/feed/podcast/74176475/fd6d8295f52d2eb8205c2d53ed6ae1c8.mp3";
const apple =
  "https://podcasts.apple.com/us/podcast/why-im-starting-a-podcast/id1605600283?i=1000580139001";
const cover = "/assets/attention-is-currency.jpg";
const title = "Attention Is Currency with Kleveland Bishop";
const description =
  "Listen to Attention Is Currency and request a guest appearance with Kleveland Bishop.";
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
    "Referrer-Policy": "strict-origin",
    "X-Content-Type-Options": "nosniff",
    "Content-Security-Policy":
      "default-src 'none'; img-src 'self'; style-src 'self'; font-src 'self'; media-src https://api.substack.com https://substackcdn.com; base-uri 'none'; form-action https://api.boomin.ai https://producer.dev https://boomin.ai; frame-ancestors 'none'",
  };
  if (!publicShow) headers["X-Robots-Tag"] = "noindex, noarchive";
  const meta = publicShow
    ? `<link rel="canonical" href="${canonical}"><meta property="og:url" content="${canonical}"><meta property="og:site_name" content="Producer"><meta property="og:type" content="website"><meta property="og:title" content="${title}"><meta name="description" content="${description}"><meta property="og:description" content="${description}"><meta property="og:image" content="https://producer.dev${cover}"><meta property="og:image:alt" content="Attention Is Currency podcast artwork"><meta name="twitter:card" content="summary_large_image">`
    : "";
  const html = `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>${escape(heading)} · Producer</title>${meta}<link rel="stylesheet" href="/appearance.css"></head><body><header><a href="/"><img src="/chair.png" width="28" height="28" alt="">Producer</a></header><main>${content}</main><footer><a href="/">Producer · Open-source creator studio</a></footer></body></html>`;
  return new Response(req.method === "HEAD" ? null : html, { status, headers });
}

export function showLanding(req) {
  if (new URL(req.url).searchParams.get("request") === "received") {
    return page(req, "Request sent", '<h1>Request sent</h1><p>Kleveland will review your pitch. If it’s a fit, he’ll email you to arrange a time.</p><a href="/attniscurrency">Back to the show</a>');
  }
  const id = crypto.randomUUID();
  return page(
    req,
    title,
    `<section class="intro"><div><h1>${showTitle}</h1><p class="by">Hosted by Kleveland Bishop</p><a class="button" href="#appear">Request a guest appearance</a></div><img class="cover" src="${cover}" width="600" height="600" alt="Attention Is Currency podcast cover"></section>
  <section><h2>Why I’m starting a podcast</h2><p>September 21, 2022 · Audio episode</p><audio controls preload="none" src="${audio}" aria-label="Listen to Why I’m starting a podcast"></audio><a href="${apple}">Listen on Apple Podcasts</a></section>
  <section id="appear"><h2>Be a guest</h2><p>What would you like to talk about? Kleveland reviews each request and follows up by email to arrange a time.</p>
  <form method="post" action="${endpoint}"><input type="hidden" name="id" value="${escape(id)}"><label>Your name<input autocomplete="name" name="name" maxlength="100" required></label><label>Email<input type="email" autocomplete="email" name="email" maxlength="254" required></label><label>What would you bring to the show?<textarea name="topic" maxlength="1500" required></textarea></label><button>Send appearance request</button></form></section>`,
    200,
    true,
  );
}

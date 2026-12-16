// Read this creator's rendered grid before asking TikTok to reveal the next rows.
(() => {
  const handle = __REVIEW_HANDLE__;
  if (location.origin !== "https://www.tiktok.com" ||
      location.pathname.replace(/\/$/, "").toLowerCase() !== "/@" + handle) return null;
  const list = document.querySelector('[data-e2e="user-post-item-list"]');
  const cards = [...(list || document).querySelectorAll('[data-e2e="user-post-item"]')];
  const posts = [];
  let last;
  for (const card of cards) {
    const a = card.querySelector('a[href*="/video/"], a[href*="/photo/"]');
    if (!a) continue;
    const path = new URL(a.href);
    const match = /^\/@([^/]+)\/(?:video|photo)\/(\d+)$/.exec(path.pathname);
    if (path.origin !== location.origin || !match || match[1].toLowerCase() !== handle) continue;
    const image = card.querySelector("img");
    const views = card.querySelector('[data-e2e="video-views"]')?.textContent?.replace(/,/g, "").trim();
    const number = /^(\d+(?:\.\d+)?)([KMB]?)$/i.exec(views || "");
    posts.push({id: match[2], caption: image?.alt || "", cover: image?.currentSrc || image?.src,
      views: number ? Math.round(Number(number[1]) * ({K:1e3,M:1e6,B:1e9}[number[2].toUpperCase()] || 1)) : null});
    last = card;
  }
  if (last) last.scrollIntoView({block:"end",behavior:"instant"});
  for (let p = last?.parentElement; p; p = p.parentElement) {
    if (p.scrollHeight > p.clientHeight && /auto|scroll/.test(getComputedStyle(p).overflowY)) {
      p.scrollBy(0,p.clientHeight); break;
    }
  }
  window.scrollBy(0,innerHeight);
  return {posts, title:document.querySelector('[data-e2e="user-subtitle"]')?.textContent};
})()

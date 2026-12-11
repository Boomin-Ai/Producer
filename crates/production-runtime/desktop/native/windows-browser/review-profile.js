// Read this creator's rendered grid before asking TikTok to reveal the next rows.
(() => {
  const handle = __REVIEW_HANDLE__;
  if (location.origin !== "https://www.tiktok.com" ||
      location.pathname.replace(/\/$/, "").toLowerCase() !== "/@" + handle) return null;
  const list = document.querySelector('[data-e2e="user-post-item-list"]');
  const cards = [...(list || document).querySelectorAll('[data-e2e="user-post-item"]')];
  const posts = [];
  let last;
  for (const card of cards.slice(-240)) {
    const a = card.querySelector('a[href*="/video/"], a[href*="/photo/"]');
    if (!a) continue;
    const path = new URL(a.href);
    const match = /^\/@([^/]+)\/(?:video|photo)\/(\d+)$/.exec(path.pathname);
    if (path.origin !== location.origin || !match || match[1].toLowerCase() !== handle) continue;
    const image = card.querySelector("img");
    const views = card.querySelector('[data-e2e="video-views"]')?.textContent?.replace(/,/g, "").trim();
    const number = /^(\d+(?:\.\d+)?)([KMB]?)$/i.exec(views || "");
    posts.push({id: match[2], caption: (image?.alt || "").slice(0,160), cover: (image?.currentSrc || image?.src || "").slice(0,4096),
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
  const read = key => document.querySelector('[data-e2e="' + key + '"]')?.textContent?.trim();
  const number = value => {
    const m = /^(\d+(?:\.\d+)?)([KMB]?)$/i.exec((value || "").replace(/,/g, ""));
    return m ? Math.round(Number(m[1]) * ({K:1e3,M:1e6,B:1e9}[m[2].toUpperCase()] || 1)) : null;
  };
  return {posts, name:read("user-subtitle")?.slice(0,52), followers:number(read("followers-count")),
    following:number(read("following-count")), likes:number(read("likes-count"))};
})()

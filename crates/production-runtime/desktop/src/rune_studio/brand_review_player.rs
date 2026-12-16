use super::{PlayingPost, Post, Studio, Target, ReviewAction};
use producer_production_contract::{Content, Layout, Node, Paint};
use serde_json::{json, Value};
use std::ffi::{c_char, CString};

extern "C" {
    fn nr_review_page(posts: *const c_char);
    fn nr_review_close();
    fn nr_review_toggle_pause();
    fn nr_review_paused() -> bool;
    fn nr_review_failed() -> bool;
    fn nr_review_open(post: *const c_char) -> bool;
}

pub(super) fn media_url(value: &Value) -> Option<String> {
    let url = reqwest::Url::parse(value.as_str()?).ok()?;
    let host = url.host_str()?;
    (url.scheme() == "https" && url.username().is_empty() && url.password().is_none()
        && [".tiktokcdn-us.com", ".tiktokcdn.com", ".tiktok.com"].iter().any(|suffix| host.ends_with(suffix)))
        .then(|| url.to_string())
}

fn player_post(post: &Post, owner: &str) -> Value {
    json!({"id":post.id, "title":format!("@{owner} · {}",post.caption),
        "stats":super::post_card::engagement(post).map(super::metric),
        "url":post.play_url.clone().or_else(|| post.media.play_url()).unwrap_or_default()})
}

#[cfg(windows)]
use crate::aic_layout::win;
fn open(s: &mut Studio, data: Value) {
    let Some(id) = data["id"].as_str() else { return };
    if s.brand_review.playing_post.as_ref().is_some_and(|post| post.id == id)
        && crate::aic_layout::review_playing()
    {
        close(s);
        return;
    }
    let Some(g) = visible_grid(s) else {
        s.brand_review.status = "Show the post grid on program to play a video.".into();
        return;
    };
    if !super::review_action(g.set_id, g.set, ReviewAction::PlayPost) { return; }
    let (set, layout) = (g.set_id.to_owned(), g.layout_id.to_owned());
    let pair = g.pair.clone();
    let context = (g.owner.to_owned(), g.page);
    #[cfg(windows)]
    let opened=media_url(&data["url"]).is_some_and(|url|win::open(url));
    #[cfg(not(windows))]
    let opened=unsafe {nr_review_open(CString::new(data.to_string()).unwrap().as_ptr())};
    if !opened {
        s.brand_review.status = "Video unavailable. Pull the latest posts to refresh its link.".into();
    } else {
        crate::aic_layout::select_review_target(Some((set.clone(), pair)));
        s.brand_review.playing_post = Some(PlayingPost { set, layout, grid: context, id: id.to_owned() });
        s.brand_review.status = "Playing on program.".into();
    }
}

pub(super) fn paused() -> bool { #[cfg(windows)] {win::paused()} #[cfg(not(windows))] unsafe { nr_review_paused() } }

pub(super) fn toggle_pause(_: &mut Studio) { #[cfg(not(windows))] unsafe { nr_review_toggle_pause() } #[cfg(windows)] win::toggle(); }

pub(super) fn close(s: &mut Studio) {
    crate::aic_layout::select_review_target(None);
    #[cfg(windows)] win::close();
    #[cfg(not(windows))] unsafe { nr_review_close(); }
    s.brand_review.playing_post = None;
    s.brand_review.status.clear();
}

pub(super) fn open_post(s: &mut Studio, target: &Target, index: usize) {
    let Some(visible) = visible_grid(s) else { return };
    if visible.set_id != target.set || !target.layouts.iter().any(|id| id == visible.layout_id) { return; }
    let Some(profile) = s.brand_review.loaded.as_ref() else { return };
    if !profile.handle.eq_ignore_ascii_case(visible.owner) {
        s.brand_review.status = "Show the loaded profile’s grid on program first.".into();
        return;
    }
    if let Some(post) = profile.posts.get(index) {
        open(s, player_post(post, &profile.handle));
    }
}

struct Grid<'a> {
    set_id: &'a str,
    set: &'a producer_production_contract::Set,
    layout_id: &'a str,
    pair: &'a crate::model::SetLayoutPair,
    layout: &'a Layout,
    overlay: &'a Node,
    owner: &'a str,
    page: usize,
}

// Read identity and geometry from the grid actually shown, independently of
// which handle is being edited in Layout controls.
fn grid(s: &Studio, portrait: bool) -> Option<Grid<'_>> {
    let live = s.live.as_ref()?;
    let snap = &live.snapshot;
    if snap.previewing || live.reviewing.load(std::sync::atomic::Ordering::Acquire) { return None; }
    let p = &snap.project;
    let set_id = program_set(snap)?;
    let pair = snap.program_layout.as_ref().or(p.mounted_layout.as_ref())?;
    let layout_id = if portrait { &pair.vertical } else { &pair.landscape };
    let set = p.production.sets.get(set_id)?;
    super::review_placement(set_id, set, layout_id)?;
    let layout = set.layouts.get(layout_id)?;
    let overlay = layout.root.children.iter().find(|n| super::review_grid(n))?;
    let text = |id| match &overlay.children.iter().find(|n| n.id == id)?.content {
        Content::Text { value, .. } => Some(value.as_str()), _ => None,
    };
    let owner = text("review-grid-owner")?.strip_prefix('@')?;
    let start = text("review-grid-range")?.strip_prefix("POSTS ")?.split('–').next()?.parse::<usize>().ok()?;
    Some(Grid { set_id, set, pair, layout_id, layout, overlay, owner, page: start.checked_sub(1)? / 6 })
}

fn program_set(snap: &crate::engine::Snapshot) -> Option<&str> {
    match snap.program_kind.as_str() {
        "show" => snap.project.production.shows.get(&snap.program_segment.as_ref()?.0).map(|show| show.set.as_str()),
        "set" => snap.project.mounted_set.as_deref(),
        _ => None,
    }
}

fn visible_grid(s: &Studio) -> Option<Grid<'_>> {
    grid(s, true).or_else(|| grid(s, false))
}

fn tile_id<'a>(tile: &'a Node, profile: Option<&'a super::Profile>) -> Option<&'a str> {
    let suffix = tile.id.strip_prefix("review-grid-cover-")?;
    if let Some((_, id)) = suffix.split_once('-') {
        return id.parse::<u64>().ok().map(|_| id);
    }
    // Pre-existing grids have positional IDs. Match their actual cover to the
    // cached post so a new upload can't shift a click onto the wrong video.
    let Paint::Image { asset, .. } = tile.style.as_ref()?.fill.as_ref()? else { return None };
    profile?.posts.iter().find(|p| p.media.cover_asset() == Some(asset.as_str())).map(|p| p.id.as_str())
}

pub(in super::super) fn sync_grid(s: &mut Studio) -> bool {
    let now = std::time::Instant::now();
    if s.brand_review.last_grid_check.is_some_and(|last| now.duration_since(last).as_millis() < 200) {
        return false;
    }
    s.brand_review.last_grid_check = Some(now);
    let selected = s.live.as_ref().and_then(|live| super::super::editor::selection(s, &live.snapshot.project)).map(|(id, _)| id);
    let changed_set = selected != s.brand_review.editor_set;
    if changed_set {
        s.brand_review.editor_set = selected;
        s.brand_review.handle.replace_text(String::new());
        s.brand_review.loaded = None;
        s.brand_review.fetch = None;
        s.brand_review.collector = None;
        s.brand_review.first_grid = None;
        s.brand_review.collection_note.clear();
        s.brand_review.status.clear();
        s.brand_review.grid_page = 0;
        s.brand_review.restored = false;
    }
    if s.brand_review.first_grid.is_some() && s.brand_review.fetch.is_none()
        && s.brand_review.loaded.as_ref().is_some_and(|p| !p.posts.is_empty()) {
        if let Some(target) = s.brand_review.first_grid.take() {
            let current = s.live.as_ref().and_then(|live| {
                let snap = &live.snapshot;
                let id = program_set(snap)?;
                let set = snap.project.production.sets.get(id)?;
                Target::for_pair(id, set, snap.program_layout.as_ref().or(snap.project.mounted_layout.as_ref())?)
            });
            if current.as_ref() == Some(&target) { super::show_grid(s, &target, 0); }
        }
    }
    let current_grid = visible_grid(s);
    let editing_program = current_grid.as_ref().is_some_and(|g| s.brand_review.editor_set.as_deref() == Some(g.set_id));
    let visible = current_grid.as_ref().map(|g| (g.owner.to_owned(), g.page));
    let finished = s.brand_review.playing_post.as_ref().is_some_and(|post|
        current_grid.as_ref().is_none_or(|g| g.set_id != post.set || g.layout_id != post.layout)
        || Some(&post.grid) != visible.as_ref() || !crate::aic_layout::review_playing());
    if finished {
        #[cfg(windows)] let failed = win::failed();
        #[cfg(not(windows))] let failed = unsafe { nr_review_failed() };
        close(s);
        if failed { s.brand_review.status = "Video unavailable. Pull the latest posts to refresh its link.".into(); }
    }
    if let Some((owner, page)) = &visible {
        if editing_program && !s.brand_review.restored && s.brand_review.handle.text.is_empty() {
            s.brand_review.handle.replace_text(owner.clone());
            s.brand_review.fetch();
            s.brand_review.grid_page = *page;
        }
    }
    let cached = visible.as_ref().and_then(|(owner, page)| {
        let (updated, profile) = s.brand_review.cache.get(owner)?;
        Some(((owner.clone(), *page, *updated), profile))
    });
    if let Some((key, profile)) = &cached {
        if s.brand_review.prefetched.as_ref() != Some(key) {
            let profile = (*profile).clone();
            let page = key.1;
            std::thread::spawn(move || {
                if let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() {
                    rt.block_on(super::post_card::warm(&profile, page));
                }
            });
            s.brand_review.prefetched = Some(key.clone());
        }
    }
    let profile = cached.map(|(_, p)| p);
    let mut entries = Vec::new();
    if let (Some(profile), Some(g)) = (profile, visible_grid(s)) {
        for tile in &g.overlay.children {
            if let Some(id) = tile_id(tile, Some(profile)) {
                if let Some(post) = profile.posts.iter().find(|p| p.id == id) {
                    entries.push(player_post(post, &profile.handle));
                }
            }
        }
    }
    let json = serde_json::to_string(&entries).unwrap();
    if s.brand_review.warm_page.as_ref() != Some(&json) {
        let c = CString::new(json.as_str()).unwrap();
        #[cfg(not(windows))] unsafe { nr_review_page(c.as_ptr()) };
        s.brand_review.warm_page = Some(json);
    }
    finished || changed_set
}

pub(in super::super) fn monitor_tiles(s: &Studio, mut monitor: super::El, portrait: bool, width: f32, height: f32) -> super::El {
    let Some(g) = grid(s, portrait) else { return monitor };
    if !super::review_action(g.set_id, g.set, ReviewAction::PlayPost) { return monitor; }
    let Some(panel) = g.overlay.frame else { return monitor };
    let p = &s.live.as_ref().unwrap().snapshot.project;
    let canvas = &p.canvas;
    let transform = canvas.transform(g.set, g.layout);
    let target = if portrait { canvas.vertical } else { canvas.landscape };
    let sx = width / target.width as f32;
    let sy = height / target.height as f32;
    if s.brand_review.playing_post.is_some() {
        let id = g.layout_id;
        if let Some(f) = crate::aic_layout::review_panel_for(p, g.set_id, id) {
            return monitor.role("group").child(rune::el().key(format!("review-dismiss-{id}"))
                .role("button").label("Back to grid").focusable(true)
                .absolute(f.x as f32*sx, f.y as f32*sy).size(f.width as f32*sx, f.height as f32*sy)
                .on_press(close));
        }
        return monitor;
    }
    let profile = s.brand_review.cache.get(g.owner).map(|(_, p)| p);
    for tile in &g.overlay.children {
        let Some(id) = tile_id(tile, profile) else { continue };
        let Some(mut f) = tile.frame else { continue };
        if let Some(index) = tile.id.strip_prefix("review-grid-cover-").and_then(|s| s.split('-').next()) {
            let footer = format!("review-grid-actions-{index}");
            if let Some(last) = g.overlay.children.iter().find(|n| n.id == footer).and_then(|n| n.frame) {
                f.height = f.height.max(last.y + last.height - f.y);
            }
        }
        f.x += panel.x;
        f.y += panel.y;
        let f = transform.rect(f);
        let data = profile.and_then(|p| p.posts.iter().find(|post| post.id == id))
            .map(|post| player_post(post, g.owner))
            .unwrap_or_else(|| json!({"id":id,"title":format!("@{}",g.owner),"url":""}));
        monitor = monitor.role("group").child(rune::el().key(format!("review-play-{}-{id}", g.layout.width))
            .role("button").label(format!("Play {}", data["title"].as_str().unwrap_or("TikTok post")))
            .absolute(f.x as f32*sx, f.y as f32*sy).size(f.width as f32*sx, f.height as f32*sy)
            .focusable(true).on_press(move |s: &mut Studio| open(s, data.clone())));
    }
    monitor
}

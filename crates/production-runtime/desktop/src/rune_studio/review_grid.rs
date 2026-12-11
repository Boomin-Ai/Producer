//! Public creator data and authored grid graphics for the Windows studio.
use super::{button, col, field, row, title, El, Studio, TextEdit, MINT, MUTED, TEXT};
use anyhow::{ensure, Context, Result};
use producer_production_contract::{capability::ReviewAction, Node, Set};
use serde_json::Value;
use std::{collections::BTreeSet, sync::{mpsc, Arc}, time::Duration};

#[path = "review_grid_post.rs"]
mod post_card;
#[cfg(windows)]
#[path = "review_grid_collector.rs"]
mod collector;
#[cfg(windows)]
#[path = "review_grid_media.rs"]
mod media;
#[cfg(windows)]
#[path = "review_grid_player.rs"]
mod player;
#[cfg(windows)]
pub(super) use player::{monitor_tiles, sync_player, ReviewMonitor};

const REVIEW_GRID: &str = "tiktok-review-grid";

#[derive(Clone)]
pub(super) struct Target {
    set: String,
    layouts: Vec<String>,
}

impl Target {
    pub(super) fn for_pair(id: &str, set: &Set, pair: &crate::model::SetLayoutPair) -> Option<Self> {
        let config = set.tiktok_review.as_ref()?;
        let layouts: Vec<_> = pair.ids().into_iter().filter(|id| config.layouts.contains_key(*id)).map(str::to_owned).collect();
        (!layouts.is_empty()).then(|| Self {set: id.into(), layouts})
    }
}

#[derive(Default)]
pub(super) struct Review {
    handle: TextEdit,
    #[cfg(windows)]
    requested_handle: String,
    loaded: Option<Profile>,
    fetch: Option<mpsc::Receiver<Result<Profile>>>,
    update: Option<mpsc::Receiver<Result<usize>>>,
    grid_page: usize,
    status: String,
    #[cfg(windows)]
    collector: Option<collector::Collector>,
    #[cfg(windows)]
    collection_note: String,
}

#[derive(Clone, Default)]
struct Profile {
    handle: String,
    name: String,
    followers: Option<u64>,
    following: Option<u64>,
    likes: Option<u64>,
    video_count: Option<u64>,
    posts: Vec<Post>,
}

#[derive(Clone)]
struct Post {
    id: String,
    #[cfg(windows)]
    play_url: Option<String>,
    #[cfg(windows)]
    caption: String,
    cover: Option<String>,
    views: Option<u64>,
    likes: Option<u64>,
    comments: Option<u64>,
    shares: Option<u64>,
    published_at: Option<u64>,
    media: Arc<post_card::PostCache>,
}

fn handle(value: &str) -> Result<String> {
    let value = value.trim().trim_start_matches('@');
    ensure!(!value.is_empty() && value.len() <= 24
        && value.bytes().all(|c| c.is_ascii_alphanumeric() || b"._".contains(&c))
        && !value.ends_with('.'), "Enter a valid TikTok handle.");
    Ok(value.to_ascii_lowercase())
}

fn count(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

fn clean(value: &Value, max: usize) -> String {
    value.as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>()
        .join(" ").chars().take(max).collect()
}

fn script_data(html: &str, id: &str) -> Result<Value> {
    let (_, tag) = html.split_once(&format!("id=\"{id}\""))
        .context("TikTok did not return a public creator profile.")?;
    let (_, rest) = tag.split_once('>').context("TikTok profile markup changed.")?;
    let (body, _) = rest.split_once("</script>").context("TikTok profile markup changed.")?;
    serde_json::from_str(body).context("TikTok profile data changed.")
}

async fn load(handle: String) -> Result<Profile> {
    let client = reqwest::Client::builder().timeout(Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::none()).build()?;
    let html = read_page(&client, &format!("https://www.tiktok.com/embed/@{handle}")).await?;
    let mut profile = parse_profile(&html, &handle)?;
    if profile.video_count.is_none() {
        profile.video_count = public_video_count(&client, &handle).await.ok().flatten();
    }
    Ok(profile)
}

async fn read_page(client: &reqwest::Client, url: &str) -> Result<String> {
    let mut response = client.get(url).send().await.context("Could not reach TikTok.")?.error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(bytes.len() + chunk.len() <= 4 * 1024 * 1024, "TikTok page exceeds the import limit.");
        bytes.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8(bytes)?)
}

fn parse_profile(html: &str, handle: &str) -> Result<Profile> {
    let state = script_data(&html, "__FRONTITY_CONNECT_STATE__")?;
    let key = format!("/embed/@{handle}");
    let entry = &state["source"]["data"][&key];
    let user = &entry["userInfo"];
    let name = user["uniqueId"].as_str().filter(|name| name.eq_ignore_ascii_case(&handle))
        .context("TikTok did not find that public profile.")?;
    ensure!(user["privateAccount"] != true, "This TikTok profile is private.");
    let mut seen = BTreeSet::new();
    let items = entry["videoList"].as_array().context("TikTok did not return a public post list.")?;
    let mut posts: Vec<_> = items.iter().filter_map(|item| {
        let id = item["id"].as_str()?;
        id.parse::<u64>().ok()?;
        if item["privateItem"] == true || !seen.insert(id.to_string()) { return None; }
        Some(Post { id: id.into(),
            #[cfg(windows)] play_url: item["playAddr"].as_str().map(str::to_owned),
            #[cfg(windows)] caption: clean(&item["desc"], 96),
            cover: item["coverUrl"].as_str().map(str::to_owned), views: count(&item["playCount"]),
            likes: None, comments: None, shares: None,
            published_at: count(&item["createTime"]).filter(|time| *time > 0),
            media: Arc::default() })
    }).collect();
    // The embed mixes old pinned posts into its recent selection.
    posts.sort_by(|a, b| b.id.len().cmp(&a.id.len()).then_with(|| b.id.cmp(&a.id)));

    posts.truncate(20);
    Ok(Profile { handle: name.into(), name: clean(&user["nickname"], 52),
        followers: count(&user["followerCount"]),
        following: count(&user["followingCount"]), likes: count(&user["heartCount"]),
        video_count: count(&user["videoCount"]), posts })
}

async fn public_video_count(client: &reqwest::Client, handle: &str) -> Result<Option<u64>> {
    let html = read_page(client, &format!("https://www.tiktok.com/@{handle}")).await?;
    let page = script_data(&html, "__UNIVERSAL_DATA_FOR_REHYDRATION__")?;
    let info = &page["__DEFAULT_SCOPE__"]["webapp.user-detail"]["userInfo"];
    ensure!(info["user"]["uniqueId"].as_str().is_some_and(|name| name.eq_ignore_ascii_case(handle)),
        "TikTok returned a different profile.");
    Ok(count(&info["stats"]["videoCount"]))
}

fn metric(value: Option<u64>) -> String {
    value.map(|n| {
        if n >= 1_000_000 { format!("{:.1}M", n as f64 / 1_000_000.) }
        else if n >= 10_000 { format!("{:.1}K", n as f64 / 1_000.) }
        else { n.to_string() }
    }).unwrap_or_else(|| "—".into())
}

fn stats(profile: &Profile) -> String {
    format!("{} followers   ·   {} following   ·   {} likes   ·   {} posts",
        metric(profile.followers), metric(profile.following), metric(profile.likes), metric(profile.video_count))
}


fn job<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> mpsc::Receiver<Result<T>> {
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || { let _ = send.send(f()); });
    receive
}

fn finished<T>(slot: &mut Option<mpsc::Receiver<Result<T>>>) -> Option<Result<T>> {
    let value = match slot.as_ref()?.try_recv() {
        Ok(value) => value,
        Err(mpsc::TryRecvError::Empty) => return None,
        Err(mpsc::TryRecvError::Disconnected) => Err(anyhow::anyhow!("Review worker stopped.")),
    };
    *slot = None;
    Some(value)
}

impl Review {
    fn fetch(&mut self) {
        let handle = match handle(&self.handle.text) {
            Ok(handle) => handle,
            Err(error) => { self.status = error.to_string(); return; }
        };
        self.status = format!("Loading @{handle}…");
        self.loaded = None;
        #[cfg(windows)]
        {
            self.requested_handle = handle.clone();
            self.collector = None;
            self.collection_note.clear();
        }
        self.grid_page = 0;
        self.fetch = Some(job(move || {
            tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(load(handle))
        }));
    }

    pub(super) fn poll(&mut self) -> bool {
        if let Some(result) = finished(&mut self.fetch) {
            match result {
                Ok(profile) => {
                    self.status = format!("{} posts from public embed", profile.posts.len());
                    self.loaded = Some(profile);
                }
                Err(error) => {
                    self.status = error.to_string();
                    #[cfg(windows)]
                    {
                        let handle = self.requested_handle.clone();
                        self.loaded = Some(Profile {name:handle.clone(), handle,..Default::default()});
                    }
                }
            }
            #[cfg(windows)]
            if let Some(profile) = &self.loaded {
                match collector::Collector::start(profile) {
                    Ok(collector) => {
                        self.status.clear();
                        self.collector = Some(collector);
                        self.collection_note = "Loading more public posts…".into();
                    }
                    Err(_) => self.collection_note = "Public profile browser unavailable".into(),
                }
            }
            return true;
        }
        if let Some(result) = finished(&mut self.update) {
            match result {
                Ok(page) => { self.grid_page = page; self.status.clear(); }
                Err(error) => self.status = error.to_string(),
            }
            return true;
        }
        #[cfg(windows)]
        if let (Some(collector),Some(profile)) = (&mut self.collector,&mut self.loaded) {
            let (changed,end) = collector.poll(profile);
            if let Some(note) = end {
                self.collector = None;
                self.collection_note = note.into();
                return true;
            }
            if changed { return true; }
        }
        false
    }
}

fn replace_overlay(children: &mut Vec<Node>, overlay: Option<Node>) {
    let position = children.iter().position(crate::review_layers::generated_grid);
    children.retain(|node| !crate::review_layers::generated_grid(node));
    if let Some(node) = overlay {
        let insert = position.or_else(|| children.iter()
            .position(|node| matches!(node.id.as_str(), "aic-brand-review-title" | "show-cues")))
            .unwrap_or(children.len());
        children.insert(insert, node);
    }
}

fn show(s: &mut Studio, target: &Target, page: usize) {
    let Some(live) = &s.live else { return };
    let Some(review) = s.review_grids.get_mut(&target.set) else { return };
    let Some(profile) = review.loaded.clone() else { return };
    let offset = page.saturating_mul(6);
    if offset >= profile.posts.len() || review.update.is_some() { return; }
    let room = live.handle.clone();
    let target = target.clone();
    review.status = "Loading post grid…".into();
    review.update = Some(job(move || {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        runtime.block_on(post_card::grid(&room, &target, &profile, offset))?;
        Ok(page)
    }));
}

fn clear(s: &mut Studio, target: &Target) {
    let Some(live) = &s.live else { return };
    let Some(before) = live.snapshot.project.production.sets.get(&target.set) else { return };
    let Some(config) = &before.tiktok_review else { return };
    if !config.actions.contains(&ReviewAction::ClearGrid) { return; }
    let mut draft = before.clone();
    for id in &target.layouts {
        if let Some(layout) = draft.layouts.get_mut(id) { replace_overlay(&mut layout.root.children, None); }
    }
    let cmd = super::RoomCommand::SetEditSave {id:target.set.clone(), expected:before.clone(), draft, layout:None};
    let room = live.handle.clone();
    let review = s.review_grids.entry(target.set.clone()).or_default();
    review.status = "Clearing graphic…".into();
    review.update = Some(job(move || {
        let reply = room.request(cmd)?;
        ensure!(reply["ok"] == true, "{}", reply["error"].as_str().unwrap_or("Could not clear graphic."));
        Ok(0)
    }));
}

pub(super) fn controls(s: &Studio, set: &Set, target: Target) -> El {
    let mut panel = col().gap(5.).w_full().min_w(0.);
    let Some(config) = set.tiktok_review.as_ref() else { return panel };
    let empty = Review::default();
    let review = s.review_grids.get(&target.set).unwrap_or(&empty);
    let busy = review.update.is_some() || review.fetch.is_some();
    if config.actions.contains(&ReviewAction::LoadProfile) {
        let edit = target.set.clone();
        let fetch = edit.clone();
        panel = panel.child(title("TikTok profile", 12., 650., TEXT))
            .child(field("TikTok handle", &review.handle, move |s| &mut s.review_grids.entry(edit.clone()).or_default().handle))
            .child(button("review-fetch", "Load profile posts", false, move |s| {
                #[cfg(windows)]
                for (key,review) in &mut s.review_grids {
                    if key != &fetch && review.collector.take().is_some() { review.collection_note = "Collection stopped".into(); }
                }
                s.review_grids.entry(fetch.clone()).or_default().fetch();
            }).disabled(busy));
    }
    if let Some(profile) = &review.loaded {
        #[cfg(windows)]
        if !review.collection_note.is_empty() {
            panel = panel.child(title(format!("{} posts · {}",profile.posts.len(),review.collection_note),10.,550.,MUTED));
        }
        panel = panel.child(title(format!("{}  ·  @{}", profile.name, profile.handle), 12., 650., TEXT))
            .child(title(stats(profile), 10., 550., MUTED));
        if config.actions.contains(&ReviewAction::PageGrid) && !profile.posts.is_empty() {
            let (previous, grid, next) = (target.clone(), target.clone(), target.clone());
            let page = review.grid_page;
            panel = panel.child(row().gap(4.)
                .child(button("review-previous", "‹", false, move |s| show(s,&previous,page.saturating_sub(1))).disabled(busy || page == 0))
                .child(button("review-show", "Show post grid", false, move |s| show(s,&grid,page)).disabled(busy).grow(1.))
                .child(button("review-next", "›", false, move |s| show(s,&next,page+1)).disabled(busy || (page+1)*6 >= profile.posts.len())));
        }
    }
    #[cfg(windows)]
    if config.actions.contains(&ReviewAction::PlayPost) {
        panel = player::controls(s,panel,&target);
    }
    if config.actions.contains(&ReviewAction::ClearGrid) && target.layouts.iter().filter_map(|id| set.layouts.get(id))
        .any(|layout| layout.root.children.iter().any(crate::review_layers::generated_grid)) {
        panel = panel.child(button("review-clear", "Clear graphic", false, move |s| clear(s,&target)).disabled(busy));
    }

    if !review.status.is_empty() { panel = panel.child(title(review.status.clone(), 10., 550., MINT)); }
    panel
}

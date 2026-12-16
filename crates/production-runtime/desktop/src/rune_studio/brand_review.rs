use super::{button, col, field, row, title, El, Studio, TextEdit, MINT, MUTED, TEXT};
use anyhow::{anyhow, ensure, Context, Result};
use producer_production_contract::{Node, Set};
use serde_json::{json, Value};
use std::{collections::{BTreeMap, BTreeSet}, sync::{mpsc, Arc}, time::{Duration, Instant}};

#[path = "brand_review_post.rs"]
mod post_card;

use crate::aic_layout::{review_action, review_grid, review_placement, REVIEW_GRID};
use producer_production_contract::capability::ReviewAction;

#[derive(Clone, PartialEq)]
pub(super) struct Target {
    set: String,
    layouts: Vec<String>,
}

impl Target {
    pub(super) fn for_pair(id: &str, set: &Set, pair: &crate::model::SetLayoutPair) -> Option<Self> {
        let layouts: Vec<_> = pair.ids().into_iter()
            .filter(|name| review_placement(id, set, name).is_some())
            .map(str::to_owned).collect();
        (!layouts.is_empty()).then(|| Self { set: id.into(), layouts })
    }
}

#[path = "brand_review_collector.rs"]
mod collector;
const PROFILE_CACHE_LIMIT: usize = 4;

#[derive(Default)]
pub(super) struct Review {
    editor_set: Option<String>,
    handle: TextEdit,
    loaded: Option<Profile>,
    fetch: Option<mpsc::Receiver<Result<Profile>>>,
    cache: BTreeMap<String, (Instant, Profile)>,
    save: Option<mpsc::Receiver<Value>>,
    post: Option<mpsc::Receiver<Result<()>>>,
    grid_page: usize,
    warm_page: Option<String>,
    playing_post: Option<PlayingPost>,
    prefetched: Option<(String, usize, Instant)>,
    last_grid_check: Option<Instant>,
    restored: bool,
    collector: Option<collector::Collector>,
    collection_note: String,
    first_grid: Option<Target>,
    status: String,
}

struct PlayingPost {
    set: String,
    layout: String,
    grid: (String, usize),
    id: String,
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
    caption: String,
    cover: Option<String>,
    play_url: Option<String>,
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
    let html = client.get(format!("https://www.tiktok.com/embed/@{handle}"))
        .send().await.context("Could not reach TikTok.")?.error_for_status()?
        .text().await?;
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
        Some(Post { id: id.into(), caption: clean(&item["desc"], 160), play_url: media_url(&item["playAddr"]), cover: item["coverUrl"].as_str().map(str::to_owned), views: count(&item["playCount"]),
            likes: None, comments: None, shares: None,
            published_at: count(&item["createTime"]).filter(|time| *time > 0),
            media: Arc::default() })
    }).collect();
    // The embed mixes old pinned posts into its recent selection.
    posts.sort_by(|a, b| b.id.len().cmp(&a.id.len()).then_with(|| b.id.cmp(&a.id)));

    let mut profile = Profile { handle: name.into(), name: clean(&user["nickname"], 52),
        followers: count(&user["followerCount"]),
        following: count(&user["followingCount"]), likes: count(&user["heartCount"]),
        video_count: count(&user["videoCount"]), posts };
    // The public profile response includes a video count missing from some embed responses.
    if profile.video_count.is_none() {
        profile.video_count = public_video_count(&client, &handle).await.ok().flatten();
    }
    Ok(profile)
}

async fn public_video_count(client: &reqwest::Client, handle: &str) -> Result<Option<u64>> {
    let html = client.get(format!("https://www.tiktok.com/@{handle}")).send().await?
        .error_for_status()?.text().await?;
    let page = script_data(&html, "__UNIVERSAL_DATA_FOR_REHYDRATION__")?;
    let info = &page["__DEFAULT_SCOPE__"]["webapp.user-detail"]["userInfo"];
    ensure!(info["user"]["uniqueId"].as_str().is_some_and(|name| name.eq_ignore_ascii_case(handle)),
        "TikTok returned a different profile.");
    Ok(count(&info["stats"]["videoCount"]))
}

impl Review {
    pub(super) fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Some(result) = self.post.as_ref().and_then(ready) {
            self.post = None;
            self.status = match result.and_then(|result| result) {
                Ok(()) => "Post grid updated.".into(),
                Err(error) => error.to_string(),
            };
            changed = true;
        }
        if let Some(result) = self.fetch.as_ref().and_then(ready) {
            self.fetch = None;
            match result.and_then(|result| result) {
                Ok(profile) => {
                    match collector::Collector::start(&profile) {
                        Ok(collector) => { self.collector = Some(collector); self.collection_note = "Loading more…".into(); }
                        Err(error) => self.collection_note = error,
                    }
                    self.status.clear();
                    self.cache.insert(profile.handle.to_ascii_lowercase(), (Instant::now(), profile.clone()));
                    if self.cache.len() > PROFILE_CACHE_LIMIT {
                        if let Some(oldest) = self.cache.iter().min_by_key(|(_, (time, _))| *time)
                            .map(|(key, _)| key.clone())
                        {
                            self.cache.remove(&oldest);
                        }
                    }
                    self.grid_page = self.grid_page.min(profile.posts.len().saturating_sub(1) / 6);
                    self.loaded = Some(profile);
                }
                Err(error) => self.status = error.to_string(),
            }
            changed = true;
        }
        if let (Some(collector), Some(profile)) = (&mut self.collector, &mut self.loaded) {
            let before = profile.posts.len();
            let done = collector.poll(profile);
            if profile.posts.len() != before {
                if let Some((_, cached)) = self.cache.get_mut(&profile.handle.to_ascii_lowercase()) {
                    cached.posts.extend_from_slice(&profile.posts[before..]);
                }
                changed = true;
            }
            if let Some(note) = done {
                self.collection_note = note.into();
                self.collector = None;
                changed = true;
            }
        }
        if let Some(result) = self.save.as_ref().and_then(ready) {
            self.save = None;
            self.status = match result {
                Ok(reply) if reply["ok"] == true => "Graphic cleared.".into(),
                Ok(reply) => reply["error"].as_str().unwrap_or("Could not update the layout.").into(),
                Err(error) => error.to_string(),
            };
            changed = true;
        }
        changed
    }

    fn fetch(&mut self) {
        if self.fetch.is_some() { return; }
        let handle = match handle(&self.handle.text) {
            Ok(handle) => handle,
            Err(error) => { self.status = error.to_string(); return; }
        };
        self.collector = None;
        self.collection_note.clear();
        self.restored = true;
        let cached = self.cache.get(&handle).cloned();
        if !self.loaded.as_ref().is_some_and(|profile| profile.handle.eq_ignore_ascii_case(&handle)) {
            self.grid_page = 0;
        }
        self.loaded = cached.as_ref().map(|(_, profile)| profile.clone());
        let (tx, rx) = mpsc::channel();
        self.status = if cached.is_some() { format!("Refreshing @{handle} in the background…") }
            else { format!("Loading @{handle}…") };
        self.fetch = Some(rx);
        std::thread::spawn(move || {
            let result = tokio::runtime::Builder::new_current_thread().enable_all().build()
                .map_err(anyhow::Error::from).and_then(|runtime| runtime.block_on(async {
                    let mut profile = load(handle.clone()).await.unwrap_or_else(|_| Profile {
                        name: handle.clone(), handle, ..Default::default()
                    });
                    if let Some((_, cached)) = cached {
                        for post in &mut profile.posts {
                            if let Some(previous) = cached.posts.iter().find(|previous| previous.id == post.id) {
                                // A refreshed handle keeps usable cover art. Engagement and dates are revalidated.
                                post.media = Arc::new(previous.media.retaining_covers());
                            }
                        }
                    }
                    if tx.send(Ok(profile.clone())).is_ok() {
                        post_card::warm(&profile, 0).await;
                    }
                    Ok(())
                }));
            if let Err(error) = result {
                let _ = tx.send(Err(error));
            }
        });
    }
}

fn ready<T>(rx: &mpsc::Receiver<T>) -> Option<Result<T>> {
    match rx.try_recv() {
        Ok(value) => Some(Ok(value)),
        Err(mpsc::TryRecvError::Empty) => None,
        Err(mpsc::TryRecvError::Disconnected) => Some(Err(anyhow!("TikTok operation was interrupted."))),
    }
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

pub(super) fn controls(s: &Studio, set: &Set, target: Target) -> El {
    let allowed = |action| review_action(&target.set, set, action);
    let review = &s.brand_review;
    let busy = review.save.is_some() || review.post.is_some();
    let mut panel = col().gap(5.).w_full().min_w(0.);
    if allowed(ReviewAction::LoadProfile) {
        let first = target.clone();
        panel = panel.child(title("TikTok profile", 12., 650., TEXT))
            .child(field("brand-review-handle", &review.handle, |s| &mut s.brand_review.handle))
            .child(button("brand-review-fetch", "Load profile posts", false, move |s| {
                s.brand_review.fetch();
                if s.brand_review.fetch.is_some() { s.brand_review.first_grid = Some(first.clone()); }
            }).disabled(review.fetch.is_some() || busy));
    }
    if let Some(profile) = &review.loaded {
        panel = panel.child(title(format!("{}  ·  @{}", profile.name, profile.handle), 12., 650., TEXT))
            .child(title(stats(profile), 10., 550., MUTED));
        if !profile.posts.is_empty() && allowed(ReviewAction::PageGrid) {
            let (grid, previous, next) = (target.clone(), target.clone(), target.clone());
            let page = review.grid_page;
            panel = panel.child(row().gap(4.)
                .child(button("review-grid-previous", "‹", false, move |s| show_grid(s, &previous, page.saturating_sub(1)))
                    .disabled(busy || page == 0))
                .child(button("review-grid-show", "Show post grid", false, move |s| show_grid(s, &grid, page))
                    .disabled(busy).grow(1.))
                .child(button("review-grid-next", "›", false, move |s| show_grid(s, &next, page + 1))
                    .disabled(busy || (page + 1) * 6 >= profile.posts.len())));
        }
        panel = panel.child(title(format!("{} posts loaded · {}", profile.posts.len(), review.collection_note), 10., 550., MUTED));
        let mut items = col().gap(3.);
        for (i, post) in profile.posts.iter().enumerate().skip(review.grid_page * 6).take(6) {
            let label = if post.caption.is_empty() { format!("Post {} · {}", i + 1, post.id) }
                else { post.caption.chars().take(65).collect() };
            let post_target = target.clone();
            items = items.child(button(format!("brand-review-post-{}", post.id),
                format!("{} views · {label}", metric(post.views)),
                review.playing_post.as_ref().is_some_and(|playing| playing.id == post.id),
                move |s| open_post(s, &post_target, i)).disabled(busy));
        }
        if !profile.posts.is_empty() && allowed(ReviewAction::PlayPost) {
            panel = panel.child(items.max_h(140.).scroll(Default::default()));
        }
    }
    if review.playing_post.is_some() {
        let action = if player::paused() { "Resume post" } else { "Pause post" };
        panel = panel.child(row().gap(4.)
            .child(button("review-pause", action, false, player::toggle_pause).grow(1.))
            .child(button("review-back-to-grid", "Back to grid", false, player::close).grow(1.)));
    }
    let has_graphic = target.layouts.iter().filter_map(|id| set.layouts.get(id))
        .any(|layout| layout.root.children.iter().any(review_grid));
    if has_graphic && allowed(ReviewAction::ClearGrid) {
        panel = panel.child(row().child(button("brand-review-clear", "Clear graphic", false,
            move |s| clear_graphic(s, &target)).disabled(busy)));
    }
    if !review.status.is_empty() { panel = panel.child(title(review.status.clone(), 10., 550., MINT)); }
    panel
}

fn show_grid(s: &mut Studio, target: &Target, page: usize) {
    if s.brand_review.post.is_some() || s.brand_review.save.is_some() { return; }
    let Some(live) = &s.live else { return; };
    let Some(profile) = &s.brand_review.loaded else { return; };
    let offset = page * 6;
    if offset >= profile.posts.len() { return; }
    let (profile, target, room) = (profile.clone(), target.clone(), live.handle.clone());
    let (tx, rx) = mpsc::channel();
    s.brand_review.grid_page = page;
    s.brand_review.status = "Loading post grid…".into();
    s.brand_review.post = Some(rx);
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread().enable_all().build()
            .map_err(anyhow::Error::from)
            .and_then(|runtime| runtime.block_on(post_card::grid(&room, &target, &profile, offset)));
        let _ = tx.send(result);
    });
}

#[path = "brand_review_player.rs"]
mod player;
use player::{media_url, open_post};
pub(super) use player::{monitor_tiles, sync_grid};

fn clear_graphic(s: &mut Studio, target: &Target) {
    let Some(live) = &s.live else { return; };
    let Some(before) = live.snapshot.project.production.sets.get(&target.set) else { return; };
    let result = cleared_layouts(before, target);
    match result.and_then(|draft| live.handle.submit(super::RoomCommand::SetEditSave {
        id: target.set.clone(), expected: before.clone(), draft, layout: None,
    })) {
        Ok(rx) => {
            s.brand_review.status = "Updating graphic…".into();
            s.brand_review.save = Some(rx);
        }
        Err(error) => s.brand_review.status = error.to_string(),
    }
}

fn replace_overlay(children: &mut Vec<Node>, overlay: Option<Node>) {
    let existing = children.iter().position(review_grid);
    children.retain(|node| !review_grid(node));
    if let Some(node) = overlay {
        let position = existing.or_else(|| children.iter()
            .position(|node| matches!(node.id.as_str(), "aic-brand-review-title" | "show-cues")))
            .unwrap_or(children.len());
        children.insert(position, node);
    }
}

fn cleared_layouts(before: &Set, target: &Target) -> Result<Set> {
    let mut draft = before.clone();
    for id in &target.layouts {
        let layout = draft.layouts.get_mut(id).context("Brand Review layout is missing.")?;
        replace_overlay(&mut layout.root.children, None);
    }
    Ok(draft)
}

#[cfg(all(test,windows))]
#[test]
#[ignore="Requires public TikTok and packaged FFmpeg"]
fn windows_public_review() -> Result<()> {
    use crate::aic_layout::win;
    let rt=tokio::runtime::Runtime::new()?;
    let mut profile=rt.block_on(load("tiktok".into())).unwrap_or_else(|_| Profile {
        handle:"tiktok".into(),name:"TikTok".into(),..Default::default()
    });
    if profile.posts.is_empty() {
        let mut grid=collector::Collector::start(&profile).map_err(anyhow::Error::msg)?;
        let deadline=Instant::now()+Duration::from_secs(30);
        while profile.posts.is_empty() && Instant::now()<deadline {
            if grid.poll(&mut profile).is_some(){break}
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    ensure!(!profile.posts.is_empty(),"Public profile returned no posts");
    rt.block_on(post_card::warm(&profile,0));
    let url=profile.posts.iter().find_map(|post|post.play_url.clone().or_else(||post.media.play_url())).context("No playable public post")?;
    ensure!(win::open(url));
    let deadline=Instant::now()+Duration::from_secs(45);
    let mut pixels=vec![0;320*180*4];
    while Instant::now()<deadline && win::playing(){
        win::mix(&mut [0.;960]);
        win::paint(0,&mut pixels,320,180,[0.,0.,1.,1.]);
        win::paint(1,&mut pixels,180,320,[0.,0.,1.,1.]);
        let receipt=serde_json::to_value(win::timing())?;
        if receipt["audibleBlocks"].as_u64().unwrap_or(0)>10 && pixels.iter().any(|v|*v>100) {
            win::close();return Ok(());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    win::close();
    anyhow::bail!("No decoded picture and audio from the public post")
}

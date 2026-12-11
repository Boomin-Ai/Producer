use super::{count, metric, replace_overlay, script_data, Post, Profile, OVERLAY, SET};
use crate::engine::{Handle, RoomCommand};
use anyhow::{ensure, Context, Result};
use producer_production_contract::{Node, Rect};
use producer_production_core::commands::{Command, Operation};
use serde_json::{json, Value};
use std::{collections::BTreeMap, io::Cursor, sync::Arc, time::{Duration, SystemTime, UNIX_EPOCH}};
use tokio::{sync::OnceCell, task::JoinSet};

#[derive(Default)]
pub(super) struct PostCache {
    detail: OnceCell<Value>,
    cover: OnceCell<Arc<Vec<u8>>>,
    cover_asset: std::sync::OnceLock<String>,
}

impl PostCache {
    pub(super) fn play_url(&self) -> Option<String> {
        super::media_url(&self.detail.get()?["video"]["playAddr"])
    }

    pub(super) fn cover_asset(&self) -> Option<&str> {
        use sha2::{Digest, Sha256};
        let png = self.cover.get()?;
        Some(self.cover_asset.get_or_init(|| {
            let digest = format!("{:x}", Sha256::digest(png.as_slice()));
            format!("img-{}", &digest[..24])
        }))
    }

    pub(super) fn retaining_covers(&self) -> Self {
        Self {
            cover: OnceCell::new_with(self.cover.get().cloned()),
            cover_asset: self.cover_asset.clone(),
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    #[test]
    fn refreshed_post_keeps_prepared_covers_and_discards_stale_stats() {
        let cover = Arc::new(vec![1, 2, 3]);
        let cached = PostCache {
            detail: OnceCell::new_with(Some(json!({"stats":{"playCount":42}}))),
            cover: OnceCell::new_with(Some(cover.clone())),
            ..Default::default()
        };

        let refreshed = cached.retaining_covers();
        assert!(Arc::ptr_eq(refreshed.cover.get().unwrap(), &cover));
        assert_eq!(refreshed.cover_asset(), cached.cover_asset());
        assert!(refreshed.detail.get().is_none());
    }
}

async fn fetch_post(client: &reqwest::Client, owner: &str, id: &str) -> Result<Value> {
    ensure!(!id.is_empty() && id.bytes().all(|c| c.is_ascii_digit()), "TikTok post ID is invalid.");
    let page = client.get(format!("https://www.tiktok.com/@{owner}/video/{id}"))
        .send().await?.error_for_status()?.text().await?;
    let page = script_data(&page, "__UNIVERSAL_DATA_FOR_REHYDRATION__")?;
    let post = page.pointer("/__DEFAULT_SCOPE__/webapp.video-detail/itemInfo/itemStruct")
        .context("TikTok did not return post details.")?;
    ensure!(post["id"].as_str() == Some(id) && post["author"]["uniqueId"].as_str()
        .is_some_and(|handle| handle.eq_ignore_ascii_case(owner)), "TikTok did not return the selected public post.");

    Ok(post.clone())
}

fn post_count(post: &Value, field: &str) -> Option<u64> {
    count(&post["statsV2"][field]).or_else(|| count(&post["stats"][field]))
}

pub(super) async fn warm(profile: &Profile, page: usize) {
    let Ok(client) = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(6)).build() else { return; };
    for page in profile.posts.chunks(6).skip(page).take(2) {
        prepare_posts(&client, &profile.handle, page).await;
    }
}

async fn prepare_posts(client: &reqwest::Client, owner: &str, posts: &[Post]) {
    let mut jobs = JoinSet::new();
    for post in posts.iter().cloned() {
        let (client, owner) = (client.clone(), owner.to_owned());
        jobs.spawn(async move {
            let detail = post.media.detail.get_or_try_init(|| fetch_post(&client, &owner, &post.id));
            if let Some(url) = &post.cover {
                let cover = post.media.cover.get_or_try_init(|| download_cover(&client, url, 400));
                let _ = tokio::join!(detail, cover);
            } else {
                let _ = detail.await;
            }
        });
    }
    while jobs.join_next().await.is_some() {}
}

fn post_date(seconds: u64) -> Option<String> {
    let seconds = libc::time_t::try_from(seconds).ok()?;
    let mut date = std::mem::MaybeUninit::<libc::tm>::uninit();
    // Format the public Unix timestamp in UTC without changing the studio timezone.
    let date = unsafe {
        if libc::gmtime_r(&seconds, date.as_mut_ptr()).is_null() { return None; }
        date.assume_init()
    };
    let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    Some(format!("{} {}, {}", months.get(usize::try_from(date.tm_mon).ok()?)?,
        date.tm_mday, date.tm_year.checked_add(1900)?))
}

fn recent_post_count(profile: &Profile) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let first = now.saturating_sub(7 * 24 * 60 * 60);
    let dates: Vec<_> = profile.posts.iter().filter_map(published_at).collect();
    let recent = dates.iter().filter(|date| (first..=now).contains(date)).count();
    if dates.is_empty() { "—".into() }
    else if dates.len() < profile.posts.len() { format!("{recent}+") }
    else { recent.to_string() }
}

fn published_at(post: &Post) -> Option<u64> {
    post.media.detail.get().and_then(|detail| count(&detail["createTime"]))
        .filter(|time| *time > 0).or(post.published_at)
}

async fn download_cover(client: &reqwest::Client, url: &str, max_size: u32) -> Result<Arc<Vec<u8>>> {
    let url: reqwest::Url = url.parse()?;
    ensure!(url.scheme() == "https" && url.host_str().is_some_and(|host|
        host.ends_with(".tiktokcdn-us.com") || host.ends_with(".tiktokcdn.com")),
        "TikTok returned an unsupported cover host.");
    let mut response = client.get(url).send().await?.error_for_status()?;
    let mut cover = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(cover.len() + chunk.len() <= 2_000_000, "TikTok cover is too large.");
        cover.extend_from_slice(&chunk);
    }
    let reader = image::ImageReader::new(Cursor::new(&cover)).with_guessed_format()?;
    let (width, height) = reader.into_dimensions()?;
    ensure!(u64::from(width) * u64::from(height) <= 8_388_608, "TikTok cover dimensions are too large.");
    let resized = image::ImageReader::new(Cursor::new(&cover)).with_guessed_format()?.decode()?
        .thumbnail(max_size, max_size);
    let mut png = Cursor::new(Vec::new());
    resized.write_to(&mut png, image::ImageFormat::Png)?;
    Ok(Arc::new(png.into_inner()))
}

fn register_covers<'a>(room: &Handle, covers: impl IntoIterator<Item = Option<&'a [u8]>>) -> Result<Vec<Option<String>>> {
    let mut pending = BTreeMap::new();
    let mut ids = Vec::new();
    for cover in covers {
        let Some(bytes) = cover else { ids.push(None); continue; };
        let (id, asset) = crate::assistant_image::store_production_png(bytes, &room.root)?;
        pending.insert(id.clone(), asset);
        ids.push(Some(id));
    }
    let snapshot = room.snapshot();
    let operations: Vec<_> = pending.into_iter()
        .filter(|(id, _)| !snapshot.project.production.assets.contains_key(id))
        .map(|(id, value)| Operation::AddAsset { id, value }).collect();
    if !operations.is_empty() {
        check(room.request(RoomCommand::Document { command: Command::Transaction { operations } })?)?;
    }
    Ok(ids)
}

pub(super) fn engagement(post: &Post) -> [Option<u64>; 5] {
    let detail = post.media.detail.get().unwrap_or(&Value::Null);
    [
        post_count(detail, "playCount").or(post.views),
        post_count(detail, "diggCount").or(post.likes),
        post_count(detail, "commentCount").or(post.comments),
        post_count(detail, "shareCount").or(post.shares),
        post_count(detail, "collectCount"),
    ]
}

struct GridTile {
    post_id: String,
    cover: Option<String>,
    views: Option<u64>,
    likes: Option<u64>,
    comments: Option<u64>,
    shares: Option<u64>,
    saves: Option<u64>,
    published_at: Option<u64>,
}

pub(super) async fn grid(room: &Handle, layouts: &[String; 2], profile: &Profile, offset: usize) -> Result<()> {
    let client = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(6)).build()?;
    let posts = &profile.posts[offset..profile.posts.len().min(offset + 6)];
    prepare_posts(&client, &profile.handle, posts).await;
    let covers = register_covers(room, posts.iter().map(|post| post.media.cover.get().map(|cover| cover.as_slice())))?;
    let mut tiles = Vec::new();
    for (post, cover) in posts.iter().zip(covers) {
        let [views, likes, comments, shares, saves] = engagement(post);
        tiles.push(GridTile {
            post_id: post.id.clone(), cover, views, likes, comments, shares, saves,
            published_at: published_at(post),
        });
    }
    let range = format!("POSTS {}–{}", offset + 1, offset + tiles.len());
    install(room, layouts, |frame| grid_card(frame, profile, &range, &tiles))
}

fn install(room: &Handle, layouts: &[String; 2], graphic: impl Fn(Rect) -> Result<Node>) -> Result<()> {
    let snapshot = room.snapshot();
    let before = snapshot.project.production.sets.get(SET).context("AIC is unavailable.")?;
    let mut draft = before.clone();
    for (i, name) in layouts.iter().enumerate() {
        let layout = draft.layouts.get_mut(name).context("Brand Review layout is missing.")?;
        let nodes = &mut layout.root.children;
        let frame = nodes.iter().find(|n| n.id == "aic-brand-review-data-slot")
            .and_then(|n| n.frame).unwrap_or_else(|| {
                let w = f64::from(layout.width);
                let h = f64::from(layout.height);
                if i == 0 { Rect { x:w*0.066, y:h*0.57, width:w*0.868, height:h*0.33 } }
                else { Rect { x:w*0.55, y:h*0.14, width:w*0.40, height:h*0.72 } }
            });
        let graph = graphic(frame)?;
        replace_overlay(nodes, Some(graph));
    }
    check(room.request(RoomCommand::SetEditSave {id: SET.into(), expected: before.clone(), draft, layout: None})?)
}

fn check(reply: Value) -> Result<()> {
    ensure!(reply["ok"] == true, "{}", reply["error"].as_str().unwrap_or("Could not show the TikTok post."));
    Ok(())
}

fn grid_card(frame: Rect, profile: &Profile, range: &str, tiles: &[GridTile]) -> Result<Node> {
    let sx = frame.width / 1020.;
    let sy = frame.height / 938.;
    let bounds = |x: f64, y: f64, w: f64, h: f64| json!({"x":x*sx,"y":y*sy,"width":w*sx,"height":h*sy});
    let text = |id: String, value: String, x, y, w, size: f64, color| json!({
        "id":id,"frame":bounds(x,y,w,size*1.4),
        "content":{"kind":"text","font":"0".repeat(64),"value":value},
        "style":{"text":{"fontSize":(size*sx.min(sy)).max(6.),"weight":780,"align":"left","ink":{"color":color,"opacity":1.}}}
    });
    let mut children = vec![
        json!({"id":"review-grid-channel-background","frame":bounds(16.,20.,238.,898.),
            "content":{"kind":"group"},"style":{"radius":12.,"fill":{"kind":"solid","ink":{"color":"#242D21","opacity":1.}}}}),
        text("review-grid-channel-name".into(),profile.name.clone(),32.,48.,206.,33.,"#F6F7EC"),
        text("review-grid-owner".into(),format!("@{}",profile.handle),32.,101.,206.,24.,"#DDFF19"),
        text("review-grid-range".into(),range.into(),813.,42.,185.,24.,"#F6F7EC"),
    ];
    for (index, (label, value)) in [
        ("Followers", profile.followers),
        ("Following", profile.following),
        ("Likes", profile.likes),
        ("Posts", profile.video_count),
    ].into_iter().enumerate() {
        let y = 180. + index as f64 * 139.;
        let id = label.to_ascii_lowercase();
        children.push(json!({"id":format!("review-channel-divider-{id}"),"frame":bounds(32.,y-20.,206.,1.5),
            "content":{"kind":"group"},"style":{"fill":{"kind":"solid","ink":{"color":"#BDD35F","opacity":0.32}}}}));
        children.push(text(format!("review-channel-label-{id}"),label.into(),32.,y,206.,23.,"#F6F7EC"));
        children.push(text(format!("review-channel-value-{id}"),metric(value),32.,y+42.,206.,45.,"#DDFF19"));
    }
    children.push(json!({"id":"review-channel-divider-week","frame":bounds(32.,716.,206.,1.5),
        "content":{"kind":"group"},"style":{"fill":{"kind":"solid","ink":{"color":"#BDD35F","opacity":0.32}}}}));
    children.push(text("review-channel-label-week".into(),"Posts · last 7 days".into(),32.,736.,206.,22.,"#F6F7EC"));
    children.push(text("review-channel-value-week".into(),recent_post_count(profile),32.,778.,206.,45.,"#DDFF19"));
    children.push(text("review-channel-week-sample".into(),"From imported posts".into(),32.,843.,206.,17.,"#F6F7EC"));
    for (index, tile) in tiles.iter().enumerate() {
        let x=270. + (index % 3) as f64 * 246.;
        let y=111. + (index / 3) as f64 * 403.;
        let fill=match &tile.cover {
            Some(asset)=>json!({"kind":"image","asset":asset,"fit":"cover"}),
            None=>json!({"kind":"solid","ink":{"color":"#212722","opacity":1.}}),
        };
        children.push(json!({"id":format!("review-grid-cover-{index}-{}", tile.post_id),"frame":bounds(x,y,234.,282.),
            "content":{"kind":"group"},"style":{"radius":10.,"fill":fill}}));
        children.push(text(format!("review-grid-views-{index}"),format!("👁️ {}",metric(tile.views)),
            x+5.,y+289.,106.,27.,"#DDFF19"));
        if let Some(date) = tile.published_at.and_then(post_date) {
            children.push(text(format!("review-grid-date-{index}"),date,x+109.,y+297.,120.,17.,"#F6F7EC"));
        }
        for (id, first, left, second, right, row) in [
            ("reactions", "Likes", tile.likes, "Comments", tile.comments, 327.),
            ("actions", "Shares", tile.shares, "Saves", tile.saves, 357.),
        ] {
            let stats = format!("{first} {}  ·  {second} {}", metric(left), metric(right));
            children.push(text(format!("review-grid-{id}-{index}"),stats,
                x+5.,y+row,224.,17.,"#F6F7EC"));
        }
    }
    Ok(serde_json::from_value(json!({"id":OVERLAY,"frame":frame,"content":{"kind":"group"},
        "style":{"radius":12.,"fill":{"kind":"solid","ink":{"color":"#101512","opacity":0.98}}},
        "children":children}))?)
}

use super::{count, metric, replace_overlay, script_data, Post, Profile, Target, REVIEW_GRID};
use crate::engine::{Handle, RoomCommand};
use anyhow::{ensure, Context, Result};
use producer_production_contract::{Node, Rect, Set};
use producer_production_core::commands::{Command, Operation};
use serde_json::{json, Value};
use std::{collections::BTreeMap, io::Cursor, sync::Arc, time::{Duration, SystemTime, UNIX_EPOCH}};
use tokio::{sync::OnceCell, task::JoinSet};

#[derive(Default)]
pub(super) struct PostCache {
    detail: OnceCell<Value>,
    cover: OnceCell<Arc<Vec<u8>>>,
}

#[cfg(windows)]
impl Post {
    pub(super) fn media_address(&self) -> Option<&str> {
        self.play_url.as_deref().or_else(|| self.media.detail.get()?["video"]["playAddr"].as_str())
    }
}
pub(super) async fn fetch_post(client: &reqwest::Client, owner: &str, id: &str) -> Result<Value> {
    ensure!(!id.is_empty() && id.bytes().all(|c| c.is_ascii_digit()), "TikTok post ID is invalid.");
    let page = super::read_page(client, &format!("https://www.tiktok.com/@{owner}/video/{id}")).await?;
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

async fn prepare_posts(client: &reqwest::Client, owner: &str, posts: &[Post]) {
    let mut jobs = JoinSet::new();
    for post in posts.iter().cloned() {
        let (client, owner) = (client.clone(), owner.to_owned());
        jobs.spawn(async move {
            let detail = post.media.detail.get_or_try_init(|| fetch_post(&client, &owner, &post.id));
            if let Some(url) = &post.cover {
                let cover = post.media.cover.get_or_try_init(|| download_cover(&client, url, 400));
                let _ = detail.await;
                let _ = cover.await;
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
    #[cfg(windows)]
    let date = unsafe {
        if libc::gmtime_s(date.as_mut_ptr(), &seconds) != 0 { return None; }
        date.assume_init()
    };
    #[cfg(not(windows))]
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

fn engagement(post: &Post) -> [Option<u64>; 5] {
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

pub(super) async fn grid(room: &Handle, target: &Target, profile: &Profile, offset: usize) -> Result<()> {
    let client = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(6)).build()?;
    let posts = &profile.posts[offset..profile.posts.len().min(offset + 6)];
    prepare_posts(&client, &profile.handle, posts).await;
    let covers = register_covers(room, posts.iter().map(|post| post.media.cover.get().map(|cover| cover.as_slice())))?;
    let snapshot = room.snapshot();
    let before = snapshot.project.production.sets.get(&target.set).context("Review set is unavailable.")?;
    let draft = grid_draft(before, target, profile, offset, covers)?;
    check(room.request(RoomCommand::SetEditSave {
        id: target.set.clone(), expected: before.clone(), draft, layout: None,
    })?)
}

fn grid_draft(before: &Set, target: &Target, profile: &Profile, offset: usize, covers: Vec<Option<String>>) -> Result<Set> {
    let posts = profile.posts.get(offset..).context("Invalid review page")?;
    ensure!(!posts.is_empty() && covers.len() == posts.len().min(6), "Incomplete review page");
    let mut tiles = Vec::new();
    for (post, cover) in posts.iter().zip(covers) {
        let [views, likes, comments, shares, saves] = engagement(post);
        tiles.push(GridTile {
            post_id: post.id.clone(), cover, views, likes, comments, shares, saves,
            published_at: published_at(post),
        });
    }
    let range = format!("POSTS {}–{}", offset + 1, offset + tiles.len());
    let mut draft = before.clone();
    for name in &target.layouts {
        let review = before.tiktok_review.as_ref().context("Review capability was removed.")?;
        ensure!(review.actions.contains(&super::ReviewAction::PageGrid), "Post grids are disabled for this set.");
        let placement = review.layouts.get(name).context("Review placement was removed.")?;
        let graph = grid_card(placement.grid, profile, &range, &tiles)?;
        let layout = draft.layouts.get_mut(name).context("Review layout is missing.")?;
        replace_overlay(&mut layout.root.children, Some(graph));
    }
    Ok(draft)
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
    Ok(serde_json::from_value(json!({"id":REVIEW_GRID,"frame":frame,"content":{"kind":"group"},
        "style":{"radius":12.,"fill":{"kind":"solid","ink":{"color":"#101512","opacity":0.98}}},
        "children":children}))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Profile {
        let mut items: Vec<_> = (100..125).map(|id| json!({"id":id.to_string(),"playCount":"12000","createTime":1700000000})).collect();
        items.extend([json!({"id":"124"}),json!({"id":"999","privateItem":true})]);
        let entry = json!({"source":{"data":{"/embed/@fixture":{"userInfo":{"uniqueId":"fixture","nickname":"Fixture","followerCount":"42"},"videoList":items}}}});
        let page = format!("<script id=\"__FRONTITY_CONNECT_STATE__\">{entry}</script>");
        assert!(super::super::parse_profile(&page, "different").is_err());
        super::super::parse_profile(&page, "fixture").unwrap()
    }

    #[test]
    fn review_grid_pages_scope_graphics_and_keep_authored_revision_valid() {
        let mut room = crate::model::RoomProject::demo();
        let look = |id| json!({"id":id,"layers":[]});
        let place = |width,height| json!({"grid":{"x":12,"y":16,"width":width,"height":height}});
        let author = json!({"op":"authorSet","id":"review-proof","looks":[look("intro"),look("feed")],
            "tiktokReview":{"layouts":{"feed-landscape":place(1200,900),"feed-vertical":place(1000,920)}}});
        crate::authored_set::prepare(&room,author).unwrap().install(&mut room).unwrap();
        let set = &room.production.sets["review-proof"];
        let pair = crate::model::SetLayoutPair {landscape:"feed-landscape".into(),vertical:"feed-vertical".into()};
        let target = Target::for_pair("review-proof", set, &pair).unwrap();
        let profile = sample();
        assert_eq!(profile.posts.len(),20);
        assert_eq!(profile.posts[0].id,"124");
        let page = grid_draft(set,&target,&profile,18,vec![None,None]).unwrap();
        for id in pair.ids() {
            let node = page.layouts[id].root.children.iter().find(|n| crate::review_layers::generated_grid(n)).unwrap();
            assert_eq!(node.frame,Some(set.tiktok_review.as_ref().unwrap().layouts[id].grid));
            let text = |key| node.children.iter().find(|c| c.id == key).and_then(|c| match &c.content {
                producer_production_contract::Content::Text {value,..} => Some(value.as_str()), _=>None,
            });
            assert_eq!(text("review-grid-range"),Some("POSTS 19–20"));
            assert_eq!(text("review-channel-value-followers"),Some("42"));
            assert_eq!(text("review-grid-date-0"),Some("Nov 14, 2023"));
            assert!(text("review-grid-views-0").unwrap().contains("12.0K"));
        }
        assert_eq!(page.layouts["intro-vertical"],set.layouts["intro-vertical"]);
        assert!(room.authored_designs["review-proof"].verified_revision("review-proof",&page).is_ok());
        let mut stripped=page.clone();
        crate::review_layers::strip_generated(&mut stripped);
        assert_eq!(stripped,*set);
        stripped.tiktok_review.as_mut().unwrap().actions.clear();
        assert!(grid_draft(&stripped,&target,&profile,0,vec![None;6]).is_err());
    }
}

use super::{media::{MediaCache, Request}, El, ReviewAction, Studio, Target};
use producer_production_contract::{Content, Layout, Node, Rect, Set};
use std::{sync::atomic::Ordering, time::{Duration,Instant}};

#[derive(Default)]
pub(in super::super) struct ReviewMonitor {
    cache: MediaCache,
    page: Option<Page>,
    next_posts: Vec<String>,
    checked: Option<Instant>,
    status: Option<(String,String)>,
}

#[derive(Clone, PartialEq)]
struct Page {
    set: String,
    owner: String,
    layouts: Vec<String>,
    posts: Vec<String>,
}

struct Grid<'a> {
    id: &'a str,
    set: &'a Set,
    layout_id: &'a str,
    layout: &'a Layout,
    pair: &'a crate::model::SetLayoutPair,
    node: &'a Node,
    owner: &'a str,
}

fn grid(s: &Studio, portrait: bool) -> Option<Grid<'_>> {
    let live = s.live.as_ref()?;
    let snap = &live.snapshot;
    let project = &snap.project;
    let id = match snap.program_kind.as_str() {
        "set" => project.mounted_set.as_deref()?,
        "show" => &project.production.shows.get(&snap.program_segment.as_ref()?.0)?.set,
        _ => return None,
    };
    let set = project.production.sets.get(id)?;
    let config = set.tiktok_review.as_ref()?;
    if !config.actions.contains(&ReviewAction::PlayPost) { return None; }
    let pair = snap.program_layout.as_ref().or(project.mounted_layout.as_ref())?;
    let layout_id = if portrait { &pair.vertical } else { &pair.landscape };
    config.layouts.get(layout_id)?;
    let layout = set.layouts.get(layout_id)?;
    let node = layout.root.children.iter().find(|n| crate::review_layers::generated_grid(n))?;
    let owner = node.children.iter().find(|n| n.id == "review-grid-owner")?;
    let Content::Text {value,..} = &owner.content else { return None };
    Some(Grid {id,set,layout_id,layout,pair,node,owner:value.strip_prefix('@')?})
}

fn tiles(grid: &Node) -> impl Iterator<Item=(&str, Rect)> {
    grid.children.iter().filter_map(move |tile| {
        let (index,id) = tile.id.strip_prefix("review-grid-cover-")?.split_once('-')?;
        if index.parse::<usize>().is_err() || id.parse::<u64>().is_err() { return None; }
        let mut frame = tile.frame?;
        if let Some(footer) = grid.children.iter().find(|n| n.id.strip_prefix("review-grid-actions-") == Some(index)).and_then(|n| n.frame) {
            frame.height = frame.height.max(footer.y + footer.height - frame.y);
        }
        frame.x += grid.frame?.x;
        frame.y += grid.frame?.y;
        Some((id,frame))
    })
}

fn on_program(s: &Studio) -> Option<(Page, Option<&super::Profile>)> {
    let g = grid(s,true).or_else(|| grid(s,false))?;
    let target = Target::for_pair(g.id, g.set, g.pair)?;
    let profile = s.review_grids.get(g.id).and_then(|r| r.loaded.as_ref())
        .filter(|p| p.handle.eq_ignore_ascii_case(g.owner));
    let page = Page { set:g.id.to_owned(), owner:g.owner.to_owned(), layouts:target.layouts,
        posts:tiles(g.node).map(|(id,_)| id.to_owned()).collect() };
    Some((page,profile))
}

pub(in super::super) fn sync_player(s: &mut Studio) -> bool {
    let now = Instant::now();
    if s.review_monitor.checked.is_some_and(|last| now.duration_since(last) < Duration::from_millis(180)) { return false; }
    s.review_monitor.checked = Some(now);
    let Some(live) = &s.live else { return false };
    let playback = live.handle.review.clone();
    let current = on_program(s);
    let changed = s.review_monitor.page.as_ref() != current.as_ref().map(|(p,_)|p);
    let next = current.as_ref().and_then(|(page,profile)| {
        let profile = (*profile)?;
        let last = page.posts.last()?;
        let index = profile.posts.iter().position(|p| &p.id == last)?;
        Some(profile.posts.iter().skip(index+1).take(6))
    });
    let next_ids: Vec<_> = next.clone().into_iter().flatten().map(|p|p.id.clone()).collect();
    if changed || s.review_monitor.next_posts != next_ids {
        if changed && s.review_monitor.page.is_some() { playback.close(); }
        let mut requests = Vec::new();
        if let Some((page,profile)) = &current {
            for id in &page.posts {
                let details = profile.and_then(|p| p.posts.iter().find(|p| p.id == *id)).cloned();
                requests.push(Request {owner:page.owner.clone(), post:id.clone(), details});
            }
            for post in next.into_iter().flatten() {
                requests.push(Request {owner:page.owner.clone(),post:post.id.clone(),details:Some(post.clone())});
            }
        }
        s.review_monitor.cache.warm(requests);
        s.review_monitor.page = current.map(|(page,_)|page);
        s.review_monitor.next_posts = next_ids;
    }
    let status = playback.selected();
    let refresh = s.review_monitor.status != status;
    s.review_monitor.status = status;
    refresh || changed
}

fn click(s:&mut Studio, set:&str, id:&str) {
    let Some((page,profile)) = on_program(s) else { return };
    if page.set != set || !page.posts.iter().any(|p| p == id) { return; }
    let request = Request {owner:page.owner.clone(), post:id.to_owned(),
        details:profile.and_then(|p| p.posts.iter().find(|p| p.id == id)).cloned()};
    let playback = s.live.as_ref().unwrap().handle.review.clone();
    if let Some(token) = playback.begin(&page.set,&page.layouts,id) {
        s.review_monitor.cache.select(request, playback, token);
    }
}

pub(super) fn controls(s:&Studio, mut panel:El, target:&Target) -> El {
    let Some((page,profile)) = on_program(s) else { return panel };
    if page.set != target.set || page.layouts != target.layouts { return panel; }
    let active = s.live.as_ref().and_then(|l| l.handle.review.selected());
    for (index,id) in page.posts.into_iter().enumerate() {
        let set = target.set.clone();
        let selected = active.as_ref().is_some_and(|(post,_)| post == &id);
        let post = profile.and_then(|p| p.posts.iter().find(|p| p.id == id));
        let caption = post.map(|p| p.caption.as_str()).filter(|s| !s.is_empty());
        let label = caption.map(str::to_owned).unwrap_or_else(|| format!("Post {}",index + 1));
        let label = if selected { format!("Close · {label}") } else if let Some(views) = post.and_then(|p| p.views) {
            format!("{} views · {label}", super::metric(Some(views)))
        } else { format!("Play · {label}") };
        panel = panel.child(super::button(format!("review-play-{id}"), label, selected, move |s| click(s,&set,&id)));
    }
    if let Some((_,status)) = active {
        if !status.is_empty() { panel = panel.child(super::title(status,10.,550.,super::MUTED)); }
    }
    panel
}

pub(in super::super) fn monitor_tiles(s:&Studio, mut monitor:El, portrait:bool, width:f32, height:f32) -> El {
    let Some(live) = &s.live else { return monitor };
    if live.snapshot.previewing || live.reviewing.load(Ordering::Acquire) || live.guest_view.load(Ordering::Acquire) { return monitor; }
    let Some(g) = grid(s,portrait) else { return monitor };
    let project = &live.snapshot.project;
    if live.handle.review.selected().is_some() {
        if let Some([x,y,w,h]) = crate::review_playback::placement(project,g.layout_id) {
            return monitor.role("group").child(rune::el().key(format!("review-dismiss-{}",g.layout_id))
                .role("button").label("Back to grid").focusable(true)
                .absolute(x*width,y*height).size(w*width,h*height).on_press(|s:&mut Studio| {
                    if let Some(l) = &s.live { l.handle.review.close(); }
                }));
        }
        return monitor;
    }
    let canvas = &project.canvas;
    let output = if portrait { canvas.vertical } else { canvas.landscape };
    let transform = canvas.transform(g.set,g.layout);
    let sx = width / output.width as f32;
    let sy = height / output.height as f32;
    for (id,rect) in tiles(g.node) {
        let rect = transform.rect(rect);
        let (set,id) = (g.id.to_owned(),id.to_owned());
        monitor = monitor.role("group").child(rune::el().key(format!("review-tile-{}-{id}",g.layout_id))
            .role("button").label(format!("Play post {id}")).focusable(true)
            .absolute(rect.x as f32*sx,rect.y as f32*sy).size(rect.width as f32*sx,rect.height as f32*sy)
            .on_press(move |s:&mut Studio| click(s,&set,&id)));
    }
    monitor
}

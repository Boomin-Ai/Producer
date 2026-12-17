use anyhow::{ensure, Context, Result};
use producer_production_contract::{Content, Node, Set};

pub const SET: &str = "attention-is-currency";
pub const MAX_LINE: usize = 72;
const CARD: &str = "qa-question-card";
const LINES: [&str; 2] = ["question-line-1", "question-line-2"];

/// Fit the saved and controller-authored lines independently in each output.
/// Core Text can draw zero lines when the scaled card is shorter than the
/// original font's line height. Only change the prepared texture, never the set.
pub fn question_font_size(
    path: &str, text: &str, authored: f64, width: f64, height: f64,
) -> Result<Option<f64>> {
    let mut parts = path.rsplit('/');
    if !parts.next().is_some_and(|id| LINES.contains(&id)) || parts.next() != Some(CARD) {
        return Ok(None);
    }
    let size = authored.min(height * 0.8).max(6.);
    let measured = crate::headline::text_width(text, size)?.max(1.);
    Ok(Some((size * (0.9 * width / measured).min(1.)).max(6.)))
}

#[test]
fn question_text_fits_both_outputs_without_resizing_other_titles() -> Result<()> {
    let first = "aic-wide-frame/qa-question-card/question-line-1";
    let second = "aic-qa-frame/qa-question-card/question-line-2";
    let wide = question_font_size(first, "WHAT’S STOPPING YOU FROM", 58., 1155., 52.)?.unwrap();
    assert!((40.0..=41.6).contains(&wide));
    assert_eq!(question_font_size(second, "YOUR SHOW?", 58., 862., 75.)?, Some(58.));
    let long = "W".repeat(MAX_LINE);
    let fitted = question_font_size(second, &long, 64., 862., 75.)?.unwrap();
    assert!(crate::headline::text_width(&long, fitted)? <= 862.);
    assert_eq!(question_font_size("title/question-line-1", "", 48., 210., 36.)?, None);
    Ok(())
}

fn find<'a>(node: &'a Node, id: &str) -> Option<&'a Node> {
    if node.id == id { return Some(node); }
    node.children.iter().find_map(|child| find(child, id))
}

fn find_mut<'a>(node: &'a mut Node, id: &str) -> Option<&'a mut Node> {
    if node.id == id { return Some(node); }
    node.children.iter_mut().find_map(|child| find_mut(child, id))
}

pub fn question<'a>(set: &'a Set, layout: &str) -> Option<[&'a str; 2]> {
    let card = find(&set.layouts.get(layout)?.root, CARD)?;
    let line = |id| match &find(card, id)?.content {
        Content::Text { value, .. } => Some(value.as_str()),
        _ => None,
    };
    Some([line(LINES[0])?, line(LINES[1])?])
}

pub fn set_question(set: &mut Set, layout: &str, lines: &[String; 2]) -> Result<()> {
    let card = find_mut(&mut set.layouts.get_mut(layout).context("Layout unavailable")?.root, CARD)
        .context("This layout has no Q&A question")?;
    ensure!(lines.iter().any(|s| !s.trim().is_empty()), "Enter a question first");
    for ((id, line), preferred) in LINES.into_iter().zip(lines).zip([58., 64.]) {
        let label = line.split_whitespace().collect::<Vec<_>>().join(" ").to_uppercase();
        ensure!(label.chars().count() <= MAX_LINE && !label.chars().any(char::is_control),
            "Use up to {MAX_LINE} characters per line");
        let layer = find_mut(card, id).context("Question line unavailable")?;
        let rect = layer.frame.as_ref().context("Question line has no frame")?;
        let style = layer.style.as_mut().and_then(|style| style.text.as_mut())
            .context("Question line has no text style")?;
        let Content::Text { value, .. } = &mut layer.content else {
            anyhow::bail!("Question line is not text");
        };
        let measured = crate::headline::text_width(&label, preferred)?.max(1.);
        // Measure against the same system family, with room for the heavier display weight.
        style.font_size = preferred * (0.9 * rect.width / measured).clamp(0.2, 1.);
        *value = label;
    }
    Ok(())
}

/// Upgrade old AIC documents once. New sets declare their camera paths directly.
pub fn upgrade_camera_roles(set: &mut Set) {
    use producer_production_contract::camera_roles::CameraRole;
    if !set.camera_roles.is_empty() { return; }
    fn visit(node: &Node, path: String, roles: &mut std::collections::BTreeMap<String, CameraRole>) {
        let name = match node.id.as_str() {
            "host" | "promo-host" => Some("host"),
            "guest" => Some("guest"),
            _ => None,
        };
        if let Some(name) = name.filter(|_| matches!(node.content, Content::Source { .. })) {
            let role = roles.entry(name.into()).or_insert_with(|| CameraRole {
                label: if name == "host" { "Host" } else { "Guest" }.into(),
                paths: Default::default(), default_zoom_by_layout: Default::default(), adjustable_zoom: name == "host", follow_camera: true,
            });
            role.paths.insert(path.clone());
        }
        for child in &node.children { visit(child, format!("{path}/{}", child.id), roles); }
    }
    for layout in set.layouts.values() {
        visit(&layout.root, layout.root.id.clone(), &mut set.camera_roles);
    }
}

pub fn restore_legacy_camera_bindings(set: &mut Set, pair: &crate::model::SetLayoutPair) {
    for (id, role) in &set.camera_roles {
        let selected = [&pair.vertical, &pair.landscape].into_iter()
            .filter_map(|layout| set.layouts.get(layout)).chain(set.layouts.values())
            .find_map(|layout| match &find(&layout.root, id)?.content {
                Content::Source { source, .. } => Some(source.clone()),
                _ => None,
            });
        if let Some(source) = selected {
            for layout in set.layouts.values_mut() { role.assign(&mut layout.root, &source); }
        }
    }
}

extern "C" {
    fn nr_review_on_program() -> bool;
    fn nr_review_mix(dest: *mut f32, frames: usize, host: f64);
}

use producer_production_contract::capability::{ReviewAction, ReviewPlacement, TikTokReview};
use producer_production_contract::Rect;

pub const REVIEW_GRID: &str = "tiktok-review-grid";
pub const LEGACY_REVIEW_GRID: &str = "aic-brand-review-profile";

pub fn review_grid(node: &Node) -> bool {
    matches!(node.id.as_str(), REVIEW_GRID | LEGACY_REVIEW_GRID)
        && node.children.iter().any(|c| c.id == "review-grid-owner")
        && node.children.iter().any(|c| c.id == "review-grid-range")
}

/// Generated profile and post graphics are runtime content, separate from the authored revision.
pub fn strip_review_grids(set: &mut Set) {
    if let Some(review) = &set.tiktok_review {
        for id in review.layouts.keys() {
            if let Some(layout) = set.layouts.get_mut(id) {
                layout.root.children.retain(|node| !review_grid(node));
            }
        }
    }
}

fn legacy_review_placement(id: &str, set: &Set, name: &str) -> Option<ReviewPlacement> {
    if id != SET { return None; }
    let layout = set.layouts.get(name)?;
    let grid = layout.root.children.iter().find(|n| n.id == "aic-brand-review-data-slot")
        .and_then(|n| n.frame).or_else(|| {
            let w = f64::from(layout.width);
            let h = f64::from(layout.height);
            match name {
                "the-launch-room-vertical" => Some(Rect { x:w*0.066, y:h*0.57, width:w*0.868, height:h*0.33 }),
                "the-launch-room-landscape" => Some(Rect { x:w*0.55, y:h*0.14, width:w*0.40, height:h*0.72 }),
                _ => None,
            }
        })?;
    Some(ReviewPlacement { grid, player: None })
}

pub fn declare_tiktok_review(id: &str, set: &mut Set) {
    if id != SET || set.tiktok_review.is_some() { return; }
    let layouts: std::collections::BTreeMap<_, _> = set.layouts.keys().filter_map(|name|
        Some((name.clone(), legacy_review_placement(id, set, name)?))).collect();
    if !layouts.is_empty() {
        set.tiktok_review = Some(TikTokReview { version: 1, layouts, actions: ReviewAction::all() });
    }
}

pub fn review_placement(id: &str, set: &Set, layout: &str) -> Option<ReviewPlacement> {
    match &set.tiktok_review {
        Some(review) => review.layouts.get(layout).copied(),
        None => legacy_review_placement(id, set, layout),
    }
}

pub fn review_action(id: &str, set: &Set, action: ReviewAction) -> bool {
    set.tiktok_review.as_ref().map_or(id == SET, |r| r.actions.contains(&action))
}

pub fn review_panel_for(project: &crate::model::RoomProject, id: &str, layout_id: &str) -> Option<Rect> {
    let set = project.production.sets.get(id)?;
    let placement = review_placement(id, set, layout_id)?;
    let layout = set.layouts.get(layout_id)?;
    let panel = layout.root.children.iter().find(|n| review_grid(n))?;
    let frame = panel.frame?;
    let tile = panel.children.iter().find(|n| n.id.starts_with("review-grid-cover-0"))?.frame?;
    let rect = placement.player.unwrap_or(Rect {
        x: frame.x + tile.x, y: frame.y + tile.y,
        width: frame.width - tile.x - frame.width * 0.02,
        height: frame.height - tile.y - frame.height * 0.025,
    });
    Some(project.canvas.transform(set, layout).rect(rect))
}

pub fn review_panel(project: &crate::model::RoomProject, layout_id: &str) -> Option<Rect> {
    review_panel_for(project, &project.scene, layout_id)
}

// Program can cut to another set or layout before the operator window's next tick.
static REVIEW_TARGET: std::sync::RwLock<Option<(String, crate::model::SetLayoutPair)>> =
    std::sync::RwLock::new(None);

pub fn select_review_target(target: Option<(String, crate::model::SetLayoutPair)>) {
    *REVIEW_TARGET.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = target;
}

pub fn review_on_pair(id: &str, pair: &crate::model::SetLayoutPair) -> bool {
    review_playing() && REVIEW_TARGET.try_read().is_ok_and(|target|
        target.as_ref().is_some_and(|(set, layouts)| set == id && layouts == pair))
}

pub fn review_playing() -> bool {
    #[cfg(windows)] { win::playing() }
    #[cfg(not(windows))] unsafe { nr_review_on_program() }
}

pub fn mix_review(pcm: &mut [f32], host: f64) {
    #[cfg(windows)] win::mix(pcm);
    #[cfg(not(windows))] unsafe { nr_review_mix(pcm.as_mut_ptr(), pcm.len()/2, host) }
}

#[derive(Default, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
#[repr(C)]
pub struct ReviewTiming {
    selection: u64,
    rendered: [u64; 2],
    first_frame_micros: [u64; 2],
    audible_blocks: u64,
}

pub fn review_timing() -> ReviewTiming {
    extern "C" { fn nr_review_metrics(out: *mut ReviewTiming); }
    #[cfg(windows)] let timing=win::timing();
    #[cfg(not(windows))] let mut timing = ReviewTiming::default();
    #[cfg(not(windows))] unsafe { nr_review_metrics(&mut timing) }
    timing
}

#[cfg(windows)]
#[path="review_windows.rs"]
pub(crate) mod win;

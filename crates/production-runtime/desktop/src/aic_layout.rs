use anyhow::{ensure, Context, Result};
use producer_production_contract::{Content, Node, Set};

pub const SET: &str = "attention-is-currency";
pub const MAX_LINE: usize = 72;
const CARD: &str = "qa-question-card";
const LINES: [&str; 2] = ["question-line-1", "question-line-2"];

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

// The same camera role can appear in both orientations and in a global cue.
pub fn camera_role(node_id: &str) -> Option<&'static str> {
    match node_id {
        "host" | "promo-host" => Some("host"),
        "guest" => Some("guest"),
        _ => None,
    }
}

pub fn bind_camera_role(set: &mut Set, role: &str, source: &str) {
    fn visit(node: &mut Node, role: &str, source: &str) {
        if camera_role(&node.id) == Some(role) {
            if let Content::Source { source: current, .. } = &mut node.content {
                source.clone_into(current);
            }
        }
        for child in &mut node.children {
            visit(child, role, source);
        }
    }
    for layout in set.layouts.values_mut() {
        visit(&mut layout.root, role, source);
    }
}

pub fn restore_camera_roles(set: &mut Set, pair: &crate::model::SetLayoutPair) {
    for role in ["host", "guest"] {
        let selected = [&pair.vertical, &pair.landscape].into_iter()
            .filter_map(|id| set.layouts.get(id))
            .chain(set.layouts.values())
            .find_map(|layout| match &find(&layout.root, role)?.content {
                Content::Source { source, .. } => Some(source.clone()),
                _ => None,
            });
        if let Some(source) = selected {
            bind_camera_role(set, role, &source);
        }
    }
}

pub fn has_host(set: &Set, layout: &str) -> bool {
    set.layouts.get(layout).and_then(|layout| find(&layout.root, "host"))
        .is_some_and(|node| matches!(node.content, Content::Source { .. }))
}

extern "C" {
    fn nr_review_on_program() -> bool;
    fn nr_review_mix(dest: *mut f32, frames: usize, host: f64);
}

pub fn review_panel(project: &crate::model::RoomProject, layout_id: &str) -> Option<producer_production_contract::Rect> {
    let set = project.production.sets.get(SET)?;
    let layout = set.layouts.get(layout_id)?;
    let panel = layout.root.children.iter().find(|n| n.id == "aic-brand-review-profile")?;
    // Anchor the player to the post tiles. The account column, show header
    // and host camera stay visible in both orientations.
    let frame = panel.frame?;
    let tile = panel.children.iter().find(|n| n.id.starts_with("review-grid-cover-0"))?.frame?;
    let rect = producer_production_contract::Rect {
        x: frame.x + tile.x,
        y: frame.y + tile.y,
        width: frame.width - tile.x - frame.width * 0.02,
        height: frame.height - tile.y - frame.height * 0.025,
    };
    Some(project.canvas.transform(set, layout).rect(rect))
}

pub fn review_playing() -> bool {
    unsafe { nr_review_on_program() }
}

pub fn mix_review(pcm: &mut [f32], host: f64) {
    unsafe { nr_review_mix(pcm.as_mut_ptr(), pcm.len()/2, host) }
}

#[derive(Default, serde::Serialize)]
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
    let mut timing = ReviewTiming::default();
    unsafe { nr_review_metrics(&mut timing) }
    timing
}

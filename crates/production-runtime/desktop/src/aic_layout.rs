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

pub fn has_host(set: &Set, layout: &str) -> bool {
    set.layouts.get(layout).and_then(|layout| find(&layout.root, "host"))
        .is_some_and(|node| matches!(node.content, Content::Source { .. }))
}

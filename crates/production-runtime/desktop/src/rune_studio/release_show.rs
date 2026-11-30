//! Installed release notes and the artwork preview for available updates.
use super::*;
use crate::studio_presets::AuthoredStudio;
use producer_production_contract::{Content, Layout, Node, Paint};
use std::{io::Write, path::Path};

const VERSION: &str = env!("CARGO_PKG_VERSION");
#[derive(Default)]
pub(super) struct Viewer {
    pub open: bool,
}

#[derive(serde::Deserialize)]
struct Feature {
    icon: String,
    title: String,
    description: String,
}

fn features() -> &'static [Feature] {
    static FEATURES: std::sync::OnceLock<Vec<Feature>> = std::sync::OnceLock::new();
    FEATURES.get_or_init(|| {
        serde_json::from_str(include_str!("../../release-notes/latest.json"))
            .expect("bundled Producer release notes")
    })
}

fn write_version(base: &Path, value: &str) -> anyhow::Result<()> {
    std::fs::create_dir_all(base)?;
    let mut file = tempfile::NamedTempFile::new_in(base)?;
    file.write_all(value.as_bytes())?;
    file.persist(base.join("welcome-version"))?;
    Ok(())
}

fn upgraded(base: &Path, current: &str) -> anyhow::Result<bool> {
    let previous = match std::fs::read_to_string(base.join("welcome-version")) {
        Ok(value) => value,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            write_version(base, current)?;
            return Ok(false);
        }
        Err(e) => return Err(e.into()),
    };
    Ok(crate::native_update::version(&previous).zip(crate::native_update::version(current))
        .is_some_and(|(old, new)| old < new))
}

fn parse(bytes: &[u8]) -> Option<AuthoredStudio> {
    let studio: AuthoredStudio = serde_json::from_slice(bytes).ok()?;
    let segments = &studio.show.segments;
    if studio.show.set != "issues-with-producer" || segments.is_empty() || segments.len() > 16 {
        return None;
    }
    // The shell reader supports the release Set's framed text and solid panels.
    for seg in segments {
        for id in [&seg.landscape, &seg.vertical] {
            let layout = studio.set.layouts.get(id)?;
            if !(1..=4096).contains(&layout.width) || !(1..=4096).contains(&layout.height)
                || layout.root.children.len() > 128 { return None; }
            for node in &layout.root.children {
                let r = node.frame?;
                if r.x < 0. || r.y < 0. || r.width <= 0. || r.height <= 0.
                    || r.x + r.width > f64::from(layout.width) + 0.01
                    || r.y + r.height > f64::from(layout.height) + 0.01
                    || !node.children.is_empty() { return None; }
                match &node.content {
                    Content::Group => { fill(node)?; }
                    Content::Text { value, .. } if value.len() <= 1024 => {
                        let style = node.style.as_ref()?.text.as_ref()?;
                        if !(6.0..=512.0).contains(&style.font_size) { return None; }
                    }
                    _ => return None,
                }
            }
        }
    }
    Some(studio)
}

async fn published(version: &str) -> Option<AuthoredStudio> {
    crate::native_update::version(version)?;
    let client = reqwest::Client::builder().timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none()).build().ok()?;
    let res = client.get(format!("https://producer.dev/updates/shows/{version}.json"))
        .send().await.ok()?.error_for_status().ok()?;
    parse(&super::set_library::read_bounded(res, 512 * 1024).await.ok()?)
}

pub(super) fn load(version: String) -> mpsc::Receiver<Option<AuthoredStudio>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let episode = tokio::runtime::Builder::new_current_thread().enable_all().build()
            .ok().and_then(|rt| rt.block_on(published(&version)));
        let _ = tx.send(episode);
    });
    rx
}

impl Viewer {
    pub fn start(&mut self, base: &Path) {
        if upgraded(base, VERSION).unwrap_or(false) { self.enter(); }
    }

    pub fn enter(&mut self) {
        self.open = true;
    }
}

pub(super) fn close(s: &mut Studio) {
    s.release_show.open = false;
    if upgraded(&s.base, VERSION).unwrap_or(false) {
        if let Err(e) = write_version(&s.base, VERSION) { s.error = e.to_string(); }
    }
}

fn fill(node: &Node) -> Option<Color> {
    match node.style.as_ref()?.fill.as_ref()? {
        Paint::Solid { ink } => rune::color::hex(&ink.color).map(|c| c.alpha(ink.opacity as f32)),
        _ => None,
    }
}

pub(super) fn stage(layout: &Layout, scale: f32) -> El {
    let mut canvas = el().key("release-show-stage")
        .size(layout.width as f32 * scale, layout.height as f32 * scale)
        .fill(fill(&layout.root).unwrap_or(color(PANEL))).clip_rounded(8.);
    for node in &layout.root.children {
        let Some(rect) = node.frame else { continue };
        let cell = match &node.content {
            Content::Text { value, .. } => {
                let Some(t) = node.style.as_ref().and_then(|s| s.text.as_ref()) else { continue };
                text(value.clone()).font(TextStyle::new(t.font_size as f32 * scale, t.weight as f32))
                    .color(rune::color::hex(&t.ink.color).unwrap_or(color(TEXT)).alpha(t.ink.opacity as f32)).wrap()
            }
            Content::Group => el().fill(fill(node).unwrap_or(color(PANEL))),
            _ => continue,
        };
        canvas = canvas.child(cell.absolute(rect.x as f32 * scale, rect.y as f32 * scale)
            .size(rect.width as f32 * scale, rect.height as f32 * scale));
    }
    canvas
}

pub(super) fn overlay(width: f32, height: f32) -> El {
    let card_width = (width - 32.).clamp(1., 424.);
    let mut rows = col().w_full().px(18.);
    for (index, feature) in features().iter().enumerate() {
        if index > 0 {
            rows = rows.child(el().h(1.).w_full().fill(color(theme::SEAM)));
        }
        let copy = col().grow(1.).min_w(0.).gap(4.)
            .child(title(feature.title.clone(), 14., 650., TEXT))
            .child(text(feature.description.clone()).font(TextStyle::new(13., 450.))
                .color(color(MUTED)).wrap());
        rows = rows.child(row().w_full().py(12.).gap(12.)
            .child(el().size(30., 30.).radius(8.).center().fill(color(SURFACE))
                .child(panels::glyph(&feature.icon, 16., theme::TOOL_ICON)))
            .child(copy));
    }
    let header = row().w_full().items_center().gap(8.).px(18.).py(15.)
        .child(title("What’s new", 20., 700., TEXT).grow(1.))
        .child(title(format!("Producer {VERSION}"), 12., 500., MUTED));
    let divider = || el().h(1.).w_full().fill(color(theme::SEAM));
    let card = theme::overlay_surface(col()).key("release-welcome").w(card_width)
        .max_h((height - 32.).max(1.)).radius(12.).clip_rounded(12.)
        .shadow(10., 32., Color::BLACK.alpha(0.32))
        .role("dialog").label("What’s new in Producer").modal(true, close)
        .focus_return("release-show-replay")
        .child(header).child(divider())
        .child(rows.min_h(0.).scroll(Default::default()))
        .child(divider())
        .child(row().w_full().px(16.).py(10.).justify_end()
            .child(button("release-continue", "Done", true, close).px(16.)));
    el().key("release-backdrop").absolute(0., 0.).w_full().h_full().center()
        .fill(Color::BLACK.alpha(0.45)).child(card)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_show_starts_on_the_next_upgrade_and_replays_until_dismissed() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        assert!(!upgraded(p, "0.5.52").unwrap());
        assert!(!upgraded(p, "0.5.52").unwrap());
        assert!(upgraded(p, "0.5.53").unwrap());
        assert!(upgraded(p, "0.5.53").unwrap());
        write_version(p, "0.5.53").unwrap();
        assert!(!upgraded(p, "0.5.53").unwrap());
        assert!(!upgraded(p, "0.5.5").unwrap());
        assert!(upgraded(p, "0.6.0").unwrap());
    }

    #[test]
    fn release_notes_fit_over_the_desk_and_dismiss() {
        for (width, height) in [(1320., 820.), (410., 350.)] {
            let dir = tempfile::tempdir().unwrap();
            let mut studio = Studio::new(dir.path().into());
            studio.page = Page::Settings;
            let mut rt = rune::Runtime::new(studio, super::super::view,
                (width, height), rune::Env::default());
            rt.frame(0.);
            let (x, y) = rt.find("release-show-replay").unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.02);
            rt.frame(0.03);
            assert!(rt.find("shell-material").is_some());
            let ([left, top, w, h], _) = rt.presented("release-welcome").unwrap();
            assert!((w - (width - 32.).min(424.)).abs() <= 1.);
            assert!((180.0..=440.0).contains(&h) && h <= height - 30., "dialog height {h}");
            assert!((left - (width - w) / 2.).abs() <= 1.);
            assert!((top - (height - h) / 2.).abs() <= 1.);
            let (x,y) = rt.find("release-continue").unwrap();
            rt.pointer_down(x,y);
            rt.pointer_up(x,y);
            rt.frame(0.05);
            assert!(!rt.state.release_show.open);
        }
    }
}

//! Read-only Show viewer in the app shell. A chapter selection never takes a studio to air.
use super::*;
use crate::studio_presets::AuthoredStudio;
use producer_production_contract::{Content, Layout, Node, Paint};
use std::{io::Write, path::Path};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const BUNDLED_VERSION: &str = "0.5.52";
use crate::studio_presets::RELEASE_EPISODE as EPISODE;

#[derive(Default)]
pub(super) struct Viewer {
    pub open: bool,
    chapter: usize,
    episode: Option<AuthoredStudio>,
    loading: Option<mpsc::Receiver<Option<AuthoredStudio>>>,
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
        self.chapter = 0;
        self.episode = (VERSION == BUNDLED_VERSION).then(|| parse(EPISODE)).flatten();
        self.loading = Some(load(VERSION.into()));
    }

    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.loading else { return false };
        match rx.try_recv() {
            Ok(Some(episode)) if self.chapter == 0 => { self.episode = Some(episode); }
            Err(mpsc::TryRecvError::Empty) => return false,
            _ => {}
        }
        self.loading = None;
        true
    }
}

pub(super) fn close(s: &mut Studio) {
    s.release_show.open = false;
    s.release_show.loading = None;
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

pub(super) fn view(s: &Studio, width: f32, height: f32) -> El {
    let pad = if width < 700. { 14. } else { 28. };
    let mut sheet = col().key("release-welcome").role("dialog").label("What's new in Producer")
        .w_full().h_full().padding(pad).gap(10.).fill(color(BG)).modal(true, close)
        .child(row().w_full().items_center().gap(8.)
            .child(title(format!("Welcome to v{VERSION}"), 22., 700., TEXT).grow(1.))
            .child(button("release-continue", "Continue to Producer", true, close)));
    if let Some(studio) = &s.release_show.episode {
        let segments = &studio.show.segments;
        let segment = &segments[s.release_show.chapter];
        let mut chapters = row().key("release-chapters").w_full().gap(5.);
        for (index, chapter) in segments.iter().enumerate() {
            chapters = chapters.child(button(format!("release-chapter-{}", chapter.id), &chapter.title,
                index == s.release_show.chapter, move |s| s.release_show.chapter = index).self_start());
        }
        let w = (width - pad * 2.).max(1.);
        let h = (height - pad * 2. - 84.).max(1.);
        let layout = &studio.set.layouts[if w < h { &segment.vertical } else { &segment.landscape }];
        let scale = (w / layout.width as f32).min(h / layout.height as f32);
        sheet = sheet.child(el().min_h(0.).grow(1.).w_full().center().child(stage(layout, scale)))
            .child(chapters.scroll_x());

    } else {
        sheet = sheet.child(col().w_full().grow(1.).center().gap(10.)
            .child(title("Issues with Producer", 32., 720., TEXT))
            .child(title("Release episodes will appear here when published.", 14., 450., MUTED)));
    }
    sheet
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
    fn release_show_chapters_switch_authored_layouts_without_a_live_studio() {
        let mut s = Studio::new(PathBuf::new());
        s.release_show.open = true;
        s.release_show.episode = Some(parse(EPISODE).unwrap());
        let mut rt = rune::Runtime::new(s, |s, _| view(s, 800., 500.), (800., 500.), rune::Env::default());
        rt.frame(0.);

        {
            use rune::render::{Gpu, Offscreen, Renderer, OFFSCREEN_FORMAT};
            rt.settle_all(); rt.frame(0.15);
            let gpu = Gpu::headless();
            let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
            let target = Offscreen::new(&gpu.device, 800, 500);
            renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut rt);
            rune::render::write_png(std::path::Path::new("/tmp/producer-review-welcome.png"), 800, 500, &target.read(&gpu.device)).unwrap();
        }
        let (x,y) = rt.find("release-chapter-fix").unwrap();
        rt.pointer_down(x,y); rt.pointer_up(x,y); rt.frame(0.05);
        assert_eq!(rt.state.release_show.chapter, 1);
        assert!(rt.find("release-show-stage").is_some());
        assert!(rt.state.live.is_none());
    }
}

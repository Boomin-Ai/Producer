use super::*;
use crate::model::{RoomProject, SetLayoutPair};
use anyhow::{ensure, Context, Result};
use producer_production_contract::{Content, Layout, Node, Role, Set, Source};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

mod catalogue;
pub(super) mod studios;

const LINE: u32 = 0x263747;

#[derive(Default, Clone, Copy, PartialEq)]
enum Collection {
    Gallery,
    #[default]
    Installed,
    Shows,
    Flat,
    Spatial,
    Motion,
    Downloads,
    Published,
}

impl Collection {
    fn shelves(self) -> Option<&'static [&'static [catalogue::Template]]> {
        use catalogue::{FLAT, MIX, MOTION, SPATIAL};
        match self {
            Self::Gallery => Some(&[FLAT, SPATIAL, MOTION]),
            Self::Flat => Some(&[FLAT]),
            Self::Spatial => Some(&[SPATIAL]),
            Self::Motion => Some(&[MOTION]),
            Self::Downloads => Some(&[&[MIX]]),
            Self::Installed | Self::Shows | Self::Published => None,
        }
    }
}

#[derive(Default)]
pub(super) struct Library {
    pub(super) open: bool,
    downloaded: BTreeSet<String>,
    download: Option<mpsc::Receiver<Result<String>>>,
    pending: Option<(PathBuf, String, bool, mpsc::Receiver<serde_json::Value>)>,
    other: studios::OtherStudios,
    collection: Collection,
    filter: TextEdit,
    publisher: TextEdit,
    fetched: Option<String>,
    entries: Vec<Publication>,
    previews: BTreeMap<String, rune::Image>,
    images: Option<rune::ImageCache>,
    edition: BTreeMap<&'static str, rune::Image>,
    local: BTreeMap<&'static str, rune::Image>,
    loading: Option<mpsc::Receiver<Result<Update>>>,
    notice: String,
    starter_matches: std::cell::RefCell<
        Option<(
            crate::model::ProductionDocument,
            BTreeMap<&'static str, bool>,
        )>,
    >,
    posters: std::cell::RefCell<super::layout_posters::LayoutPosters>,
}

#[derive(Deserialize)]
struct Publication {
    #[serde(default)]
    sha256: String,
    slug: String,
    title: String,
    description: String,
    layout_count: usize,
    preview_url: Option<String>,
}

enum Update {
    Catalog(String, Vec<Publication>),
    Preview(String, Vec<u8>),
}

macro_rules! poster {
    ($id:literal) => {
        (
            $id,
            include_bytes!(concat!("../../starter-sets/previews/", $id, ".jpg")).as_slice(),
        )
    };
}
const POSTERS: &[(&str, &[u8])] = &[
    poster!("atmosphere"),
    poster!("atmosphere-aerie"),
    poster!("meridian-avenue"),
    #[cfg(debug_assertions)]
    poster!("astrarium"),
    poster!("classic"),
    poster!("classic-host"),
    poster!("classic-landscape"),
    poster!("classic-opening"),
    poster!("classic-screen-share"),
    poster!("useful-information-landscape"),
    poster!("useful-information-focus-host"),
    poster!("useful-information-focus-cohost"),
    poster!("useful-information-interview"),
    poster!("useful-information-screen-share"),
    poster!("useful-information-follow"),
    poster!("useful-information-opening"),
    poster!("layout-family-landscape"),
    poster!("layout-family-duo"),
    poster!("layout-family-interview"),
    poster!("layout-family-content"),
    poster!("layout-family-inset"),
    poster!("layout-family-opening"),
    poster!("layout-family-closing"),
    poster!("my-first-million"),
    poster!("mfm-opening"),
    poster!("mfm-conversation"),
    poster!("mfm-interview"),
    poster!("mfm-focus-shaan"),
    poster!("mfm-focus-sam"),
    poster!("mfm-screen-share"),
    poster!("mfm-follow"),
];

macro_rules! layout {
    ($set:literal, $id:literal) => {
        (
            concat!($set, "/", $id),
            include_bytes!(concat!(
                "../../starter-studios/layouts/",
                $set,
                "/",
                $id,
                ".jpg"
            ))
            .as_slice(),
        )
    };
}
const STARTER_LAYOUTS: &[(&str, &[u8])] = &[
    layout!("classic", "landscape"),
    layout!("classic", "vertical"),
    layout!("classic", "opening-landscape"),
    layout!("classic", "opening-vertical"),
    layout!("classic", "host-landscape"),
    layout!("classic", "host-vertical"),
    layout!("classic", "screen-share-landscape"),
    layout!("classic", "screen-share-vertical"),
    layout!("atmosphere-aerie", "landscape"),
    layout!("atmosphere-aerie", "vertical"),
    layout!("atmosphere-aerie", "blue-hour-landscape"),
    layout!("atmosphere-aerie", "blue-hour-vertical"),
    layout!("atmosphere-aerie", "presenter-landscape"),
    layout!("atmosphere-aerie", "presenter-vertical"),
    layout!("clips-studio", "landscape"),
    layout!("clips-studio", "vertical"),
    layout!("clips-studio", "host-landscape"),
    layout!("clips-studio", "host-vertical"),
    layout!("pilot-studio", "landscape"),
    layout!("pilot-studio", "vertical"),
    layout!("pilot-studio", "host-landscape"),
    layout!("pilot-studio", "host-vertical"),
    layout!("game-show-studio", "landscape"),
    layout!("game-show-studio", "vertical"),
];

pub(super) fn open(s: &mut Studio) {
    if s.live.is_none() || s.editor.is_some() || s.room_transition.is_some() {
        return;
    }
    s.set_library.open = true;
    browse(s);
}

pub(super) fn finish_install(s: &mut Studio) -> bool {
    if let Some(rx) = &s.set_library.download {
        let result = rx.try_recv();
        if !matches!(result, Err(mpsc::TryRecvError::Empty)) {
            s.set_library.download = None;
            match result {
                Ok(Ok(id)) => {
                    s.set_library.downloaded.insert(id);
                    s.set_library.load_download_art();
                    s.set_library.collection = Collection::Downloads;
                    s.set_library.filter = Default::default();
                    s.set_library.notice = "Saved on this Mac. Choose a set to prepare it.".into();
                }
                Ok(Err(e)) => s.set_library.notice = e.to_string(),
                Err(_) => s.set_library.notice = "Download interrupted".into(),
            }
            return true;
        }
    }
    let Some((_, _, _, rx)) = &s.set_library.pending else {
        return false;
    };
    let result = rx.try_recv();
    if matches!(result, Err(mpsc::TryRecvError::Empty)) {
        return false;
    }
    let (root, id, show, _) = s.set_library.pending.take().unwrap();
    let Some(live) = s.live.as_mut().filter(|l| l.handle.root == root) else {
        return true;
    };
    match result {
        Ok(v) if v["ok"] == true => {
            live.accept_snapshot(live.handle.snapshot(), s.desk_ui.switching());
            s.set_library.notice = "Added to this studio".into();
            if (s.set_library.open || s.editor.as_ref().is_some_and(|e| e.picker))
                && live.snapshot.project.production.sets.contains_key(&id)
            {
                catalogue::select(s, &id, show);
            }
        }
        Ok(v) => {
            s.set_library.notice = v["error"]
                .as_str()
                .unwrap_or("Could not add this set")
                .into()
        }
        Err(_) => s.set_library.notice = "Studio closed during install".into(),
    }
    true
}

pub(super) fn browse(s: &mut Studio) {
    s.set_library.downloaded = catalogue::downloads(&s.base);
    s.set_library.load_download_art();
    if s.set_library.download.is_none() {
        s.set_library.notice.clear();
    }
    // A picker opened from Edit needs the studio's saved sets. Browsing
    // from the toolbar starts with the packaged collection when available.
    s.set_library.collection = if s.set_library.open && !s.set_library.edition.is_empty() {
        Collection::Gallery
    } else {
        Collection::Installed
    };
    s.set_library.filter = TextEdit::default();
    studios::refresh(s);
}

impl Library {
    fn load_download_art(&mut self) {
        if self.downloaded.contains(catalogue::MIX.id) {
            if let Some(images) = &self.images {
                self.local.entry(catalogue::MIX.id)
                    .or_insert_with(|| images.load(catalogue::MIX_PREVIEW));
            }
        }
    }

    fn shelf_count(&self, shelf: &[catalogue::Template]) -> usize {
        shelf.iter().filter(|t| self.edition.contains_key(t.id)).count()
    }

    fn new_shows<'a>(&'a self, project: &'a RoomProject) -> impl Iterator<Item=&'static catalogue::Template> + 'a {
        catalogue::templates().filter(move |t| t.show.is_some() && self.edition.contains_key(t.id)
            && project.entry_show_for_set(&t.destination(project)).is_none())
    }

    pub(super) fn switch_error(&mut self, error: String) {
        self.other.notice = error;
    }

    pub fn setup(&mut self, wake: Waker) {
        self.posters.get_mut().wake = Some(wake.clone());
        let images = rune::ImageCache::new(wake);
        self.local = POSTERS
            .iter()
            .chain(STARTER_LAYOUTS)
            .map(|(id, bytes)| (*id, images.load(*bytes)))
            .collect();
        self.edition.clear();
        if let Some(root) = catalogue::root() {
            for item in catalogue::templates() {
                let dir = root.join(item.id);
                if dir.join("room/room.json").is_file() && dir.join("set/set.json").is_file() {
                    let path = dir.join("preview.jpg");
                    if path.symlink_metadata().is_ok_and(|m| m.is_file() && m.len() <= 4 * 1024 * 1024) {
                        if let Ok(bytes) = std::fs::read(&path) {
                            self.edition.insert(item.id, images.load_scaled(bytes, 640., 1.));
                        }
                    }
                }
            }
        }
        self.images = Some(images);
    }

    fn bundled_layout(
        &self,
        project: &RoomProject,
        id: &str,
        layout: &str,
    ) -> Option<&rune::Image> {
        let (key, image) = self
            .local
            .get_key_value(format!("{id}/{layout}").as_str())?;
        let mut cache = self.starter_matches.borrow_mut();
        if cache
            .as_ref()
            .is_none_or(|(doc, _)| !std::ptr::eq(&**doc, &*project.production))
        {
            *cache = Some((project.production.clone(), BTreeMap::new()));
        }
        let (_, matches) = cache.as_mut()?;
        let original = matches.entry(*key).or_insert_with(|| {
            let Some(stock) = crate::studio_presets::stock_sets().get(id) else {
                return false;
            };
            project
                .production
                .sets
                .get(id)
                .is_some_and(|set| stock_layout_matches(stock, set, layout))
        });
        original.then_some(image)
    }

    pub(super) fn shot_image(
        &self,
        live: &Live,
        id: &str,
        set: &producer_production_contract::Set,
        draft: Option<(Instant, u64)>,
        landscape: &str,
        width: f32,
        height: f32,
    ) -> Option<El> {
        self.layout_image(
            &live.handle.root,
            &live.snapshot.project,
            id,
            set,
            draft,
            landscape,
            width,
            height,
        )
    }

    pub(super) fn layout_image(
        &self,
        studio: &std::path::Path,
        project: &crate::model::RoomProject,
        id: &str,
        set: &producer_production_contract::Set,
        draft: Option<(Instant, u64)>,
        landscape: &str,
        width: f32,
        height: f32,
    ) -> Option<El> {
        let layout = set.layouts.get(landscape)?;
        if draft.is_none() {
            if let Some(image) = self.bundled_layout(project, id, landscape) {
                return Some(if image.size().is_some() {
                    el().size(width, height)
                        .clip_rounded(4.)
                        .pixels_fit(image.pixels(), SurfaceFit::Fit)
                } else {
                    layout_fallback(project, set, landscape, layout, width, height)
                });
            }
        }
        if !id.is_empty() {
            let max_dimension = if width.max(height) > 288. { 576 } else { 288 };
            if let Some(pixels) = self.posters.borrow_mut().request(
                studio,
                project,
                id,
                set,
                landscape,
                draft,
                max_dimension,
            ) {
                return Some(
                    el().size(width, height)
                        .clip_rounded(4.)
                        .pixels_fit(&pixels, SurfaceFit::Fit),
                );
            }
        }

        if draft.is_none() && !crate::studio_presets::stock_sets().contains_key(id) {
            let shot = landscape.strip_suffix("-landscape").unwrap_or(landscape);
            let key = match (id, shot) {
                ("my-first-million", "landscape") => "mfm-conversation".to_owned(),
                ("my-first-million", _) => format!("mfm-{shot}"),
                _ => format!("{id}-{shot}"),
            };
            if let Some(image) = self
                .local
                .get(key.as_str())
                .filter(|image| image.size().is_some())
            {
                return Some(
                    el().size(width, height)
                        .clip_rounded(4.)
                        .pixels_fit(image.pixels(), SurfaceFit::Fit),
                );
            }
        }
        Some(layout_fallback(
            project, set, landscape, layout, width, height,
        ))
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = self.posters.get_mut().poll() | self.other.poll();
        while let Some(rx) = &self.loading {
            match rx.try_recv() {
                Ok(Ok(Update::Catalog(handle, entries))) => {
                    self.fetched = Some(handle);
                    self.entries = entries;
                    changed = true;
                }
                Ok(Ok(Update::Preview(slug, bytes))) => {
                    if let Some(cache) = &self.images {
                        self.previews
                            .insert(slug, cache.load_scaled(bytes, 640., 1.));
                    }
                    changed = true;
                }
                Ok(Err(error)) => {
                    self.notice = error.to_string();
                    self.loading = None;
                    changed = true;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.loading = None;
                    changed = true;
                }
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        changed
    }
}

fn valid_segment(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 80
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn publisher_handle(value: &str) -> Option<String> {
    let value = value.trim().to_ascii_lowercase();
    let handle = value.strip_prefix('@').unwrap_or(&value);
    let handle = handle.strip_prefix("https://").unwrap_or(handle);
    let handle = if let Some(path) = handle.strip_prefix("producer.dev/") {
        path.split('/').next()?
    } else {
        handle
    };
    valid_segment(handle).then(|| handle.to_owned())
}

pub(super) async fn read_bounded(mut response: reqwest::Response, limit: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len() + chunk.len() <= limit,
            "Publication response exceeds its size limit"
        );
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

async fn fetch(handle: String, tx: &mpsc::Sender<Result<Update>>) -> Result<()> {
    #[derive(Deserialize)]
    struct Profile {
        handle: String,
        sets: Vec<Publication>,
    }

    let client = crate::boomin_account::http()?;
    let base = format!(
        "{}/v1/connect/producer/{handle}",
        crate::boomin::DEFAULT_BOOMIN_API_ROOT
    );
    let response = client
        .get(&base)
        .send()
        .await
        .context("Couldn’t reach producer.dev")?;
    ensure!(response.status() != 404, "No publisher found for @{handle}");
    ensure!(
        response.status().is_success(),
        "Producer.dev could not load this collection"
    );
    let profile: Profile = serde_json::from_slice(&read_bounded(response, 512 * 1024).await?)?;
    ensure!(
        profile.handle == handle,
        "The publisher changed. Search for it again."
    );
    let mut entries = profile.sets;
    entries.retain(|entry| valid_segment(&entry.slug));
    let preview_ids: Vec<_> = entries
        .iter()
        .filter(|p| p.preview_url.is_some())
        .map(|p| p.slug.clone())
        .collect();
    tx.send(Ok(Update::Catalog(handle, entries)))?;
    let mut pending = tokio::task::JoinSet::new();
    let mut slugs = preview_ids.into_iter();
    loop {
        while pending.len() < 4 {
            let Some(slug) = slugs.next() else { break };
            let client = client.clone();
            let url = format!("{base}/sets/{slug}/preview");
            pending.spawn(async move {
                let response = client.get(url).send().await.ok()?.error_for_status().ok()?;
                let data = read_bounded(response, 2 * 1024 * 1024).await.ok()?;
                Some((slug, data))
            });
        }
        match pending.join_next().await {
            Some(Ok(Some((id, bytes)))) => tx.send(Ok(Update::Preview(id, bytes)))?,
            Some(_) => {}
            None => break,
        }
    }
    Ok(())
}

fn load(s: &mut Studio) {
    let library = &mut s.set_library;
    let Some(handle) = publisher_handle(&library.publisher.text) else {
        library.notice = "Enter a publisher’s @handle or Producer.dev profile URL.".into();
        return;
    };
    library.fetched = None;
    library.entries.clear();
    library.previews.clear();
    library.notice.clear();
    let (tx, rx) = mpsc::channel();
    library.loading = Some(rx);
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(anyhow::Error::from)
            .and_then(|rt| rt.block_on(fetch(handle, &tx)));
        if let Err(error) = result {
            let _ = tx.send(Err(error));
        }
    });
}

fn collection(s: &mut Studio, choice: Collection) {
    s.set_library.collection = choice;
    s.set_library.filter = TextEdit::default();
    if s.set_library.download.is_none() {
        s.set_library.notice.clear();
    }
}

fn stock_layout_matches(stock: &Set, current: &Set, id: &str) -> bool {
    // Check the selected layout and the Set properties that affect its pixels.
    stock
        .layouts
        .get(id)
        .is_some_and(|original| current.layouts.get(id) == Some(original))
        && stock.output_graphs.get(id) == current.output_graphs.get(id)
        && stock.graphs == current.graphs
        && stock.canvas_fit == current.canvas_fit
        && stock.theme == current.theme
        && stock.participant_inputs == current.participant_inputs
}

fn layout_summary(project: &RoomProject, set: &Set, id: &str, root: &Node) -> String {
    fn has_text(node: &Node) -> bool {
        matches!(&node.content, Content::Text { value, .. } if !value.trim().is_empty())
            || node.children.iter().any(has_text)
    }
    let mut counts = [0; 5];
    let sources: BTreeSet<_> = crate::set_slots::for_layout(project, set, id)
        .into_iter()
        .map(|slot| slot.source)
        .collect();
    for source in sources {
        let kind = match project.production.sources.get(&source) {
            Some(Source::Live {
                role: Role::HostCamera,
            }) => 0,
            Some(Source::Live { role: Role::Guest }) => 1,
            Some(Source::Live { role: Role::Screen }) => 2,
            Some(Source::Player { .. }) => 3,
            Some(Source::Graphics { .. }) => 4,
            _ => continue,
        };
        counts[kind] += 1;
    }
    let kinds = [
        ("Host", "cameras"),
        ("Guest", "guests"),
        ("Screen", "screens"),
        ("Media", "media sources"),
        ("Graphics", "graphics sources"),
    ];
    let labels: Vec<_> = counts
        .iter()
        .zip(kinds)
        .filter_map(|(&count, (name, plural))| match count {
            0 => None,
            1 => Some(name.to_owned()),
            _ => Some(format!("{count} {plural}")),
        })
        .collect();
    match labels.len() {
        0 if has_text(root) => "Title card".into(),
        0 => "Composition".into(),
        1 | 2 => labels.join(" + "),
        _ => format!("{} sources", counts.iter().sum::<usize>()),
    }
}

fn layout_fallback(
    project: &RoomProject,
    set: &Set,
    id: &str,
    layout: &Layout,
    width: f32,
    height: f32,
) -> El {
    let labeled = width >= 72. && height >= 36.;
    let span = (height * if labeled { 0.34 } else { 0.57 })
        .min(width * 0.5)
        .min(24.);
    let scale = span / layout.width.max(layout.height).max(1) as f32;
    let canvas = el()
        .size(layout.width as f32 * scale, layout.height as f32 * scale)
        .radius(2.)
        .border(1., color(theme::GRIP))
        .fill(color(SURFACE));
    let mut preview = col().items_center().gap(5.).child(canvas);
    if labeled {
        preview = preview.child(
            title(
                layout_summary(project, set, id, &layout.root),
                10.,
                550.,
                MUTED,
            )
            .max_w(width - 10.),
        );
    }
    el().size(width, height)
        .clip_rounded(4.)
        .fill(color(theme::ROW))
        .center()
        .child(preview)
}

fn artwork(width: f32, image: Option<&rune::Image>, fallback: El) -> El {
    let height = width * 9. / 16.;
    let preview = el()
        .size(width, height)
        .clip_rounded(1.)
        .fill(color(0x12232e));
    if let Some(image) = image.filter(|image| image.size().is_some()) {
        preview.pixels_fit(image.pixels(), SurfaceFit::Fill)
    } else {
        preview.child(fallback)
    }
}

fn card(
    key: String,
    name: &str,
    subtitle: String,
    action: &str,
    image: El,
    width: f32,
    active: bool,
    press: impl Fn(&mut Studio) + 'static,
) -> El {
    col()
        .key(key)
        .role("button")
        .label(format!("{action} {name}"))
        .help(format!("{action} {name}"))
        .focusable(true)
        .w(width)
        .clip_rounded(10.)
        .radius(10.)
        .border(1., color(if active { 0x63b6a3 } else { LINE }))
        .fill(color(PANEL))
        .hover_fill(color(theme::GRIP_HOVER))
        .child(image)
        .child(
            col()
                .padding(11.)
                .gap(4.)
                .child(
                    row()
                        .items_center()
                        .gap(8.)
                        .child(title(name, 14., 650., TEXT).grow(1.))
                        .child(title(action, 11., 620., MINT)),
                )
                .child(title(subtitle, 11., 500., MUTED)),
        )
        .on_press(press)
}

fn placeholder(width: f32, glyph: &str) -> El {
    el().size(width, width * 9. / 16.)
        .center()
        .child(rune::icon(glyphs::glyph(glyph), 29.).color(color(0x557787)))
}

pub(super) fn view(s: &Studio, width: f32, current: &str) -> El {
    let library = &s.set_library;
    let project = &s.live.as_ref().unwrap().snapshot.project;
    let wide = width >= 800.;
    let width = if wide { width - 185. } else { width };
    let mut tabs = if wide {
        col()
            .w(184.)
            .padding(12.)
            .gap(4.)
            .fill(color(PANEL))
            .scroll(Default::default())
    } else {
        row().gap(4.).px(10.).scroll_x()
    };
    let mut section = "";
    for (label, key, choice, group) in [
        ("Gallery", "gallery", Collection::Gallery, "COLLECTIONS"),
        ("2D sets", "flat", Collection::Flat, ""),
        ("3D sets", "spatial", Collection::Spatial, ""),
        ("Motion", "motion", Collection::Motion, ""),
        ("This studio", "installed", Collection::Installed, "LIBRARY"),
        ("Shows", "shows", Collection::Shows, ""),
        ("Downloads", "downloads", Collection::Downloads, ""),
        (
            "Discover",
            "published",
            Collection::Published,
            "PRODUCER.DEV",
        ),
    ] {
        if library.edition.is_empty() && matches!(choice, Collection::Gallery | Collection::Flat | Collection::Spatial | Collection::Motion) {
            continue;
        }
        if wide && !group.is_empty() {
            tabs = tabs
                .child(el().h(9.))
                .child(title(group, 10., 650., MUTED).px(8.).h(18.));
        }
        let selected = library.collection == choice;
        if selected {
            section = label;
        }
        let mut item = row()
            .key(format!("library-{key}"))
            .role("button")
            .label(label)
            .focusable(true)
            .focus_ring(2., 1., color(MINT))
            .items_center()
            .gap(7.)
            .px(9.)
            .h(32.)
            .radius(6.)
            .hover_fill(color(theme::GRIP_HOVER))
            .child(title(label, 13., 610., if selected { MINT } else { TEXT }))
            .on_press(move |s: &mut Studio| collection(s, choice));
        if wide {
            item = item.w_full().child(el().grow(1.));
            let count = match choice {
                Collection::Gallery => Some(library.edition.len()),
                Collection::Downloads => Some(library.downloaded.len()),
                Collection::Flat => Some(library.shelf_count(catalogue::FLAT)),
                Collection::Spatial => Some(library.shelf_count(catalogue::SPATIAL)),
                Collection::Motion => Some(library.shelf_count(catalogue::MOTION)),
                Collection::Shows => Some(project.production.shows.len() + library.new_shows(project).count()),
                _ => None,
            };
            if let Some(n) = count {
                item = item.child(title(n.to_string(), 11., 580., MUTED));
            }
        }
        tabs = tabs.child(if selected {
            item.fill(color(theme::TRACK_SELECTED))
        } else {
            item
        });
    }
    let heading = row()
        .items_center()
        .gap(10.)
        .px(18.)
        .h(54.)
        .fill(color(PANEL))
        .child(title("Sets and shows", 19., 670., TEXT).grow(1.).min_w(0.))
        .child(button(
            "library-back",
            if library.open {
                "Done"
            } else {
                "Back to editor"
            },
            false,
            |s| {
                if s.set_library.open {
                    s.set_library.open = false
                } else {
                    super::editor::back_to_editor(s)
                }
            },
        ));
    let published = library.collection == Collection::Published;
    let search = if published {
        row()
            .gap(6.)
            .items_center()
            .child(
                field("library-publisher", &library.publisher, |s| {
                    &mut s.set_library.publisher
                })
                .grow(1.)
                .placeholder("@publisher or producer.dev profile", color(MUTED))
                .on_submit(|s: &mut Studio, _| load(s)),
            )
            .child(button("library-load", "Browse", false, load))
    } else {
        field("library-search", &library.filter, |s| {
            &mut s.set_library.filter
        })
        .placeholder(
            match library.collection {
                Collection::Gallery => "Find a set or show",
                Collection::Shows => "Find a show",
                _ => "Find a set",
            },
            color(MUTED),
        )
        .max_w(300.)
    };
    // Three cards per collection keep paired show buttons aligned and the
    // motion pieces together on the last row of a wide gallery.
    let columns = if width >= 1190. && library.collection.shelves().is_none() {
        4
    } else if width >= 758. {
        3
    } else if width >= 490. {
        2
    } else {
        1
    };
    let card_width = ((width - 44. - 12. * (columns - 1) as f32) / columns as f32).max(1.);
    let mut cards = Vec::new();
    let mut status = String::new();
    if published {
        if let Some(handle) = &library.fetched {
            for entry in &library.entries {
                let page = format!("https://producer.dev/{handle}/set/{}", entry.slug);
                let meta = if entry.description.trim().is_empty() {
                    format!("@{handle} · {} layouts · Producer.dev", entry.layout_count)
                } else {
                    format!("@{handle} · {}", entry.description)
                };
                let tile = artwork(
                    card_width,
                    library.previews.get(&entry.slug),
                    placeholder(card_width, "panels"),
                );
                let web = card(
                    format!("published-set-{}", entry.slug),
                    &entry.title,
                    meta,
                    "Web ↗",
                    tile,
                    card_width,
                    false,
                    move |s| {
                        if std::process::Command::new("/usr/bin/open")
                            .arg(&page)
                            .spawn()
                            .is_err()
                        {
                            s.set_library.notice =
                                "Couldn’t open the publication in your browser.".into();
                        }
                    },
                );
                let mut tile = col().w(card_width).gap(5.).child(web);
                if let Some(id) = catalogue::port(&entry.sha256) {
                    let (h, key, hash) = (handle.clone(), entry.slug.clone(), entry.sha256.clone());
                    let saved = library.downloaded.contains(id);
                    tile = tile.child(
                        button(
                            format!("get-{key}"),
                            if saved { "Prepare" } else { "Download" },
                            saved,
                            move |s| {
                                if saved {
                                    catalogue::prepare(s, id)
                                } else {
                                    catalogue::download(s, h.clone(), key.clone(), hash.clone())
                                }
                            },
                        )
                        .disabled(library.download.is_some()),
                    );
                } else {
                    tile = tile.child(title("Web version only", 11., 500., MUTED));
                }
                cards.push(tile);
            }
            if cards.is_empty() {
                status = format!("@{handle} has no public sets.");
            }
        } else if library.loading.is_some() {
            status = "Loading published sets…".into();
        } else if library.notice.is_empty() {
            status = "Browse a creator’s public sets on Producer.dev.".into();
        }
    } else if let Some(shelves) = library.collection.shelves() {
        let query = library.filter.text.trim().to_lowercase();
        for item in shelves.iter().copied().flatten() {
            let id = item.id;
            if library.collection == Collection::Downloads && !library.downloaded.contains(id) {
                continue;
            }
            let download = library.collection == Collection::Downloads;
            let image = if download { library.local.get(id) } else { library.edition.get(id) };
            if image.is_none() || (!studios::matches(item.title, &query)
                && !item.use_case.to_lowercase().contains(&query)
                && !item.show.is_some_and(|name| studios::matches(name, &query))) {
                continue;
            }
            let key = if download { id.to_owned() } else { item.destination(project) };
            let ready = project.production.sets.contains_key(&key);
            let mut entry = card(
                format!("template-{id}"),
                item.title,
                item.use_case.into(),
                if ready { "Prepare" } else { "Add set" },
                artwork(card_width, image, placeholder(card_width, "panels")),
                card_width,
                project.mounted_set.as_ref() == Some(&key),
                move |s| if download { catalogue::prepare(s, id) } else { catalogue::add(s, item, false) },
            );
            if let Some(show) = item.show {
                entry = col().w(card_width).gap(5.).child(entry)
                    .child(button(format!("template-run-{id}"),format!("Show · {show}"),false,
                        move |s| catalogue::add(s,item,true)));
            }
            cards.push(entry);
        }
        if library.collection == Collection::Downloads
            && library.downloaded.contains("atmosphere")
            && "atmosphere".contains(&query)
        {
            cards.push(card(
                "saved-weather".into(),
                "Atmosphere",
                "Weather · Native forecast layouts".into(),
                "Prepare",
                artwork(card_width, library.local.get("atmosphere"), el()),
                card_width,
                false,
                |s| catalogue::prepare(s, "atmosphere"),
            ));
        }
        if cards.is_empty() {
            status = if library.collection == Collection::Downloads && query.is_empty() {
                "No downloads yet. Choose Discover to browse creators."
            } else {
                "No matching sets."
            }
            .into();
        }
    } else if library.collection == Collection::Shows {
        let filter = library.filter.text.trim().to_lowercase();
        for item in library.new_shows(project) {
            let Some(name) = item.show else { continue };
            if !studios::matches(name, &filter) && !studios::matches(item.title, &filter) { continue; }
            cards.push(card(
                format!("edition-show-{}",item.id), name, format!("Includes {}",item.title), "Add show",
                artwork(card_width,library.edition.get(item.id),placeholder(card_width,"panels")),
                card_width, false, move |s| catalogue::add(s,item,true),
            ));
        }
        for (id, show) in project.production.shows.iter() {
            let label = crate::model::set_label(id);
            if !label.to_lowercase().contains(&filter) {
                continue;
            }
            let Some(set) = project.production.sets.get(&show.set) else {
                continue;
            };
            let Some(first) = project.show_entry_segment(id) else {
                continue;
            };
            let pair = SetLayoutPair {
                landscape: first.landscape.clone(),
                vertical: first.vertical.clone(),
            };
            let image = library
                .shot_image(
                    s.live.as_ref().unwrap(),
                    &show.set,
                    set,
                    None,
                    &pair.landscape,
                    card_width,
                    card_width * 9. / 16.,
                )
                .unwrap_or_else(|| placeholder(card_width, "panels"));
            let detail = format!(
                "{} · {} {}",
                crate::model::set_label(&show.set),
                show.segments.len(),
                if show.segments.len() == 1 {
                    "segment"
                } else {
                    "segments"
                }
            );
            let selected = super::editor::ControllerSelection::new(
                project.active_scene.clone(),
                show.set.clone(),
                pair,
                Some(id.clone()),
            );
            cards.push(card(
                format!("prepare-show-{id}"),
                &label,
                detail,
                "Prepare show",
                image,
                card_width,
                false,
                move |s| {
                    if s.editor.is_some() {
                        super::editor::close(s);
                    }
                    if s.editor.is_none() {
                        s.set_library.open = false;
                        s.set_selection = Some(selected.clone());
                        s.send(RoomCommand::Workspace {
                            command: WorkspaceCommand::Activate {
                                panel: PanelId::Controls,
                            },
                        });
                    }
                },
            ));
        }
        if cards.is_empty() {
            status = "No shows match your search.".into();
        }
    } else {
        let filter = library.filter.text.trim().to_lowercase();
        let mut sets: Vec<_> = project
            .production
            .sets
            .iter()
            .filter(|(id, _)| id.as_str() != "room-scene")
            .collect();
        sets.sort_by_key(|(id, _)| (id.as_str() != current, crate::model::set_label(id)));
        for (id, set) in sets {
            let edition_id = id.strip_prefix("edition-").unwrap_or(id);
            let included = project.authored_designs.contains_key(id) && library.edition.contains_key(edition_id);
            let poster = if included { library.edition.get(edition_id) } else { library.local.get(id.as_str()) };
            // An existing custom Set may share the Dev starter's name.
            #[cfg(debug_assertions)]
            let poster =
                poster.filter(|_| id != "astrarium" || set == crate::starter_sets::astrarium());
            let bundled = included || POSTERS.iter().any(|(name, _)| name == id) || id == "useful-information";
            let label = crate::model::set_label(id);
            if !studios::matches(&label, &filter) {
                continue;
            }
            let pair = project.default_set_selection(id);
            let height = card_width * 9. / 16.;
            let image = if let Some(image) = poster.filter(|image| image.size().is_some()) {
                artwork(card_width, Some(image), el())
            } else {
                library
                    .shot_image(
                        s.live.as_ref().unwrap(),
                        id,
                        set,
                        None,
                        &pair.landscape,
                        card_width,
                        height,
                    )
                    .unwrap_or_else(|| placeholder(card_width, "panels"))
            };
            let source = if bundled { "Producer" } else { "This studio" };
            let count = project.set_layout_choices(id).len();
            let detail = if count == 1 {
                "1 layout".into()
            } else {
                format!("{count} layouts")
            };
            let subtitle = if project.mounted_set.as_ref() == Some(id) {
                format!("Mounted · {detail}")
            } else if id == current {
                format!("Editing · {source} · {detail}")
            } else {
                format!("{source} · {detail}")
            };
            let id = id.clone();
            let owner = id.clone();
            let related = project
                .production
                .shows
                .iter()
                .filter(|(_, show)| show.set == owner);
            let template = id == "useful-information";
            let entry = card(
                format!("select-{id}"),
                &label,
                subtitle,
                if library.open { "Prepare" } else { "Edit" },
                image,
                card_width,
                project.mounted_set.as_ref() == Some(&id) || id == current,
                move |s| {
                    if s.set_library.open {
                        catalogue::prepare(s, &id)
                    } else {
                        super::editor::open_selection(s, id.clone(), pair.clone())
                    }
                },
            );
            let entry = if template {
                col().w(card_width).child(entry).child(button(
                    "clone-podcast-set",
                    "Clone starter set",
                    false,
                    |s| {
                        s.send(RoomCommand::CloneSet {
                            id: "useful-information".into(),
                        });
                    },
                ))
            } else {
                entry
            };
            let mut stack = col().w(card_width).gap(4.).child(entry);
            if library.open {
                let key = owner.clone();
                stack = stack.child(button(
                    format!("design-{key}"),
                    "Edit set",
                    false,
                    move |s| {
                        let pair = s
                            .live
                            .as_ref()
                            .unwrap()
                            .snapshot
                            .project
                            .default_set_selection(&key);
                        editor::open_selection(s, key.clone(), pair);
                        if s.editor.is_some() {
                            s.set_library.open = false;
                        }
                    },
                ));
            }
            for (show_id, show) in related {
                let Some(first) = project.show_entry_segment(show_id) else {
                    continue;
                };
                let selection = super::editor::ControllerSelection::new(
                    project.active_scene.clone(),
                    show.set.clone(),
                    SetLayoutPair {
                        landscape: first.landscape.clone(),
                        vertical: first.vertical.clone(),
                    },
                    Some(show_id.clone()),
                );
                let label = format!(
                    "Prepare {} · {} segments",
                    crate::model::set_label(show_id),
                    show.segments.len()
                );
                stack = stack.child(button(
                    format!("related-show-{show_id}"),
                    label,
                    false,
                    move |s| {
                        if s.editor.is_some() {
                            super::editor::close(s);
                        }
                        if s.editor.is_none() {
                            s.set_library.open = false;
                            s.set_selection = Some(selection.clone());
                            s.send(RoomCommand::Workspace {
                                command: WorkspaceCommand::Activate {
                                    panel: PanelId::Controls,
                                },
                            });
                        }
                    },
                ));
            }
            cards.push(stack);
        }
        if cards.is_empty() {
            status = "No sets match your search.".into();
        }
    }
    let mut list = col()
        .key(if published {
            "published-grid"
        } else {
            "installed-grid"
        })
        .w_full()
        .padding(20.)
        .gap(12.);
    let other = (library.collection == Collection::Installed)
        .then(|| studios::links(s, card_width))
        .flatten();
    if other.is_some() && cards.is_empty() {
        status.clear();
    }
    if !status.is_empty() {
        list = list.child(title(status, 13., 500., MUTED));
    }
    if !library.notice.is_empty() {
        list = list.child(title(&library.notice, 13., 500., TEXT).wrap());
    }
    let mut cards = cards.into_iter();
    loop {
        let Some(first) = cards.next() else { break };
        let mut line = row().gap(12.).child(first);
        for next in cards.by_ref().take(columns - 1) {
            line = line.child(next);
        }
        list = list.child(line);
    }
    if let Some(links) = other {
        list = list.child(links);
    }
    let hint = match library.collection {
        Collection::Gallery => "Choose a set to control it live, or a show for a timed run.",
        Collection::Flat => "Camera, interviews and screen sharing. Each set includes a timed show.",
        Collection::Spatial => "Explore the stage in Set Controls or prepare its camera cues as a show.",
        Collection::Motion => "Prepare a motion set and adjust its look in Set Controls.",
        Collection::Downloads => "Saved on this Mac and available offline.",
        Collection::Published => {
            "Find a creator by handle. Download compatible sets or open the original on the web."
        }
        Collection::Shows => "Choose a rundown to prepare it in Set Controls.",
        Collection::Installed => "Sets saved with this studio.",
    };
    let toolbar = col()
        .gap(6.)
        .px(20.)
        .py(12.)
        .child(
            row()
                .items_center()
                .flex_wrap()
                .gap(8.)
                .child(title(section, 22., 670., TEXT).grow(1.))
                .child(search.min_w(180.).grow(1.)),
        )
        .child(title(hint, 12., 510., MUTED).wrap());
    let content = col()
        .w(0.)
        .grow(1.)
        .min_w(0.)
        .min_h(0.)
        .child(toolbar)
        .child(
            col()
                .key(format!("library-scroll-{section}"))
                .grow(1.)
                .h(0.)
                .min_h(0.)
                .w_full()
                .child(list)
                .scroll(Default::default()),
        );
    let root = col()
        .instant_changes()
        .key("set-library")
        .role("dialog")
        .label("Sets and shows")
        .w_full()
        .h_full()
        .min_h(0.)
        .fill(color(BG))
        .child(heading)
        .child(el().h(1.).w_full().fill(color(theme::SEAM)));
    let body = row().h(0.).grow(1.).min_h(0.).w_full();
    if wide {
        root.child(
            body.child(tabs)
                .child(el().w(1.).h_full().fill(color(theme::SEAM)))
                .child(content),
        )
    } else {
        root.child(tabs).child(body.child(content))
    }
}

#[cfg(test)]
mod starter_preview_tests {
    use super::*;
    use crate::studio_presets::Starter;
    use image::GenericImageView;

    #[test]
    fn every_starter_layout_has_its_own_oriented_preview() {
        let posters: BTreeMap<_, _> = STARTER_LAYOUTS.iter().copied().collect();
        let mut used = std::collections::BTreeSet::new();
        for starter in Starter::ALL {
            let mut project = crate::model::RoomProject::demo();
            starter.apply(&mut project).unwrap();
            let id = &project.scene;
            for (layout_id, layout) in &project.production.sets[id].layouts {
                let key = format!("{id}/{layout_id}");
                let Some(bytes) = posters.get(key.as_str()) else {
                    assert!(
                        matches!(
                            key.as_str(),
                            "classic/discussion-landscape" | "classic/discussion-vertical"
                        ),
                        "Missing {key}"
                    );
                    assert_eq!(
                        layout_summary(
                            &project,
                            &project.production.sets[id],
                            layout_id,
                            &layout.root
                        ),
                        "Host + 2 guests"
                    );
                    continue;
                };
                let (w, h) = image::load_from_memory(bytes).unwrap().dimensions();
                assert!(
                    (w as f64 / h as f64 - layout.width as f64 / layout.height as f64).abs() < 0.01,
                    "{key}"
                );
                assert!(used.insert(*bytes), "Reused image for {key}");
            }
        }
        assert_eq!(used.len(), posters.len());
    }

    #[test]
    fn a_shot_edit_keeps_the_other_starter_posters() {
        let stock = &crate::studio_presets::stock_sets()["classic"];
        let mut edited = stock.clone();
        edited
            .layouts
            .get_mut("host-landscape")
            .unwrap()
            .root
            .children
            .clear();
        assert!(stock_layout_matches(stock, &edited, "landscape"));
        assert!(!stock_layout_matches(stock, &edited, "host-landscape"));
    }

    #[test]
    fn classic_fallbacks_summarize_actual_sources_in_the_requested_layout() {
        let mut project = RoomProject::demo();
        Starter::Classic.apply(&mut project).unwrap();
        let set = &project.production.sets["classic"];
        for (id, label) in [
            ("landscape", "Host + Guest"),
            ("host-landscape", "Host"),
            ("opening-landscape", "Title card"),
            ("screen-share-vertical", "Host + Screen"),
            ("discussion-landscape", "Host + 2 guests"),
        ] {
            assert_eq!(
                layout_summary(&project, set, id, &set.layouts[id].root),
                label
            );
        }
    }
}

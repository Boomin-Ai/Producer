//! Assets is one shared browser. Rows are mounted only while visible and
//! skimming uses the thumbnail strip, never the Monitor or its audio clock.
use super::*;
mod dragging;
pub(super) mod motion;
mod media;
mod menus;
mod preview;
mod transition;
pub(super) fn transition_swatch(s:&Studio,name: &'static str, w:f32,h:f32) -> El {
    transition::tile(s,name,w,h,true).unwrap_or_else(||preview::swatch(if name=="Blur" {"Blur Transition"} else {name},w,h,8,false))
}
pub(in crate::rune_studio) use dragging::{asset_overlay, cancel_asset_drag};
pub(super) use dragging::{
    cursor, drop_status, is_drag_current, preset_target, start_drag, target_preset,
};

pub(super) fn apply(s: &mut Studio, name: &str, at: u64) {
    s.nle.end_source();
    if let Some(t) = motion::resolve(s, name) {
        titles::place_composition(s, t, at);
        return;
    }
    match name {
        "Aerie" | "Meridian" | "Orbit" | "Beacon" | "Chapter" | "Lower third" | "Headline" | "Caption" | "Label" | "Sticker" | "Title" | "Adjustment" => {
            titles::preset(s, name, at)
        }
        _ => inspector::apply_preset(s, name),
    }
}
pub(super) fn source_inspector(s: &Studio, _width: f32) -> Option<El> {
    let n = &s.nle;
    let id = n.source_id()?;
    let a = n.edit.assets.get(id)?;
    let (start, duration) = n.marked_range(id);
    let key = id.to_string();
    let here = key.clone();
    let reveal = key.clone();
    let relink = key.clone();
    Some(
        col()
            .w_full()
            .gap(8.)
            .padding(8.)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .gap(6.)
                    .child(glyph(if a.video { "clip" } else { "waveform" }, 15., MINT))
                    .child(title(a.name.clone(), 14., 650., TEXT).grow(1.)),
            )
            .child(title(
                format!(
                    "{} · {}",
                    if a.video {
                        format!("{} × {}", a.width, a.height)
                    } else {
                        "Audio".into()
                    },
                    timecode(a.frames, n.edit.fps)
                ),
                11.,
                500.,
                GRAY,
            ))
            .child(title(
                format!(
                    "{} – {}",
                    timecode(start, n.edit.fps),
                    timecode(start + duration, n.edit.fps)
                ),
                11.,
                500.,
                TEXT,
            ))
            .child(
                row()
                    .w_full()
                    .gap(4.)
                    .scroll_x()
                    .child(chip("mark-in", "Mark in", false, |s| s.nle.mark(true)))
                    .child(chip("mark-out", "Mark out", false, |s| s.nle.mark(false))),
            )
            .child(button("src-append", "Append range", false, move |s| {
                insert(s, &key, true)
            }))
            .child(button("src-place", "At playhead", false, move |s| {
                insert(s, &here, false)
            }))
            .child(titles::caption_button(s, a))
            .child(button("src-reveal", "Reveal original", false, move |s| {
                s.nle.reveal(Some(&reveal))
            }))
            .child(
                button("src-relink", "Relink…", false, move |s| {
                    s.nle.dialog = Some(crate::nle::Dialog::Relink(relink.clone()))
                })
                .help("Choose the same media file. Producer checks its content hash."),
            )
            .child(button("src-done", "Back to timeline", false, |s| {
                s.nle.end_source()
            })),
    )
}
pub(super) fn source_ruler(s: &Studio, width: f32, h: f32) -> El {
    let n = &s.nle;
    let dur = n.monitored_edit().duration().max(1);
    let Some(id) = n.source_id() else { return el() };
    let (start, len) = n.marked_range(id);
    let map = |t: u64| width * t as f32 / dur as f32;
    let mut strip = el()
        .size(width, h)
        .key("source-ruler")
        .clip_rounded(0.)
        .fill(color(CANVAS))
        .on_drag(|s: &mut Studio, d, _| {
            if !s.nle.source_preview() || d.cancelled() {
                return;
            }
            let f = ((d.x / d.w.max(1.)).clamp(0., 1.) as f64
                * s.nle.monitored_edit().duration() as f64) as u64;
            if d.phase == Phase::Up {
                s.nle.seek(f)
            } else {
                s.nle.scrub(f)
            }
        });
    let count = (width / 88.).ceil().clamp(1., 32.) as u64;
    for i in 0..count {
        if let Some(p) = tracks::thumbnail(s, id, dur * i / count) {
            strip = strip.child(
                el().absolute(width * i as f32 / count as f32, 14.)
                    .size(width / count as f32, (h - 24.).clamp(20., 83.))
                    .pixels_fit(&p, SurfaceFit::Fill),
            );
        }
    }
    strip
        .child(
            el().absolute(map(start), 5.)
                .size(map(len), 3.)
                .fill(color(MINT)),
        )
        .child(
            el().absolute(map(n.position), 0.)
                .size(2., h)
                .fill(color(HEAD)),
        )
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
enum Layout {
    #[default]
    Grid,
    List,
    Strip,
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
enum Sort {
    #[default]
    Name,
    Duration,
    Used,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum Filter {
    #[default]
    All,
    Recordings,
    Video,
    Audio,
    Images,
    Used,
    Unused,
    Offline,
    Transcript,
}

enum Menu {
    Tools,
    Display,
    Sort,
    Filter,
    Item(String),
}

#[derive(Default)]
pub(in crate::rune_studio) struct State {
    layout: Layout,
    sort: Sort,
    large: bool,
    filter: Filter,
    open_take: Option<u64>,
    menu: Option<Menu>,
    skim: Option<(String, f32)>,
    hover_preview: Option<(&'static str, Instant)>,
    hover_motion: Option<(String, Instant)>,
    transition_demo: Option<transition::Preview>,
    motion_page: usize,
    selection: Vec<String>,
    drag: Option<dragging::Held>,
    results: std::cell::RefCell<Option<media::Results>>,
}

const GROUPS: &[(&str, &[&str])] = &[
    ("Media", &[]),
    ("Text", &["Title", "Headline", "Label"]),
    ("Captions", &["Caption"]),
    ("Graphics", &["Aerie", "Meridian", "Orbit", "Beacon", "Chapter", "Lower third", "Label", "Sticker"]),
    ("Effects", &["Blur", "Sharpen", "Vignette"]),
    (
        "Transitions",
        &[
            "Dissolve",
            "Wipe",
            "Dip",
            "Slide",
            "Zoom",
            "Flash",
            "Blur Transition",
        ],
    ),
    (
        "Filters",
        &[
            "Mono", "Cool", "Warm", "Vivid", "Punch", "Fade", "Lift", "Noir", "Teal", "Dream",
        ],
    ),
    ("Adjustments", &["Adjustment"]),
    (
        "Templates",
        &["Lower third", "Headline", "Caption", "Sticker", "Label"],
    ),
];

#[derive(Clone, Copy)]
struct Geometry {
    cols: usize,
    width: f32,
    height: f32,
    image_w: f32,
    image_h: f32,
    list: bool,
    // Carry the resolved panel view into virtual rows. The last manually
    // chosen browser layout may differ from a saved dock's Filmstrip view.
    strip: bool,
}

fn geometry(available: f32, state: &State, preset: bool) -> Geometry {
    let list = state.layout == Layout::List;
    let grid = state.layout == Layout::Grid || (preset && !list);
    let min = if state.large { 158. } else { 98. };
    let cols = if grid {
        ((available + 7.) / (min + 7.)).floor().clamp(1., 10.) as usize
    } else {
        1
    };
    let width = ((available + 7.) / cols as f32 - 7.).floor().max(1.);
    let image_w = if list {
        (width * 0.34).min(if state.large { 82. } else { 60. })
    } else {
        width
    };
    let image_h = if !grid && !list {
        if state.large {
            76.
        } else {
            51.
        }
    } else {
        (image_w * 9. / 16.).round().clamp(27., 155.)
    };
    let height = image_h + if list { 2. } else { 21. };
    Geometry {
        cols,
        width,
        height,
        image_w,
        image_h,
        list,
        strip: !grid && !list,
    }
}

pub(super) fn browser(s: &Studio, width: f32, height: f32) -> El {
    let n = &s.nle;
    let u = &n.ui;
    let bin = &u.assets;
    let available = (width - 16.).max(1.);
    let is_media = u.library == 0;
    let mut panel = col()
        .w_full()
        .h_full()
        .min_w(0.)
        .min_h(0.)
        .padding(7.)
        .gap(6.)
        .key("timeline-assets")
        .instant_changes()
        .role("group")
        .label("Assets")
        .disabled(n.reviewed().is_some())
        .on_drop_files(import_files);
    if s.header_label(PanelId::Assets) {
        panel = panel.child(title("Assets", 14., 620., TEXT));
    }
    panel = panel.child(menus::header(s, available));
    if is_media && height >= 120. {
        panel = panel.child(menus::filter_bar(s, available));
    } else if u.library == 2 {
        panel = panel.child(
            row()
                .w_full()
                .gap(4.)
                .scroll_x()
                .child(chip("import-captions", "Import SRT / VTT", false, |s| {
                    s.nle.dialog = Some(crate::nle::Dialog::ImportCaptions(s.nle.edit.revision))
                }))
                .child(
                    chip("export-captions", "Export…", false, |s| {
                        s.nle.dialog = Some(crate::nle::Dialog::ExportCaptions(s.nle.edit.revision))
                    })
                    .disabled(!n.edit.titles.iter().any(|t| t.kind == "caption")),
                ),
        );
    }
    let g=geometry(available,&State{
        layout:menus::effective_layout(s),
        large:bin.large || s.expanded_view(PanelId::Assets),
        ..Default::default()
    },!is_media);
    let filter = u.query.text.trim().to_lowercase();
    let body = if is_media {
        media::rows(s, g, &filter)
    } else {
        preview::presets(s, g, &filter)
    };
    panel = panel.child(
        col()
            .key(if is_media && bin.filter == Filter::Recordings {
                format!("asset-takes-{:?}",bin.open_take)
            } else { "asset-list".to_owned() })
            .min_h(0.)
            .h(0.)
            .grow(1.)
            .w_full()
            .scroll(Default::default())
            .child(body),
    );
    if is_media && bin.selection.len() > 1 {
        panel = panel.child(media::batch_actions(s));

    }
    if matches!(bin.menu, Some(Menu::Tools)) {
        panel = panel.child(menus::tools(s, available));
    }
    panel
}

fn empty(s: &Studio, media: bool) -> El {
    let n = &s.nle;
    let first = media && n.edit.assets.is_empty();
    let msg = if first {
        "Drop media here"
    } else if n.ui.favorite_only {
        "No favorites here"
    } else if media {
        "No matching media"
    } else {
        "No matching presets"
    };
    let mut body = col()
        .w_full()
        .padding(10.)
        .gap(6.)
        .items_center()
        .child(glyph(if media { "folder" } else { "clip" }, 24., MUTED))
        .child(title(msg, 12., 550., TEXT));
    if !first {
        body = body.child(chip("assets-reset", "Clear filters", false, |s| {
            let u = &mut s.nle.ui;
            u.query = TextEdit::default();
            u.favorite_only = false;
            u.assets.filter = Filter::All;
            u.assets.open_take = None;
        }));
    }
    body
}

#[cfg(test)]
mod tests;

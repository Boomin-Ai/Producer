//! Local replay desk. Browsing and trimming never touches the program or the NLE playhead.
use super::*;
use crate::clips::{File, Saved, Status};
use crate::workspace::PanelView;
use producer_production_contract::editorial::Op;
use std::collections::BTreeMap;

mod player;

type Selection = (u128, usize);
type Poster = (PathBuf, Option<i64>);
type Decoded = (Poster, Option<rune::Pixels>);
#[derive(Default)]
pub(in crate::rune_studio) struct Desk {
    selected: Option<Selection>,
    player: Option<player::Player>,
    trimming: bool,
    trim: Trim,
    posters: BTreeMap<PathBuf, Option<rune::Pixels>>,
    still: Option<Decoded>,
    decoding: Option<mpsc::Receiver<Decoded>>,
    pending: Option<Append>,
    notice: String,
}

#[derive(Clone, Copy)]
struct Trim {
    head: i64,
    tail: i64,
    cursor: i64,
}
impl Default for Trim {
    fn default() -> Self {
        Self {
            head: 0,
            tail: i64::MAX,
            cursor: -1,
        }
    }
}
impl Trim {
    fn bounded(self, duration: i64) -> Self {
        let duration = duration.max(1);
        let head = self.head.clamp(0, duration - 1);
        Self {
            head,
            tail: self.tail.clamp(head + 1, duration),
            cursor: if self.cursor < 0 {
                duration / 2
            } else {
                self.cursor.min(duration)
            },
        }
    }
    fn frames(self, fps: u32, frames: u64, duration: i64) -> Option<(u64, u64)> {
        if duration <= 0 || frames == 0 || fps == 0 {
            return None;
        }
        let t = self.bounded(duration);
        let frame = |ms: i64| {
            (ms as u64)
                .saturating_mul(u64::from(fps))
                .saturating_add(500)
                / 1000
        };
        let start = frame(t.head).min(frames - 1);
        let end = if t.tail == duration {
            frames
        } else {
            frame(t.tail).clamp(start + 1, frames)
        };
        Some((start, end - start))
    }
}

fn files(st: &Status) -> impl Iterator<Item = (Selection, &Saved, &File)> {
    st.recent.iter().flat_map(|clip| {
        clip.files
            .iter()
            .enumerate()
            .map(move |(i, file)| ((clip.id, i), clip, file))
    })
}
fn selected(st: &Status, key: Option<Selection>) -> Option<(Selection, &Saved, &File)> {
    files(st)
        .find(|(id, _, _)| Some(*id) == key)
        .or_else(|| files(st).next())
}
/// Publish follows the Clips panel when both are showing the library.
pub(in crate::rune_studio) fn current(s: &Studio) -> Option<(&Saved, &File)> {
    let (_, clip, file) = selected(status(s)?, s.clip_desk.selected)?;
    Some((clip, file))
}

fn status(s: &Studio) -> Option<&Status> {
    Some(&s.live.as_ref()?.clip_view.as_ref()?.0)
}

// A single background decode at a time. The bin keeps only small posters and
// one larger still. If the cursor moves while busy, skip intermediate seeks.
pub(in crate::rune_studio) fn decode((path, seek): &Poster) -> Option<rune::Pixels> {
    if !path.is_file() {
        return None;
    }
    let mut cmd = std::process::Command::new(crate::nle::ffmpeg());
    cmd.args([
        "-v",
        "error",
        "-nostdin",
        "-protocol_whitelist",
        "file",
        "-threads",
        "1",
    ]);
    if let Some(ms) = seek {
        cmd.args(["-ss", &format!("{:.3}", *ms as f64 / 1000.)]);
    }
    let size = if seek.is_some() {
        "scale=960:540"
    } else {
        "scale=240:135"
    };
    let output = cmd
        .arg("-i")
        .arg(path)
        .args([
            "-an",
            "-frames:v",
            "1",
            "-filter_threads",
            "1",
            "-vf",
            &format!("{size}:force_original_aspect_ratio=decrease"),
            "-threads",
            "1",
            "-c:v",
            "png",
            "-f",
            "image2pipe",
            "pipe:1",
        ])
        .output()
        .ok()?;
    let bitmap = image::load_from_memory(&output.stdout).ok()?.to_rgba8();
    let pixels = rune::Pixels::new();
    pixels.set(bitmap.width(), bitmap.height(), bitmap.into_raw());
    Some(pixels)
}
impl Desk {
    fn editing(&self, key: Selection) -> bool {
        self.trimming && self.selected == Some(key)
    }
    fn range(&self, key: Selection) -> Trim {
        if self.selected == Some(key) {
            self.trim
        } else {
            Trim::default()
        }
    }
}

// A companion to a Clips shelf. Reuse its private decode and selection, without
// taking an additional monitor or attaching a frame to an Assistant message.
pub(in crate::rune_studio) fn context(s: &Studio, w: f32, available: f32) -> Option<El> {
    if s.compact_view(PanelId::Clips) {
        return None;
    }
    let desk = &s.clip_desk;
    let (key, saved, file) = selected(status(s)?, desk.selected)?;
    let trim = desk.range(key).bounded(file.duration_ms);
    let h = (w * 9. / 16.).min(available - 55.);
    if h < 76. {
        return None;
    }
    Some(
        col()
            .key("assistant-clip")
            .w(w)
            .gap(frame::GAP)
            .child(el().h(1.).fill(color(theme::SEAM)))
            .child(
                row()
                    .items_center()
                    .gap(frame::GAP)
                    .child(title("Selected clip", 11., 540., MUTED).grow(1.))
                    .child(title(stamp(trim.tail - trim.head), 11., 550., MINT)),
            )
            .child(poster(s, file, w, h, true))
            .child(title(&saved.name, 12., 620., TEXT).help_when_truncated(&saved.name)),
    )
}

fn next(st: &Status, d: &Desk, view: PanelView) -> Option<Poster> {
    let (key, _, f) = selected(st, d.selected)?;
    if view == PanelView::Compact && !d.editing(key) {
        return None;
    }
    let trim = d.range(key);
    let ms = trim
        .bounded(f.duration_ms)
        .cursor
        .min(f.duration_ms.saturating_sub(40).max(0));
    if !d
        .still
        .as_ref()
        .is_some_and(|((p, seek), _)| p == &f.path && *seek == Some(ms))
    {
        return Some((f.path.clone(), Some(ms)));
    }
    if view != PanelView::Gallery {
        return None;
    }
    files(st)
        .find(|(_, _, f)| !d.posters.contains_key(&f.path))
        .map(|(_, _, f)| (f.path.clone(), None))
}
#[cfg(all(debug_assertions, target_os = "macos"))]
pub(in crate::rune_studio) fn posters_ready(s: &Studio) -> bool {
    status(s).is_some_and(|st| next(st, &s.clip_desk, s.panel_view(PanelId::Clips)).is_none())
}
pub(in crate::rune_studio) fn poll(s: &mut Studio) -> bool {
    let mut changed = complete_append(s) | player::poll(s);
    let Some(live) = s.live.as_ref() else {
        return changed;
    };
    if !live
        .snapshot
        .project
        .workspace
        .panel_mounted(PanelId::Clips)
    {
        return changed;
    }
    let Some((st, _)) = &live.clip_view else {
        return changed;
    };
    let view = s.panel_view(PanelId::Clips);
    let d = &mut s.clip_desk;
    if let Some(worker) = &d.decoding {
        match worker.try_recv() {
            Ok(((path, None), image)) => {
                d.posters.insert(path, image);
                if d.posters.len() > 200 {
                    d.posters
                        .retain(|p, _| files(st).any(|(_, _, f)| &f.path == p));
                }
            }
            Ok(still) => d.still = Some(still),
            Err(mpsc::TryRecvError::Empty) => return changed,
            Err(_) => {}
        }
        d.decoding = None;
        changed = true;
    }
    if view != PanelView::Gallery {
        d.posters.clear();
    }
    if view == PanelView::Compact && !d.trimming {
        d.still = None;
    }
    if let Some(key) = next(st, d, view) {
        let (tx, rx) = mpsc::channel();
        if std::thread::Builder::new()
            .name("clip-poster".into())
            .spawn(move || {
                let frame = decode(&key);
                let _ = tx.send((key, frame));
            })
            .is_ok()
        {
            d.decoding = Some(rx);
        }
    }
    changed
}

struct Append {
    file: File,
    trim: Trim,
    project: String,
    timeline: String,
    revision: u64,
    since: Instant,
}
fn editable(s: &Studio) -> bool {
    s.live.as_ref().is_some_and(|l| !l.snapshot.edit_on_output)
        && s.nle.clip_writable()
        && !s.nle.preparing_output()
        && s.nle.reviewed().is_none()
}
fn append(s: &mut Studio, file: &File, trim: Trim) {
    if !editable(s) || s.clip_desk.pending.is_some() {
        return;
    }
    let n = &mut s.nle;
    let import = n.clip_asset(&file.path).is_none();
    s.clip_desk.pending = Some(Append {
        file: file.clone(),
        trim,
        project: n.project_id().into(),
        timeline: n.timeline_id().into(),
        revision: n.edit.revision + u64::from(import),
        since: Instant::now(),
    });
    if import {
        s.clip_desk.notice = "Importing clip…".into();
        n.import_path(file.path.clone());
    } else {
        complete_append(s);
    }
}
// Import is asynchronous. Fence the insert to the same private timeline.
// An intervening edit, switch or Take must never silently redirect a clip.
fn complete_append(s: &mut Studio) -> bool {
    let Some(p) = &s.clip_desk.pending else {
        return false;
    };
    let n = &s.nle;
    let message = if !editable(s)
        || p.project != n.project_id()
        || p.timeline != n.timeline_id()
        || n.edit.revision > p.revision
    {
        "Timeline changed. Add the clip again."
    } else if p.since.elapsed() > Duration::from_secs(30) {
        "Import timed out. Check the clip file."
    } else if n.clip_asset(&p.file.path).is_none() {
        if n.status == "Reading media…" || n.status.is_empty() {
            return false;
        }
        "Could not import clip. Check the file."
    } else if n.edit.revision != p.revision {
        "Timeline changed. Add the clip again."
    } else {
        let pending = s.clip_desk.pending.take().unwrap();
        s.clip_desk.notice = insert(&mut s.nle, pending);
        return true;
    };
    s.clip_desk.notice = message.into();
    s.clip_desk.pending = None;
    true
}
fn insert(n: &mut crate::nle::Session, p: Append) -> String {
    let Some(a) = n.clip_asset(&p.file.path) else {
        return "Clip is offline".into();
    };
    let Some((source_in, duration)) = p.trim.frames(n.edit.fps, a.frames, p.file.duration_ms)
    else {
        return "Clip has no frames".into();
    };
    let Some(lane) = (1..=8).find(|&i| !n.edit.lane(i).locked && !n.edit.audio_lane(i)) else {
        return "Unlock a video lane first".into();
    };
    let id = format!("clip-{}", uuid::Uuid::new_v4().simple());
    let op = Op::Insert {
        id: id.clone(),
        asset: a.id.clone(),
        start: n.edit.duration(),
        lane,
        source_in,
        duration,
    };
    n.apply(vec![op]);
    if n.edit.clips.iter().any(|c| c.id == id) {
        format!("Added to {}", n.edit.name)
    } else {
        n.status.clone()
    }
}

fn stamp(ms: i64) -> String {
    let ms = ms.max(0);
    format!("{}:{:02}.{:01}", ms / 60_000, ms / 1000 % 60, ms / 100 % 10)
}
fn transport(s: &Studio, key: Selection, duration: i64) -> El {
    let running = s.clip_desk.player.as_ref().is_some_and(|p| !p.paused);
    let name = if running { "Pause" } else { "Play" };
    row()
        .key("clip-play")
        .role("button")
        .label(format!("{name} selected clip locally"))
        .help("Preview here with audio · Private, off Program")
        .focusable(true)
        .disabled(duration <= 0)
        .size(65., 26.)
        .center()
        .gap(4.)
        .radius(frame::CONTROL)
        .fill(color(if running {
            theme::TOOL_SELECTED
        } else {
            theme::ROW
        }))
        .hover_fill(color(theme::SELECTED_HOVER))
        .child(glyph(if running { "pause" } else { "play" }, 14., MINT))
        .child(title(name, 12., 600., TEXT))
        .on_press(move |s: &mut Studio| player::toggle(s, key))
}

fn screen(s: &Studio, key: Selection, file: &File, w: f32, h: f32) -> El {
    let player = s.clip_desk.player.as_ref();
    let running = player.is_some_and(|p| !p.paused);
    let mut image = match player.filter(|p| p.surface.latest().is_some()) {
        Some(p) => el()
            .size(w, h)
            .clip_rounded(frame::CONTROL)
            .fill(color(BG))
            .native_surface(&p.surface, SurfaceFit::Fit),
        None => poster(s, file, w, h, true),
    }
    .key("clip-preview")
    .center()
    .role("button")
    .label(if running {
        "Pause clip"
    } else {
        "Play clip with audio"
    })
    .help("Local clip preview with audio")
    .on_press(move |s: &mut Studio| player::toggle(s, key));
    if !running {
        image = image.child(
            el().size(36., 36.)
                .radius(18.)
                .center()
                .fill(color(BG).alpha(0.76))
                .child(glyph("play", 21., TEXT)),
        );
    }
    if let Some(player) = player {
        let t = s.clip_desk.range(key).bounded(file.duration_ms);
        let progress = ((player.position - t.head) as f32 / (t.tail - t.head) as f32).clamp(0., 1.);
        image = image
            .child(
                el().absolute(0., h - 3.)
                    .size(w * progress, 3.)
                    .fill(color(MINT)),
            )
            .child(
                title(stamp(player.position), 11., 550., TEXT)
                    .absolute(6., h - 25.)
                    .px(4.)
                    .h(18.)
                    .radius(4.)
                    .fill(color(BG).alpha(0.76)),
            );
    }
    image
}

fn actions(s: &Studio, key: Selection, file: &File, trim: Trim, w: f32) -> El {
    let path = file.path.clone();
    let label = file.output.label();
    let file = file.clone();
    let enabled = editable(s) && s.clip_desk.pending.is_none() && file.duration_ms > 0;
    let editing = s.clip_desk.editing(key);
    let range = trim.bounded(file.duration_ms);
    let partial = range.head > 0 || range.tail < file.duration_ms;
    let add = match (partial, w < 261.) {
        (true, _) => format!("Add {}", stamp(range.tail - range.head)),
        (false, true) => "Add".to_owned(),
        (false, false) => "Add to timeline".to_owned(),
    };
    let help = if enabled {
        format!(
            "Add {} – {} to {}",
            stamp(range.head),
            stamp(range.tail),
            s.nle.edit.name
        )
    } else {
        "Requires a writable, off-air timeline".into()
    };
    row()
        .items_center()
        .gap(4.)
        .child(transport(s, key, file.duration_ms))
        .child(clip_file_tool(
            &format!("clip-{}-{label}-true", key.0),
            "folder",
            "Show in Finder",
            path,
            true,
        ))
        .child(
            button(
                "clip-trim",
                if editing { "Done" } else { "Trim" },
                editing || partial,
                move |s| {
                    let d = &mut s.clip_desk;
                    // Freeze the current take when review starts, even if another save arrives.
                    choose(d, key, trim);
                    d.trimming = !editing;
                    if editing
                        && !partial
                        && status(s)
                            .and_then(|st| files(st).next())
                            .is_some_and(|(k, _, _)| k == key)
                    {
                        s.clip_desk.selected = None;
                    }
                },
            )
            .label(if editing {
                "Finish trimming"
            } else {
                "Trim clip"
            })
            .help(if editing {
                "Hide trim controls and keep this range"
            } else {
                "Preview frames and mark the part to add"
            })
            .disabled(file.duration_ms <= 0)
            .h(26.)
            .px(5.),
        )
        .child(
            button("clips-append", add, true, move |s| append(s, &file, trim))
                .h(26.)
                .px(7.)
                .disabled(!enabled)
                .label("Add to timeline")
                .help(help)
                .opacity(if enabled { 1. } else { 0.55 }),
        )
}
fn choose(d: &mut Desk, key: Selection, trim: Trim) {
    d.player = None;
    d.selected = Some(key);
    d.trim = trim;
    if d.pending.is_none() {
        d.notice.clear();
    }
}
fn controls(key: Selection, t: Trim, duration: i64, w: f32) -> El {
    let track = (w - 10.).max(1.);
    let x = |ms: i64| 5. + track * (ms as f32 / duration as f32);
    let playhead = x(t.cursor);
    let strip = el()
        .key("clip-scrub")
        .w_full()
        .h(22.)
        .radius(frame::CONTROL)
        .fill(color(BG))
        .cursor(rune::Cursor::ResizeEw)
        .help("Drag to preview a frame, then mark In or Out")
        .child(
            el().absolute(5., 9.)
                .size(track, 4.)
                .radius(2.)
                .fill(color(theme::SLIDER_RAIL)),
        )
        .child(
            el().absolute(x(t.head), 8.)
                .size((x(t.tail) - x(t.head)).max(1.), 6.)
                .radius(2.)
                .fill(color(MINT)),
        )
        .child(
            el().absolute(x(t.head) - 1., 5.)
                .size(2., 12.)
                .radius(1.)
                .fill(color(MINT)),
        )
        .child(
            el().absolute(x(t.tail) - 1., 5.)
                .size(2., 12.)
                .radius(1.)
                .fill(color(MINT)),
        )
        .child(
            el().absolute(playhead - 1., 3.)
                .size(2., 16.)
                .radius(1.)
                .fill(color(TEXT)),
        )
        .child(
            el().absolute(playhead - 3., 2.)
                .size(6., 5.)
                .radius(2.)
                .fill(color(TEXT)),
        )
        .on_drag(move |s: &mut Studio, d, _| {
            if d.cancelled() {
                return;
            }
            let f = ((d.x - 5.) / (d.w - 10.).max(1.)).clamp(0., 1.);
            choose(
                &mut s.clip_desk,
                key,
                Trim {
                    cursor: (f * duration as f32).round() as i64,
                    ..t
                },
            );
        });
    let marks = frame::segments()
        .child(
            button("clip-in", "In", t.head > 0, move |s| {
                choose(
                    &mut s.clip_desk,
                    key,
                    Trim {
                        head: t.cursor,
                        ..t
                    },
                );
            })
            .disabled(t.cursor >= t.tail)
            .h(22.)
            .px(6.)
            .help("Start selection here"),
        )
        .child(
            button("clip-out", "Out", t.tail < duration, move |s| {
                choose(
                    &mut s.clip_desk,
                    key,
                    Trim {
                        tail: t.cursor,
                        ..t
                    },
                );
            })
            .disabled(t.cursor <= t.head)
            .h(22.)
            .px(6.)
            .help("End selection here"),
        )
        .child(
            button("clip-entire", "Reset", false, move |s| {
                choose(&mut s.clip_desk, key, Trim::default());
            })
            .h(22.)
            .px(6.)
            .help("Restore full clip"),
        );
    let mut info = row()
        .w_full()
        .gap(frame::GAP)
        .items_center()
        .child(marks)
        .child(title(stamp(t.cursor), 11., 600., TEXT));
    if w > 315. {
        info = info.child(title(format!("/ {}", stamp(duration)), 11., 500., MUTED));
    }
    info = info.child(el().grow(1.));
    if w > 220. {
        info = info.child(
            title(
                if w > 350. {
                    format!("{} selected", stamp(t.tail - t.head))
                } else {
                    stamp(t.tail - t.head)
                },
                11.,
                550.,
                MINT,
            )
            .help(format!("{} – {}", stamp(t.head), stamp(t.tail))),
        );
    }
    col().gap(3.).child(strip).child(info)
}

fn poster(s: &Studio, f: &File, w: f32, h: f32, large: bool) -> El {
    let d = &s.clip_desk;
    let image = d.posters.get(&f.path);
    let still = d.still.as_ref().filter(|((p, _), _)| p == &f.path);
    let preview = still
        .and_then(|(_, img)| img.as_ref())
        .filter(|_| large)
        .or_else(|| image.and_then(Option::as_ref));
    let mat = el()
        .size(w, h)
        .clip_rounded(frame::CONTROL)
        .radius(frame::CONTROL)
        .fill(color(BG))
        .center();
    match preview {
        Some(p) => mat.pixels_fit(
            p,
            if large {
                SurfaceFit::Fit
            } else {
                SurfaceFit::Fill
            },
        ),
        None if large && image.is_some() => {
            mat.child(title("Preview unavailable", 11., 500., MUTED))
        }
        _ => mat.child(glyph("clip-landscape", 17., MUTED)),
    }
}
fn card(
    s: &Studio,
    key: Selection,
    clip: &Saved,
    f: &File,
    on: bool,
    w: f32,
    pic_h: Option<f32>,
) -> El {
    let long = pic_h.is_some();
    let (pw, ph) = if let Some(h) = pic_h {
        (w - 10., h)
    } else {
        (66., 38.)
    };
    let gallery = s.panel_view(PanelId::Clips) == PanelView::Gallery;
    let thumb = || poster(s, f, pw, ph, false).key(format!("clip-thumb-{}-{}", key.0, key.1));
    let name = title(&clip.name, 12., 600., if on { MINT } else { TEXT });
    let duration = stamp(f.duration_ms);
    let orientation = f.output.label();
    let base = if !gallery {
        // Library IDs are the save time in epoch milliseconds. A legacy/demo
        // ordinal carries no clock, so give it a duration without a fake time.
        let clock = u64::try_from(clip.id / 1000)
            .ok()
            .filter(|t| *t >= 1_000_000_000)
            .and_then(crate::rune_studio::local_stamp);
        let generated = crate::clips::chrono_label(clip.id);
        let label = match clip.name.strip_suffix(&generated) {
            Some("Clip · ") => "Clip",
            Some("Highlight · ") => "Highlight",
            _ => clip.name.as_str(),
        };
        let tint = if on { MINT } else { TEXT };
        let mut line = row().items_center().gap(6.);
        if let Some((day, time)) = &clock {
            let stamp = if w >= 360. {
                format!("{day}  {time}")
            } else {
                time.clone()
            };
            line = line.child(
                title(stamp, 11., 600., tint).help(format!("Saved {day} at {time} local time")),
            );
        }
        if w >= 190. || clock.is_none() {
            line = line.child(title(label, 12., 550., tint).grow(1.).min_w(0.));
        } else {
            line = line.child(el().grow(1.));
        }
        let shape = if f.output == crate::clips::Output::Vertical {
            "9:16"
        } else {
            "16:9"
        };
        if w >= 255. || clip.files.len() > 1 {
            line = line.child(title(shape, 10., 500., MUTED).help(orientation));
        }
        line.child(title(duration, 11., 600., if on { MINT } else { MUTED }))
            .h(34.)
    } else if long {
        col().child(thumb()).child(
            row()
                .w_full()
                .gap(4.)
                .items_center()
                .h(20.)
                .child(name.grow(1.))
                .child(title(duration, 10., 550., MUTED)),
        )
    } else {
        row().items_center().child(thumb()).child(
            col()
                .w(0.)
                .grow(1.)
                .min_w(0.)
                .gap(4.)
                .child(name)
                .child(title(
                    format!("{duration}  ·  {orientation}"),
                    10.,
                    500.,
                    MUTED,
                )),
        )
    };
    base.key(format!("clip-select-{}-{}", key.0, key.1))
        .w(w)
        .gap(frame::GAP)
        .padding(5.)
        .radius(frame::RADIUS)
        .fill(color(if on { theme::TOOL_SELECTED } else { theme::ROW }))
        .border(1., color(if on { MINT } else { theme::SEAM }))
        .role("button")
        .focusable(true)
        .focus_ring(2., 1., color(MINT))
        .checked(on)
        .label(format!(
            "Select {} · {} · {orientation}",
            clip.name,
            stamp(f.duration_ms)
        ))
        .help(format!("{} · {orientation}", clip.name))
        .hover_fill(color(if on { theme::SELECTED_HOVER } else { SURFACE }))
        .on_press(move |s: &mut Studio| {
            if !on {
                let latest = status(s)
                    .and_then(|st| files(st).next())
                    .is_some_and(|(k, _, _)| k == key);
                choose(&mut s.clip_desk, key, Trim::default());
                s.clip_desk.trimming = false;
                if latest {
                    s.clip_desk.selected = None;
                }
            }
        })
}
fn header(s: &Studio, st: &Status, w: f32, compact: bool) -> El {
    let save = command(
        if compact { "save-clip" } else { "clips-save" },
        format!("Save last {}s", st.settings.seconds),
        false,
        RoomCommand::ClipsSave,
    )
    .h(26.)
    .px(6.)
    .help("Save the latest program footage to your clips folder")
    .disabled(!st.ready || st.saving)
    .opacity(if st.ready && !st.saving { 1. } else { 0.55 });
    let mut bar = row().items_center().gap(frame::GAP);
    if compact {
        return bar
            .child(save)
            .child(clip_switch("buffer-clips", st.enabled))
            .child(title(
                format!("{} clips", files(st).count()),
                11.,
                500.,
                MUTED,
            ));
    }
    if w > 475. {
        let count = files(st).count();
        if s.header_label(PanelId::Clips) {
            bar = bar.child(title("Clips", 12., 650., TEXT));
        }
        bar = bar
            .child(title(format!("{count} saved"), 11., 550., MUTED))
            .child(el().grow(1.));
    }
    bar = bar.child(save);
    if w > 345. {
        bar = bar.child(super::clip_actions(s).unwrap());
    } else {
        bar = bar
            .child(el().grow(1.))
            .child(clip_switch("clips-enable", st.enabled))
            .child(
                tool(
                    "clip-settings",
                    "settings",
                    "Clips settings",
                    s.clip_settings,
                    |s| s.clip_settings = !s.clip_settings,
                )
                .size(26., 26.),
            );
    }
    bar
}

pub(in crate::rune_studio) fn panel(s: &Studio, w: f32, h: f32) -> El {
    let Some(st) = status(s) else {
        return title("Opening clips…", 11., 500., MUTED);
    };
    let compact = h <= 48.;
    let area = (w - 2. * frame::INSET).floor().max(120.);
    let mut bar = header(s, st, area, compact);
    if compact {
        return bar.scroll_x();
    }
    let selection = selected(st, s.clip_desk.selected);
    let trim = selection
        .map(|(key, _, _)| s.clip_desk.range(key))
        .unwrap_or_default();
    let view = s.panel_view(PanelId::Clips);
    let editing = selection.is_some_and(|(key, _, _)| s.clip_desk.editing(key));
    let playing = s.clip_desk.player.is_some();
    let shelf = h < 310. && w >= 420. && !editing;
    if shelf && !s.clip_settings {
        if let Some((id, _, f)) = selection {
            bar = bar.child(actions(s, id, f, trim, w - 292.));
        }
    }
    let mut panel = col()
        .key("clips-desk")
        .w_full()
        .h_full()
        .min_w(0.)
        .min_h(0.)
        .px(frame::INSET)
        .child(bar.h(frame::BAR).w_full().scroll_x());
    if let Some(message) = st
        .error
        .as_deref()
        .or_else(|| (!s.clip_desk.notice.is_empty()).then_some(s.clip_desk.notice.as_str()))
    {
        panel = panel.child(
            title(
                message,
                11.,
                550.,
                if st.error.is_some() { 0xffadb3 } else { MUTED },
            )
            .h(20.)
            .help(message.to_string()),
        );
    }
    let body = col()
        .key("panel-scroll-clips")
        .w_full()
        .h(0.)
        .grow(1.)
        .min_h(0.);
    if s.clip_settings {
        return panel.child(
            body.child(clip_settings(s, st, "").w(area.min(460.)))
                .scroll(Default::default()),
        );
    }
    let Some((id, clip, f)) = selection else {
        let note = if st.enabled {
            "Save a moment from the rolling buffer to review it here."
        } else {
            "Turn on Clips to keep recent program footage ready to save."
        };
        return panel.child(
            body.child(title("No saved clips", 13., 600., TEXT))
                .child(title(note, 11., 500., MUTED).wrap().max_w(268.))
                .gap(5.)
                .center(),
        );
    };
    if shelf && (view != PanelView::Gallery || playing) {
        let mut line = row().min_w(0.).min_h(0.).gap(frame::INSET);
        let mut free = area;
        if playing || (view == PanelView::Auto && h >= 122. && area >= 580.) {
            let ph = (h - 52.).clamp(32., 151.).min(area * 0.28);
            free -= ph * 16. / 9. + frame::INSET;
            line = line.child(screen(s, id, f, ph * 16. / 9., ph));
        }
        let list = files(st).fold(
            col().w(0.).grow(1.).min_h(0.).gap(3.),
            |r, (key, c, file)| r.child(card(s, key, c, file, key == id, free.floor(), None)),
        );
        return panel.child(body.child(line.h(0.).grow(1.).child(list.scroll(Default::default()))));
    }
    if shelf {
        let count = files(st).count() as f32;
        let pic_h = if h >= 161. {
            Some((h - 92.).min(129.))
        } else {
            None
        };
        let width = if let Some(height) = pic_h {
            ((area + frame::GAP) / count - frame::GAP)
                .floor()
                .min(height * 16. / 9. + 10.)
                .clamp(132., 265.)
        } else {
            204.
        };
        let shelf = files(st).fold(row().gap(frame::GAP).items_center(), |r, (key, c, file)| {
            r.child(card(s, key, c, file, key == id, width, pic_h))
        });
        return panel.child(body.child(shelf.scroll_x()));
    }
    let split = view != PanelView::Compact && area >= 590. && h >= 310.;
    let list_w = if split {
        (area * 0.32).floor().clamp(199., 300.)
    } else {
        area
    };
    let preview_w = if split {
        area - list_w - frame::INSET
    } else {
        area
    };
    let list = files(st).fold(
        col()
            .gap(if view == PanelView::Gallery {
                frame::GAP
            } else {
                3.
            })
            .w(list_w),
        |r, (key, c, file)| r.child(card(s, key, c, file, key == id, list_w, None)),
    );
    let duration = f.duration_ms.max(1);
    let mut info = row().items_center().gap(frame::GAP);
    let name = title(&clip.name, 13., 650., TEXT)
        .grow(1.)
        .help(clip.name.clone());
    if preview_w >= 344. {
        info = info.child(name);
    }
    info = info.child(actions(s, id, f, trim, preview_w)).scroll_x();
    let available = (h - 168.).max(92.);
    let preview_h = (preview_w * 9. / 16.)
        .min(if split {
            available
        } else {
            available.min(h * 0.35)
        })
        .floor();
    let mut preview = col().w(preview_w).gap(frame::GAP);
    if view != PanelView::Compact || editing || playing {
        let mut image = screen(s, id, f, preview_w, preview_h);
        if !editing && files(st).next().is_some_and(|(key, _, _)| key != id) {
            image = image.child(
                button("clip-latest", "Latest", false, |s| {
                    let d = &mut s.clip_desk;
                    d.player = None;
                    d.selected = None;
                    d.trim = Trim::default();
                    d.trimming = false;
                    if d.pending.is_none() {
                        d.notice.clear();
                    }
                })
                .help("Return to the newest clip and follow new saves")
                .absolute(6., 6.)
                .h(22.)
                .px(6.)
                .fill(color(BG).alpha(0.82)),
            );
        }
        preview = preview.child(image);
    }
    if editing {
        let mut marks = trim.bounded(duration);
        if let Some(p) = &s.clip_desk.player {
            marks.cursor = p.position.clamp(0, duration);
        }
        preview = preview.child(controls(id, marks, duration, preview_w));
    }
    let preview = preview.child(info);
    if split {
        let rail = list.h(0.).grow(1.).min_h(0.).scroll(Default::default());
        return panel.child(
            row()
                .h(0.)
                .min_h(0.)
                .grow(1.)
                .gap(frame::INSET)
                .child(preview)
                .child(col().w(list_w).h_full().child(rail)),
        );
    }
    panel.child(
        body.gap(frame::INSET)
            .child(preview)
            .child(list)
            .scroll(Default::default()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::Output;
    fn saved(id: u128) -> Saved {
        Saved {
            id,
            name: format!("Clip {id}"),
            files: vec![File {
                path: format!("local-{id}.mp4").into(),
                output: Output::Landscape,
                duration_ms: 4000,
            }],
            error: None,
        }
    }
    #[test]
    fn clip_views_bound_background_decoding() {
        let st = Status {
            recent: vec![saved(2), saved(1)],
            ..Default::default()
        };
        let mut d = Desk::default();
        assert_eq!(next(&st, &d, PanelView::Compact), None);
        let frame = next(&st, &d, PanelView::Auto).unwrap();
        assert_eq!(frame.0, PathBuf::from("local-2.mp4"));
        d.still = Some((frame, None));
        assert_eq!(next(&st, &d, PanelView::Auto), None);
        assert_eq!(next(&st, &d, PanelView::Gallery).unwrap().1, None);
        choose(&mut d, (1, 0), Trim::default());
        assert_eq!(
            next(&st, &d, PanelView::Auto).unwrap().0,
            PathBuf::from("local-1.mp4")
        );
        assert_eq!(next(&st, &d, PanelView::Compact), None);
    }

    #[test]
    fn range_is_frame_safe_and_preserves_the_last_frame() {
        let trim = Trim {
            head: 1250,
            tail: 2500,
            cursor: 2800,
        };
        assert_eq!(trim.frames(24, 96, 4000), Some((30, 30)));
        assert_eq!(Trim::default().frames(30, 121, 4000), Some((0, 121)));
        assert_eq!(
            Trim {
                head: 3999,
                tail: 4000,
                ..trim
            }
            .frames(30, 120, 4000),
            Some((119, 1))
        );
        assert_eq!(trim.frames(24, 0, 4000), None);
        assert_eq!(trim.frames(24, 120, 0), None);
    }
    #[test]
    fn adding_or_failing_a_save_does_not_change_the_selected_take() {
        let mut st = Status {
            recent: vec![saved(1)],
            ..Default::default()
        };
        st.recent[0].files.push(File {
            path: "vertical.mp4".into(),
            output: Output::Vertical,
            duration_ms: 4000,
        });
        st.recent.insert(0, saved(2));
        st.recent.insert(
            0,
            Saved {
                files: vec![],
                error: Some("No video".into()),
                ..saved(3)
            },
        );
        assert_eq!(selected(&st, None).unwrap().0, (2, 0));
        assert_eq!(
            selected(&st, Some((1, 1))).unwrap().2.output,
            Output::Vertical
        );
        assert_eq!(selected(&st, Some((42, 0))).unwrap().0, (2, 0));
    }
    #[test]
    fn local_preview_and_marks_never_take_program_or_move_the_playhead() {
        let root = tempfile::tempdir().unwrap();
        let (handle, commands, _) = engine::initial_room(root.path()).unwrap();
        let snapshot = handle.snapshot();
        let mut s = Studio::new(root.path().into());
        let status = Status {
            recent: vec![saved(2), saved(1)],
            ..Default::default()
        };
        s.live = Some(Live {
            handle,
            snapshot,
            performance: StudioPerformance::new(0),
            clip_view: Some((status, Default::default())),
            broadcast_view: Default::default(),
            surfaces: std::array::from_fn(|_| NativeSurface::new()),
            guest_thumbnail: NativeSurface::new(),
            worker: None,
            reviewing: Default::default(),
            previewing: Default::default(),
            guest_view: Default::default(),
            updated: Instant::now(),
        });
        let mut rt = rune::Runtime::new(
            s,
            |s, _| panel(s, 740., 450.),
            (740., 450.),
            rune::Env::default(),
        );
        rt.frame(0.);
        rt.settle_all();
        rt.frame(0.);
        assert!(rt.find("clip-scrub").is_none());
        let click = |rt: &mut rune::Runtime<Studio>, name: &str| {
            let (x, y) = rt.find(name).unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.05);
            rt.settle_all();
            rt.frame(0.);
        };
        // This fixture has no files. Both entry points should report the
        // missing local media, without sending any room commands.
        for control in ["clip-play", "clip-preview"] {
            rt.state.clip_desk.notice.clear();
            click(&mut rt, control);
            assert!(rt.state.clip_desk.player.is_none());
            assert!(rt.state.clip_desk.notice.contains("original file"));
        }
        click(&mut rt, "clip-trim");
        assert!(rt.find("clip-scrub").is_some());
        rt.state
            .live
            .as_mut()
            .unwrap()
            .clip_view
            .as_mut()
            .unwrap()
            .0
            .recent
            .insert(0, saved(3));
        rt.invalidate();
        rt.frame(0.);
        assert_eq!(rt.state.clip_desk.selected, Some((2, 0)));
        assert!(rt.find("clip-scrub").is_some());
        click(&mut rt, "clip-trim");
        click(&mut rt, "clip-latest");
        assert!(rt.state.clip_desk.selected.is_none());
        assert!(rt.find("clip-latest").is_none());
        click(&mut rt, "clip-select-1-0");
        assert!(rt.find("clip-scrub").is_none());
        for name in ["clip-trim", "clip-in", "clip-trim"] {
            click(&mut rt, name);
        }
        assert_eq!(rt.state.clip_desk.selected, Some((1, 0)));
        assert!(rt.find("clip-scrub").is_none());
        assert!(rt.find("clip-latest").is_some());
        assert_eq!(rt.state.clip_desk.trim.head, 2000);
        assert_eq!(rt.state.nle.position, 0);
        let file = saved(1).files.remove(0);
        // If a Take happens while importing, cancel the pending insert.
        let baseline = rt.state.nle.edit.clone();
        let trim = rt.state.clip_desk.trim;
        append(&mut rt.state, &file, trim);
        assert!(rt.state.clip_desk.pending.is_some());
        rt.state.live.as_mut().unwrap().snapshot.edit_on_output = true;
        assert!(complete_append(&mut rt.state));
        assert!(rt.state.clip_desk.pending.is_none());
        append(&mut rt.state, &file, trim);
        assert!(rt.state.clip_desk.pending.is_none());
        assert_eq!(rt.state.nle.edit, baseline);
        assert!(commands.try_recv().is_err());
    }
}

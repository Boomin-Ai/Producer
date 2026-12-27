use super::*;

pub(super) fn send_to_output() -> RoomCommand {
    // The local operator uses the engine's permission-checked Take. Journaled
    // callers supply all three fields together for replay and revision fencing.
    RoomCommand::SendToOutput {
        operation_id: None,
        expected_program_revision: None,
        permission_epoch: None,
    }
}

use panels::{glyph, tool};
use producer_production_contract::editorial::{
    Asset, Clip, Crop, Edit, Grade, Op, Title, Transition,
};
use rune::{Cursor, Phase};

mod animate;
pub(crate) mod capture;
mod inspector;
pub(super) mod flight;
pub(super) use library::{asset_overlay, cancel_asset_drag};
mod keyboard;
mod library;
mod project;
pub(super) mod precision;
mod stories;
mod titles;
mod tracks;
mod instruments;

#[cfg(all(test, target_os = "macos", debug_assertions))]
pub(super) use tracks::groups::select_all as select_all_for_rehearsal;
pub(super) use inspector::{overlay, resize_grips, live_panel};
pub(super) use keyboard::{key, menu_open, preview_key};
pub(super) fn inspector(s: &Studio, width: f32, height: f32) -> El {
    if let Some(hit) = source_tools::selected(s) {
        return live_panel(s, &hit, width, false);
    }
    inspector::inspector(s, width, height).key("timeline-inspector")
}

pub(super) fn setup(wake: Waker) {
    tracks::setup(wake);
}

#[cfg(debug_assertions)]
pub(super) fn posters_ready(s: &Studio) -> bool {
    s.nle.edit.assets.values().filter(|a| a.video && s.nle.online(&a.id))
        .all(|a| tracks::thumbnail(s, &a.id, 0).is_some_and(|p| p.size().0 > 0))
}

const HEAD: u32 = 0xff542c;
const CANVAS: u32 = BG;
const LINE: u32 = theme::SEAM;
const WHITE: u32 = TEXT;
const GRAY: u32 = MUTED;

// View state stays out of the document and out of assistant transactions.
#[derive(Default)]
pub(crate) struct Ui {
    flight: Option<flight::Pilot>,
    music: inspector::MusicUi,
    pub(crate) instruments: bool,
    music_lane: Option<i32>,
    music_expanded: bool,
    score: tracks::roll::State,
    run_drag: Option<tracks::RunDrag>,
    tempo: i32,
    pub(crate) run_menu: Option<(usize, Option<u64>)>,
    pub(crate) groups: tracks::groups::State,
    pub(super) precision: precision::State,
    key_lane: Option<String>,
    curve_editor: Option<String>,
    lane_heights: std::collections::BTreeMap<i32,f32>,
    stories: stories::State,
    view_menu: bool,
    pub(crate) transition: Option<String>,
    cut_menu: Option<(String, u64)>,
    inspect_audio: bool,
    inspect_page: usize,
    number: inspector::geometry::Entry,
    curve_channel: usize,
    inspect_text_animate: bool,
    pub(crate) animation_slot: usize,
    motion_preview: Option<animate::Preview>,
    pub(crate) zoom: f64,
    pub(crate) track_y: f32,
    pub(crate) expanded_lanes: u16,
    pub(crate) expand_audio: bool,
    pub(super) motion_handles: bool,
    rename: TextEdit,
    library: usize,
    pub(super) assets: library::State,
    favorite_only: bool,
    drop_mode: tracks::DropMode,
    roll: bool,
    hide_meters: bool,
    confirm_delete: bool,
    pub(super) lane_menu: Option<tracks::LaneMenu>,
    pub(crate) first: f64,
    pub(crate) free: bool,
    pub(crate) no_strip: bool,
    compact_strip: bool,
    focus_groups: u32,
    focus_live_groups: u8,
    expanded_folds: u32,
    expanded_live_folds: u8,
    compact_groups: u32,
    compact_live_groups: u8,
    pub(crate) video_tracks: i32,
    pub(crate) audio_tracks: i32,
    query: TextEdit,
    title: Option<titles::State>,
    text_gesture: Option<(u64, Title)>,
    transcript_page: usize,
    folds: u32,
    pub(crate) portrait: bool,
    shortcuts: bool,
    crop_handles: bool,
    changing: Option<Op>,
    revision: Option<u64>,
    gesture: Option<(u64, Clip)>,
    drop_hint: Option<(i32, u64, u64)>,
}

impl Ui {
    pub(crate) fn clear_titles(&mut self) {
        self.transition = None;
        self.title = None;
    }
}
pub(super) fn quality(s: &Studio) -> El {
    chip(
        "monitor-quality",
        &format!("{} ▾", s.nle.preview_badge()),
        s.desk_ui.monitor_menu == Some("quality"),
        |s| s.desk_ui.monitor_menu = Some("quality"),
    )
    .help(format!("Playback quality · {}", s.nle.preview_detail()))
}
pub(super) fn quality_options(s: &Studio) -> El {
    project::quality_row(s)
}
pub(super) fn files(s: &Studio) -> El {
    project::files(s)
}
pub(super) fn sequence_options(s: &Studio) -> El {
    project::actions(s)
}
pub(super) fn source_ruler(s: &Studio, width: f32, h: f32) -> El {
    library::source_ruler(s, width, h)
}
fn timecode(frame: u64, rate: u32) -> String {
    let rate = u64::from(rate.max(1));
    let sec = frame / rate;
    format!(
        "{:02}:{:02}:{:02}:{:02}",
        sec / 3600,
        sec / 60 % 60,
        sec % 60,
        frame % rate
    )
}

fn display(s: &Studio) -> &Edit {
    s.nle.reviewed().unwrap_or(&s.nle.edit)
}

fn selected(s: &Studio) -> Option<&Clip> {
    let n = &s.nle;
    let id = n.selected.as_deref()?;
    n.edit.clips.iter().find(|c| c.id == id)
}

fn new_id(edit: &Edit) -> String {
    let mut i = 1;
    loop {
        let id = format!("cut-{}-{i}", edit.revision);
        if !edit.clips.iter().any(|c| c.id == id) && !edit.titles.iter().any(|t| t.id == id) {
            return id;
        }
        i += 1;
    }
}

fn split(s: &mut Studio) {
    if tracks::groups::split(s) { return; }
    if titles::split(s) {
        return;
    }
    let n = &mut s.nle;
    let at = n.position;
    let Some(c) = n
        .edit
        .clips
        .iter()
        .filter(|c| c.start < at && c.end() > at)
        .max_by_key(|c| (Some(&c.id) == n.selected.as_ref(), c.lane))
    else {
        n.status = "Place the playhead inside a clip to split it.".into();
        return;
    };
    let right = new_id(&n.edit);
    n.apply(vec![Op::Split {
        id: c.id.clone(),
        at,
        right: right.clone(),
    }]);
    if n.edit.clips.iter().any(|c| c.id == right) {
        n.selected = Some(right);
    }
}

fn remove(s: &mut Studio, ripple: bool) {
    if tracks::groups::remove(s, ripple) { return; }
    if inspector::remove_transition(s) {
        return;
    }
    if titles::selected(s).is_some() {
        titles::remove(s);
        return;
    }
    if let Some(id) = s.nle.selected.clone() {
        s.nle.apply(vec![Op::Delete { id, ripple }]);
    }
}

fn jump(s: &mut Studio, forward: bool) {
    let n = &mut s.nle;
    let doc = n.monitored_edit();
    let cuts = doc
        .clips
        .iter()
        .flat_map(|c| [c.start, c.end()])
        .chain(doc.titles.iter().flat_map(|t| [t.start, t.end()]))
        .chain(doc.show_run.iter().flat_map(|r| {
            r.segments.iter().scan(0u64, |offset, b| {
                let start = *offset;
                *offset += b.duration;
                Some(start)
            })
        }));
    n.seek(if forward {
        cuts.filter(|&p| p > n.position)
            .min()
            .unwrap_or(doc.duration())
    } else {
        cuts.filter(|&p| p < n.position).max().unwrap_or_default()
    });
}

fn chip(k: &str, label: &str, on: bool, f: impl Fn(&mut Studio) + 'static) -> El {
    button(k, label, on, f)
        .h(23.)
        .px(6.)
        .radius(super::panel_frame::CONTROL)
        .fill(if on {
            color(super::theme::TOOL_SELECTED)
        } else {
            Color::TRANSPARENT
        })
}

pub(super) fn transport(s: &Studio, width: f32) -> El {
    transport_for(s, width, "")
}

/// Multiple views share the NLE transport but need distinct focus and hit targets.
pub(super) fn transport_for(s: &Studio, width: f32, prefix: &str) -> El {
    let n = &s.nle;
    let play = if n.playing { "pause" } else { "play" };
    let blocked = n.show_playing && !n.playing;
    let time = title(timecode(n.position, n.edit.fps), 13., 650., WHITE)
        .w(88.)
        .help(format!(
            "Duration {}",
            timecode(n.monitored_edit().duration(), n.edit.fps)
        ));
    let mut transport = row().items_center().gap(3.);
    if width >= 470. && !n.source_preview() {
        transport = transport.child(
            tool(&format!("{prefix}cut-back"), "previous", "Previous cut  ↑", false, |s| {
                jump(s, false)
            })
            .size(25., 23.),
        );
    }
    if width >= 315. {
        transport = transport.child(
            tool(
                &format!("{prefix}previous-frame"),
                "chevron-left",
                "Previous frame  ←",
                false,
                |s| s.nle.seek(s.nle.position.saturating_sub(1)),
            )
            .size(22., 23.),
        );
    }
    transport = transport.child(
        el().key(format!("{prefix}edit-play"))
            .role("button")
            .label(if blocked { crate::nle::SHOW_PLAYING_HINT } else if n.playing { "Pause" } else { "Play" })
            .help(if blocked { crate::nle::SHOW_PLAYING_HINT } else { "Space  Play or pause   ·   J  Reverse   K  Stop   L  Forward" })
            .disabled(blocked)
            .opacity(if blocked { 0.4 } else { 1. })
            .size(26., 26.)
            .radius(13.)
            .fill(color(WHITE))
            .hover_fill(color(theme::TOOL_ICON))
            .center()
            .child(glyph(play, 15., CANVAS))
            .focusable(true)
            .on_press(|s: &mut Studio| s.nle.toggle_play()),
    );
    if width >= 315. {
        transport = transport.child(
            tool(
                &format!("{prefix}next-frame"),
                "chevron-right",
                "Next frame  →",
                false,
                |s| s.nle.seek(s.nle.position.saturating_add(1)),
            )
            .size(22., 23.),
        );
    }
    if width >= 470. && !n.source_preview() {
        transport = transport.child(
            tool(&format!("{prefix}cut-next"), "next", "Next cut  ↓", false, |s| {
                jump(s, true)
            })
            .size(25., 23.),
        );
    }
    transport = transport.child(time);
    if width >= 500. {
        transport = transport.child(title(
            format!("/  {}", timecode(n.monitored_edit().duration(), n.edit.fps)),
            11.,
            450.,
            GRAY,
        ));
    }
    transport
}

pub(super) fn strip(s: &Studio) -> El {
    row()
        .gap(5.)
        .items_center()
        .child(
            chip("edit-split", "Split", false, split)
                .disabled(s.nle.reviewed().is_some() || s.nle.source_preview()),
        )
        .child(chip("strip-timeline", "Timeline", s.nle.private(), |s| {
            s.nle.monitor(true)
        }))
}

pub(super) fn follow_score(s:&mut Studio) { tracks::follow_score(s); }

pub(super) fn shortcuts(s: &mut Studio) {
    s.desk_ui.monitor_menu=None;
    s.nle.ui.shortcuts=true;
}

fn waveform_view(s:&Studio)->bool {
    s.panel_view(PanelId::Timeline)==crate::workspace::PanelView::Waveform
}

fn show_strip(s: &Studio) -> bool {
    if s.compact_view(PanelId::Timeline) { s.nle.ui.compact_strip } else { !s.nle.ui.no_strip }
}

fn divider() -> El {
    el().w(1.).h(15.).fill(color(theme::SEAM))
}

fn view_options(s: &Studio) -> El {
    let n = &s.nle;
    col().key("timeline-display-options")
        .role("dialog").label("Timeline display")
        .anchored_fit("edit-display", rune::Side::Bottom, rune::Align::End, 4.)
        .w(202.).gap(4.).padding(6.).radius(7.)
        .fill(color(SURFACE)).border(1., color(theme::TRANSPORT_BORDER))
        .modal(true, |s: &mut Studio| s.nle.ui.view_menu = false)
        .child(title("Timeline display", 11., 600., GRAY).h(18.))
        .child(
            {
                let split = tracks::any_expanded(s);
                chip("linked-audio", if split { "Combine A/V" } else { "Split A/V" }, split, move |s| {
                    s.nle.ui.expand_audio = !split;
                    s.nle.ui.expanded_lanes = 0;
                })
                .w_full().help(if split { "Show video and linked audio together on all lanes" }
                    else { "Show linked audio separately on all lanes" })
            }
        )
        .child(
            chip("stereo-toggle", "Stereo meters", !n.ui.hide_meters, |s| {
                s.nle.ui.hide_meters ^= true
            })
            .w_full().help("Show private stereo meters"),
        )
        .child(
            chip("edit-filmstrip", "Filmstrip thumbnails", show_strip(s), |s| {
                if s.compact_view(PanelId::Timeline) { s.nle.ui.compact_strip ^= true; }
                else { s.nle.ui.no_strip ^= true; }
            })
            .w_full().help("Show video thumbnails"),
        )
        .child(chip("edit-heights", "Reset lane heights", false, |s| {
            s.nle.ui.lane_heights.clear();
            s.nle.ui.track_y=0.;
            s.nle.ui.view_menu=false;
        }).w_full().disabled(n.ui.lane_heights.is_empty()))
        .child(chip("edit-inspect", "Open Inspector", false, |s| {
            s.nle.ui.view_menu=false;
            s.send(RoomCommand::Workspace { command: WorkspaceCommand::Visibility {
                panel: PanelId::Inspector, visible: true,
            }});
        }).w_full())
}

pub(super) fn menus(s: &Studio, root: El) -> El {
    tracks::menus(s, root)
}

pub(super) fn panel(s: &Studio, width: f32, height: f32) -> El {
    let n = &s.nle;
    let live = n.capture.running || n.capture.edge > 0 || n.capture.problem.is_some();
    let mut bar = row()
        .key("edit-tools")
        .w_full()
        .h(35.)
        .items_center()
        .px(if width < 730. { 3. } else { 6. })
        .gap(if width < 730. { 1. } else { 4. })
        .scroll_x()
        .child(instruments::switcher(false)).child(divider())
        .child(
            tool("edit-split", "splice", "Split at playhead", false, split).size(25.,23.)
                .help(keyboard::keys_label("Split at playhead  ⌘B / ⌘K / S")),
        )
        .child(
            tool("edit-delete", "remove-item", "Delete selection", false, |s| remove(s, false)).size(25.,23.)
                .disabled(selected(s).is_none() && titles::selected(s).is_none())
                .help(keyboard::keys_label("Delete  ⌫   ·   Ripple delete  ⇧⌫")),
        )
        .child(
            tool("edit-undo", "undo", "Undo", false, |s| s.nle.undo())
                .size(25., 23.)
                .help(keyboard::keys_label("Undo edit  ⌘Z")),
        )
        .child(
            tool("edit-redo", "redo", "Redo", false, |s| s.nle.redo())
                .size(25., 23.)
                .help(keyboard::keys_label("Redo edit  ⇧⌘Z")),
        );
    bar = bar.child(divider()).child(tracks::groups::toolbar(s));
    if n.edit.show_run.is_none() || n.voice.active() { bar = bar
        .child(row().key("voice-record").role("button").focusable(true)
            .label(n.voice.label()).items_center().gap(5.).px(7.).h(24.)
            .radius(super::panel_frame::CONTROL)
            .fill(color(if n.voice.active() {0x682333} else {theme::ROW}))
            .hover_fill(color(theme::TOOL_SELECTED))
            .child(glyph(if n.voice.active() {"stop"} else {"mic"},15.,0xff6377))
            .child(title(n.voice.label(),11.,600.,if n.voice.active(){0xffffff}else{WHITE}))
            .help("Record default microphone at playhead • use headphones • Stop to save")
            .on_press(|s:&mut Studio|s.nle.voice_button()))
        .child(chip("voice-duck",if n.voice.dry {"Duck off"}else{"Duck A1"},!n.voice.dry,|s|s.nle.voice.dry^=true)
            .disabled(n.voice.active()).help("Lower A1 by 14 dB during speech • preserves existing volume automation"))
        .child(chip("voice-text",if n.voice.transcribe {"Transcribe on"}else{"Transcribe off"},n.voice.transcribe,|s|s.nle.voice.transcribe^=true)
            .disabled(n.voice.active()||std::env::var_os("PRODUCER_VOICE_ADAPTER").is_none()).help("Send only new voice takes to the configured voice adapter"))
        .child(chip("edit-words", "Words", n.ui.stories.open, |s| s.nle.ui.stories.open ^= true)
            .help("Choose words to seek, caption or remove speech"))
        ; }
    bar = bar.child(el().grow(1.))
        .child(tool("edit-skim", "skim", "Skim under pointer  H", precision::skim(s), precision::toggle_skim).size(25.,23.))
        .child(tool("edit-skim-audio", "headphones", "Listen while skimming  ⇧H", precision::audio(s), precision::toggle_audio).size(25.,23.))
        .child(divider())
        .child(if n.edit.show_run.is_some(){el().size(0.,0.)}else{tracks::drop_controls(s)})
        .child(
            chip("edit-snap", "Snap", !n.ui.free, |s| s.nle.ui.free ^= true)
                .help("Snap to cuts and playhead  N"),
        )
        .child(
            chip("edit-out", "−", false, |s| tracks::zoom(s, 0.7))
                .label("Zoom out")
                .help("Zoom out  −"),
        )
        .child(
            chip("edit-fit", "Fit", false, |s| {
                s.nle.ui.zoom = 1.;
                s.nle.ui.first = 0.;
            })
            .help(keyboard::keys_label("Fit sequence  ⇧Z")),
        )
        .child(
            chip("edit-in", "+", false, |s| tracks::zoom(s, 1.5))
                .label("Zoom in")
                .help("Zoom in  +"),
        )
        .child(tool("edit-display", "settings", "Timeline display", n.ui.view_menu, |s| {
            s.nle.ui.view_menu ^= true;
        }).size(25.,23.))
        .child(if live {
            el()
        } else {
            command(
                "close-timeline",
                "×",
                false,
                RoomCommand::Workspace {
                    command: WorkspaceCommand::Visibility {
                        panel: PanelId::Timeline,
                        visible: false,
                    },
                },
            )
            .h(23.)
            .label("Close timeline")
            .fill(Color::TRANSPARENT)
        });
    if n.source_preview() {
        bar = row()
            .items_center()
            .h(35.)
            .gap(6.)
            .px(6.)
            .child(chip("source-done", "Return to timeline", false, |s| {
                s.nle.end_source()
            }))
            .child(title("Mark In and Out in Monitor", 11., 500., MUTED));
    } else if n.reviewed().is_some() {
        bar = chat::timeline_review(s);
    }
    let editable = n.reviewed().is_none() && !n.source_preview();
    let recording_words = live && !n.capture.collapsed && height >= 216. && n.capture.parts.iter().any(|p| !p.words().is_empty());
    let focused = !live && instruments::active(s);
    if focused { bar = instruments::bar(s); }
    let word_row = editable && !focused && (n.ui.stories.open || recording_words);
    let word_h = if word_row { 29. } else { 0. };
    let lane_h = if !live { 0. } else if n.capture.collapsed { 28. } else if height < 160. { 38. } else { 68. };
    let show_tabs = height - word_h >= 142. + lane_h * 0.5 && n.reviewed().is_none();
    let mut root = col()
        .key("sequence")
        .focusable(true)
        .w_full()
        .h_full()
        .min_h(0.)
        .min_w(0.)
        .fill(color(PANEL))
        .clip_rounded(0.)
        .on_drop_files(import_to_timeline);
    if show_tabs {
        root = root.child(project::tabs(s));
    }
    root = root.child(bar);
    let used = lane_h + word_h + if show_tabs { 64. } else { 35. };
    if live {
        root = root.child(capture::lane(s, width, lane_h, (height - used).max(25.)));
    }
    if word_row {
        root = root.child(if n.ui.stories.open { stories::bar(s) } else { stories::live(s, width) });
    }
    if n.ui.shortcuts && n.reviewed().is_none() {
        return root.child(keyboard::guide());
    }
    let h = (height - used).max(25.);
    if n.ui.hide_meters || width < 460. || h < 58. {
        return root.child(tracks::canvas(s, width, h));
    }
    root.child(
        row()
            .w_full()
            .h(h)
            .min_h(0.)
            .child(tracks::canvas(s, width - 45., h).w(width - 45.))
            .child(project::meter(s, h)),
    )
}

fn import_to_timeline(s: &mut Studio, paths: &[PathBuf], _: &mut Tx) {
    if s.nle.reviewed().is_some() {return}
    let tab = s.nle.timeline_id().to_owned();
    for path in paths {s.nle.queue_import(path.clone(), Some(tab.clone()));}
}

fn import_files(s: &mut Studio, paths: &[PathBuf], _: &mut Tx) {
    if s.nle.reviewed().is_some() {
        return;
    }
    for path in paths {
        s.nle.import_path(path.clone());
    }
}

fn fades(c: &Clip) -> Op {
    Op::Fades {
        id: c.id.clone(),
        fade_in: c.fade_in,
        fade_out: c.fade_out,
        video_in: c.video_in,
        video_out: c.video_out,
    }
}

fn insert(s: &mut Studio, asset: &str, append: bool) {
    let n = &mut s.nle;
    n.end_source();
    let (_, duration) = n.marked_range(asset);
    let Some(a) = n.edit.assets.get(asset) else {
        return;
    };
    let start = if append {
        n.edit.duration()
    } else {
        n.position
    };
    // Place at the playhead is non-destructive. Find a free compatible
    // track rather than overwriting the cut underneath it.
    let open = n.edit.lanes.iter().rev().filter_map(|(&lane,flags)| {
        (lane>0 && flags.reserved && !n.edit.clips.iter().any(|c|c.lane==lane)).then_some(lane)
    });
    let Some(lane) = open.chain((1..=8).map(|index| if a.video { index } else { -index }))
        .find(|&lane| {
            !n.edit.lane(lane).locked && (!a.video || !n.edit.audio_lane(lane))
                && !n
                    .edit
                    .clips
                    .iter()
                    .any(|c| c.lane == lane && c.end() > start && c.start < start + duration)
        })
    else {
        n.status = "No unlocked track has room at the playhead.".into();
        return;
    };
    place(s, asset, start, lane);
}

fn place(s: &mut Studio, asset: &str, start: u64, lane: i32) {
    let n = &mut s.nle;
    n.end_source();
    let (source_in, duration) = n.marked_range(asset);
    let Some(a) = n.edit.assets.get(asset) else {
        return;
    };
    let id = new_id(&n.edit);
    n.apply(vec![Op::Insert {
        asset: a.id.clone(),
        id: id.clone(),
        start,
        lane,
        source_in,
        duration,
    }]);
    if n.edit.clips.iter().any(|c| c.id == id) {
        n.selected = Some(id);
        n.ui.title = None;
        n.seek(start);
    }
}

pub(super) fn assets_panel(s: &Studio, width: f32, height: f32) -> El {
    library::browser(s, width, height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeline_and_inspector_expose_edit_controls_at_laptop_sizes() {
        let tmp = tempfile::tempdir().unwrap();
        let mut studio = Studio::new(tmp.path().into());
        let mut edit = Edit::default();
        let asset = Asset {
            id: "source".into(),
            hash: "0".repeat(64),
            name: "Interview".into(),
            width: 1920,
            height: 1080,
            video: true,
            audio: true,
            frames: 240,
            ..Default::default()
        };
        edit.assets.insert(asset.id.clone(), asset);
        edit.clips.push(Clip {
            id: "one".into(),
            asset: "source".into(),
            lane: 1,
            duration: 120,
            ..Default::default()
        });
        studio.nle.edit = Arc::new(edit);
        studio.nle.selected = Some("one".into());
        let mut ui = rune::Runtime::new(
            studio,
            |s, _| {
                col()
                    .w_full()
                    .h_full()
                    .child(
                        row()
                            .w_full()
                            .h(510.)
                            .child(el().size(224., 510.).child(assets_panel(s, 224., 510.)))
                            .child(el().grow(1.))
                            .child(el().size(264., 510.).child(inspector(s, 264., 510.))),
                    )
                    .child(el().size(1080., 220.).child(panel(s, 1080., 220.)))
            },
            (1080., 730.),
            rune::Env::default(),
        );
        ui.frame(0.);
        let (x, y) = ui.find("inspect-adjust").expect("Video adjustment tab");
        ui.pointer_down(x, y);
        ui.pointer_up(x, y);
        ui.settle_all();
        ui.frame(0.02);
        for key in [
            "asset-tools",
            "asset-drag-source",
            "wheel-0",
            "adjust-Exposure",
            "sequence-tabs",
            "edit-split",
            "timeline-ruler",
            "tile-one-false",
            "tile-one-true",
            "edit-undo",
        ] {
            assert!(ui.find(key).is_some(), "missing {key}");
        }
        // Project and output controls are mounted only by Monitor.
        assert!(ui.find("edit-menu").is_none() && ui.find("edit-export").is_none());
        // Preview paints the proposed sequence and fences ordinary editing.
        // Dismissal immediately restores both the original tiles and tools.
        let mut draft = (*ui.state.nle.edit).clone();
        draft.clips[0].id = "proposed".to_owned();
        ui.update(|s, _| s.nle.review(Some(Arc::new(draft))));
        ui.frame(0.05);
        assert!(ui.find("tile-proposed-false").is_some());
        assert!(ui.find("tile-one-false").is_none());
        assert!(ui.find("edit-split").is_none());
        assert!(ui.find("edit-output").is_none());
        assert_eq!(ui.state.nle.edit.clips[0].id, "one");
        ui.update(|s, _| s.nle.review(None));
        ui.frame(0.06);
        assert!(ui.find("tile-one-false").is_some());
        assert!(ui.find("edit-split").is_some());
    }
}

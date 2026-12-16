//! A single source stack, presented as a rail, a shelf or a contact sheet.
use super::*;
use crate::rune_studio::{monitor, panel_frame as frame, source_tools};
use crate::workspace::MonitorTarget;
use rune::{Cursor, Phase};

pub(in crate::rune_studio) struct SourceDrag {
    scene: String,
    before: Vec<String>,
    from: usize,
    to: usize,
}

#[derive(Clone, Copy)]
struct Grid {
    columns: usize,
    width: f32,
    height: f32,
    shelf: bool,
    compact: bool,
    large: bool,
}

impl Grid {
    fn new(w: f32, h: f32, count: usize, rows: bool) -> Self {
        let compact = rows || h < 86.;
        let shelf = h < 86. || (!rows && w >= 380. && h < 265.);
        let columns = if shelf { count.max(1) } else if rows { 1 } else {
            ((w - frame::INSET) / 222.).floor().max(1.) as usize
        }.min(count.max(1));
        let large = !compact && (shelf && h >= 163. || !shelf && w >= 460.);
        let width = if rows && !shelf { (w - 2. * frame::INSET).max(92.) } else if compact { 182. } else if shelf {
            ((h - 90.) * 1.78).clamp(190., 268.)
        } else {
            ((w - frame::INSET * 2. - frame::GAP * (columns - 1) as f32) / columns as f32).floor().clamp(92., 480.)
        };
        let height = if rows && !shelf { 34. } else if compact { 28. } else if large {
            let full = (width - 10.) * 9. / 16. + 43.;
            if shelf { full.min(h - frame::BAR - 12.) } else { full }
        } else if shelf { 48. } else { 58. };
        Self { columns, width, height, shelf, compact, large }
    }

    fn destination(self, from: usize, count: usize, dx: f32, dy: f32) -> usize {
        frame::drop_index(from, count, self.columns, self.width, self.height, dx, dy)
    }
}

fn drag_target(tile: El, grid: Grid, index: usize, moving: bool) -> El {
    tile.cursor(if moving { Cursor::Grabbing } else { Cursor::Grab })
        .help("Drag to reorder · 1 is in front")
        .on_drag(move |s: &mut Studio, d, _| {
            if d.cancelled() { s.source_tools.reorder = None; return; }
            let Some(l) = &s.live else { return };
            let p = &l.snapshot.project;
            if matches!(d.phase, Phase::Down) {
                s.source_tools.reorder = Some(SourceDrag {
                    scene: p.active_scene.clone(), before: p.source_stack(), from: index, to: index,
                });
            }
            let Some(drag) = &mut s.source_tools.reorder else { return };
            if !l.snapshot.can_stack_sources() || s.source_tools.locked || drag.scene != p.active_scene || drag.before != p.source_stack()
                || drag.from >= drag.before.len() {
                s.source_tools.reorder = None;
                return;
            }
            drag.to = grid.destination(drag.from, drag.before.len(), d.dx, d.dy);
            if matches!(d.phase, Phase::Up) {
                let Some(drag) = s.source_tools.reorder.take() else { return };
                if drag.to == drag.from { return; }
                let mut after = drag.before.clone();
                let id = after.remove(drag.from);
                after.insert(drag.to, id);
                s.send(RoomCommand::SourceOrder { scene: drag.scene, before: drag.before, after });
            }
        })
}

fn grip() -> El {
    let mut dots = col().gap(2.);
    for _ in 0..3 {
        let dot = || el().size(2., 2.).radius(1.).fill(color(MUTED));
        dots = dots.child(row().gap(2.).child(dot()).child(dot()));
    }
    dots
}

fn device(s: &Studio, lane: &crate::model::Lane, index: Option<usize>, grid: Grid,
    selected: bool, reorder: bool) -> El {
    let l = s.live.as_ref().unwrap();
    let snap = &l.snapshot;
    let p = &snap.project;
    let source = &lane.source;
    let kind = p.inputs.get(source).map_or(source.as_str(), |b| b.kind.as_str());
    let (icon, kind_name, ready) = match kind {
        "camera" => ("camera", "Camera", slot_ready(snap, source)),
        "microphone" => ("mic", "Microphone", if source == "microphone" {
            snap.audio_frames > 0
        } else { snap.input_status.get(source).is_some_and(|v| v.frames > 0) }),
        "screen" => ("screen", "Screen", snap.frame_age_ms[1] >= 0.),
        _ => ("image", "Media", snap.source_frames[2] > 0),
    };
    let disconnected = kind == "camera" && selected_device_id(snap, source, kind)
        .is_some_and(|id| !snap.cameras.as_array().is_some_and(|devices| devices.iter().any(|d| d["id"] == id)));
    let video = index.is_some();
    let preview = (video && !grid.compact).then(|| monitor::surface(l, &MonitorTarget::Source(source.clone()), 0)).flatten();
    let ready = preview.is_some() || (ready && !disconnected);
    let detail = if ready { kind_name } else if disconnected { "Disconnected" } else { "Standby" };
    let drag = s.source_tools.reorder.as_ref().filter(|d| reorder && d.scene == p.active_scene);
    let moving = drag.is_some_and(|d| Some(d.from) == index);
    let target = drag.is_some_and(|d| d.from != d.to && Some(d.to) == index);
    let card = grid.large && video;
    let w = grid.width;
    let h = if !video && !grid.compact { 46. } else { grid.height };
    let mut entry = (if card { col() } else { row().items_center() })
        .key(format!("source-row-{}",lane.id)).size(w,h).gap(3.)
        .padding(if grid.compact { 2. } else { 5. })
        .radius(frame::RADIUS)
        .fill(color(if selected || target { theme::TRACK_SELECTED } else { theme::TRACK }))
        .border(1.,color(if target { MINT } else if selected { 0x4c9a80 } else { theme::SEAM }))
        .hover_fill(color(if selected { theme::SELECTED_HOVER } else { SURFACE }));
    let inspect = source.clone();
    let clip = p.production.sequences.get("main").and_then(|seq| seq.placements.iter()
        .find(|c| c.source == *source).map(|c| c.id.clone()));
    let select = move |s: &mut Studio| {
        open_source(s, &inspect, PanelId::Sources, format!("device-{inspect}"));
        if clip.is_some() { s.send(RoomCommand::Select { clip: clip.clone() }); }
    };
    let mut main = row().items_center().gap(frame::GAP).min_w(0.).h_full().grow(1.)
        .key(format!("source-select-{source}")).role("button").label(lane.label.clone()).focusable(true)
        .on_press(select.clone());
    if let Some(i) = index.filter(|_| reorder || grid.compact) {
        if reorder && w > 205. && !grid.shelf { main = main.child(grip()); }
        main = main.child(title(format!("{:02}",i+1),11.,650.,if selected || moving { MINT } else { MUTED }).w(17.));
    }
    let mut picture = el().fill(color(BG)).center().clip_rounded(frame::CONTROL).radius(frame::CONTROL);
    if let Some(surface) = preview {
        picture = picture.native_surface(&surface, SurfaceFit::Fit);
    } else {
        picture = picture.child(glyph(icon, if card { 24. } else { 15. }, MUTED));
    }
    if card {
        let mut thumb = picture.w_full().h(0.).grow(1.).key(format!("source-picture-{source}")).on_press(select);
        if let Some(i) = index.filter(|_| reorder) { thumb = drag_target(thumb, grid, i, moving); }
        entry = entry.child(thumb);
    } else if !grid.compact && video && w >= 238. {
        main = main.child(picture.size(if w > 276. { 68. } else { 50. }, if w > 276. { 38. } else { 28. }));
    } else {
        main = main.child(glyph(icon,14.,MUTED));
    }
    let mut label = col().w(0.).min_w(0.).grow(1.).gap(3.).child(
        title(&lane.label,12.,600.,if selected { MINT } else { TEXT }).help_when_truncated(&lane.label).min_w(0.).w_full());
    if !card && !grid.compact {
        label = label.child(frame::status(detail,ready));
    }
    main = main.child(label);
    if let Some(i) = index.filter(|_| reorder) { main = drag_target(main, grid, i, moving); }
    let mut line = row().w_full().items_center().gap(3.).child(main);
    if card || grid.compact {
        line = line.child(el().size(5.,5.).radius(2.5).fill(color(if ready { MINT } else {theme::GRIP})).help(detail));
    }
    let key = source.clone();
    line = line.child(tool(&format!("device-{source}"), "settings", &format!("{} settings",lane.label),false,
        move |s| {
            if source_tools::inspect_source(s, &key) {
                load_camera_info(s, &key);
                s.source_tools.input = true;
            } else {
                open_source(s, &key, PanelId::Sources, format!("device-{key}"));
            }
        }).size(22.,22.));
    entry = entry.child(if card { line.h(25.) } else { line.h_full() });
    if target {
        let before = drag.is_some_and(|d| d.to < d.from);
        let marker = if grid.columns == 1 && !grid.shelf {
            el().absolute(3.,if before {0.} else {h-3.}).size(w-6.,2.)
        } else { el().absolute(if before {0.} else {w-3.},3.).size(2.,h-6.) };
        entry = entry.child(marker.fill(color(MINT)).radius(1.));
    }
    if moving { entry.opacity(0.62) } else { entry }
}

pub(in crate::rune_studio) fn panel(s: &Studio, w: f32, h: f32) -> El {
    let l = s.live.as_ref().unwrap();
    let snap = &l.snapshot;
    let p = &snap.project;
    let ids = p.source_stack();
    let mut grid = Grid::new(w,h,ids.len(),s.compact_view(PanelId::Sources));
    if s.panel_view(PanelId::Sources) == crate::workspace::PanelView::Tiles
        && !grid.shelf && !grid.compact {
        grid.large = true;
        grid.height = (grid.width - 10.) * 9. / 16. + 43.;
    }
    let reorder = snap.can_stack_sources() && source_tools::available(s) && !s.source_tools.locked;
    let selected = source_tools::selected(s);
    let mut body = col().key("sources-panel").role("group").label("Sources")
        .w_full().h_full().min_w(0.).min_h(0.).clip_rounded(0.).fill(color(PANEL));
    if !grid.compact || !grid.shelf {
        let mut bar = row().w_full().h(frame::BAR).items_center().gap(frame::GAP).px(frame::INSET);
        if s.header_label(PanelId::Sources) { bar = bar.child(title("Sources",13.,650.,TEXT)); }
        let hint = if reorder { "Front to back" } else if p.mounted_set.is_some() { "Set order" } else if s.source_tools.locked { "Sources locked" } else { "Video inputs" };
        if !s.header_label(PanelId::Sources) || w >= 250. {
            bar = bar.child(title(hint,11.,550.,MUTED).help(if reorder {
                "Drag a picture or name to change the layer order"
            } else if s.source_tools.locked { "Unlock sources in the Monitor to reorder" }
              else { "Choose Live program without a set to change the layer order" }));
        }
        body = body.child(bar.child(el().grow(1.)).child(list_add(PanelId::Sources)));
    }
    let mut list = if grid.shelf { row().items_center() } else { col().w_full() };
    list = list.key("panel-scroll-sources").min_h(0.).min_w(0.).gap(frame::GAP);
    let mut line = row().gap(frame::GAP);
    for (i,id) in ids.iter().enumerate() {
        let Some(lane) = p.lanes.iter().find(|lane| lane.source == *id) else { continue };
        let active = selected.as_ref().is_some_and(|hit| source_tools::id(hit) == id);
        line = line.child(device(s,lane,Some(i),grid,active,reorder));
        if i % grid.columns + 1 == grid.columns || i+1 == ids.len() {
            list = list.child(line);
            line = row().gap(frame::GAP);
        }
    }
    let mut sound = false;
    for lane in p.lanes.iter().filter(|lane| lane.kind != "graphics" && !ids.contains(&lane.source)) {
        if !grid.shelf && !sound {
            list = list.child(title("Audio",11.,600.,MUTED).h(22.));
        }
        sound = true;
        list = list.child(device(s,lane,None,grid,false,false));
    }
    let mut available = false;
    for camera in snap.cameras.as_array().into_iter().flatten() {
        let (Some(id), Some(name)) = (camera["id"].as_str(), camera["name"].as_str()) else { continue };
        if device_used_elsewhere(snap, "", "camera", id) { continue; }
        if !grid.shelf && !available { list = list.child(title("Available",11.,600.,MUTED).h(22.)); }
        available = true;
        let device = id.to_owned();
        list = list.child(row().key(format!("available-camera-{id}")).items_center().gap(6.).px(8.)
            .size(grid.width,if grid.compact {28.} else {38.}).radius(frame::RADIUS)
            .border(1.,color(theme::SEAM)).hover_fill(color(SURFACE))
            .role("button").label(format!("Add {name}")).focusable(true)
            .child(glyph("camera",14.,MUTED))
            .child(title(name,12.,500.,TEXT).min_w(0.).grow(1.))
            .child(glyph("plus",13.,MUTED))
            .disabled(input_selection_locked(snap))
            .on_press(move |s: &mut Studio| s.send(RoomCommand::AddInput {kind:"camera".into(),device:device.clone()})));
    }
    if ids.is_empty() && !sound && !available && !grid.compact {
        list = list.child(title("Add a camera, screen or microphone with +",12.,500.,MUTED).wrap());
    }
    if grid.shelf {
        let mut rail = row().items_center().min_w(0.).w_full().grow(1.).h(0.).px(if grid.compact {2.} else {frame::INSET})
            .child(list.w(0.).grow(1.).scroll_x());
        if grid.compact { rail = rail.child(list_add(PanelId::Sources)); }
        body.child(rail)
    } else {
        body.child(list.h(0.).grow(1.).px(frame::INSET).scroll(Default::default()))
    }
}

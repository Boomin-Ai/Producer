//! Operator chrome. Features provide their controls; the frame owns their bounds.
use super::*;
use crate::workspace::{HeaderMode, Panel};

pub(super) fn surface(id: PanelId, panel: &Panel) -> El {
    let frame = col()
        .key(format!("dock-{}-{}", panel.edge.key(), id.key()))
        .label(id.label())
        .min_h(0.).min_w(0.).grow(panel.weight)
        .clip_rounded(0.).padding(6.).gap(3.);
    let frame = if theme::orbital() {
        frame.radius(10.).clip_rounded(10.).padding(8.).gap(5.)
            .gradient(color(0x122b2a), color(PANEL)).border(1., color(0x27423e))
    } else { frame };
    if panel.edge.side() { frame.h(0.) } else { frame.w(0.) }
}

pub(super) fn header(s: &Studio, id: PanelId, mode: HeaderMode, split: bool) -> Option<El> {
    if id == PanelId::Publish && mode == HeaderMode::Hidden { return None; }
    let action = match id {
        PanelId::Controls if mode != HeaderMode::Hidden && s.live.as_ref().is_some_and(|l| {
            let p = &l.snapshot.project;
            p.mounted_set.is_some() || p.production.sets.keys().any(|id| id != "room-scene")
        }) => Some(panels::edit_set_button()),
        PanelId::Sources => Some(panels::list_add(id)),
        PanelId::Publish => publish::header_actions(s, split),
        PanelId::QuickControls if mode != HeaderMode::Hidden => Some(quick_controls::column_picker(s)),
        PanelId::Timeline => Some(command("close-timeline", "×", false, RoomCommand::Workspace {
            command: WorkspaceCommand::Visibility { panel: id, visible: false }
        }).label("Close Timeline").help("Close Timeline").size(24., 24.).padding(0.)),
        _ => None,
    };
    let mode = if s.panel_labels() { mode } else { HeaderMode::Hidden };
    let detail = match id {
        PanelId::Mixer => Some("48 kHz"),
        PanelId::Sound if s.sound_library => Some("Add sounds"),
        _ => None,
    };
    if mode == HeaderMode::Hidden && action.is_none() { return None; }
    let mut bar = row().items_center().gap(4.).key(format!("frame-heading-{}", id.key()));
    if mode != HeaderMode::Hidden {
        let compact = mode == HeaderMode::Compact;
        if id == PanelId::Controls {
            bar = bar.h(22.).child(title(id.label(), 11., 550., MUTED));
        } else {
            bar = bar.h(if compact { 22. } else { 30. })
                .child(title(id.label(), if compact { 11. } else { 15. }, 650., TEXT));
        }
    }
    bar = bar.child(el().grow(1.));
    if mode == HeaderMode::Standard {
        if let Some(text) = detail { bar = bar.child(title(text, 11., 500., MUTED)); }
    }
    if let Some(action) = action { bar = bar.child(action); }
    Some(bar)
}

pub(super) fn scroll_body(id: PanelId, content: El) -> El {
    col().key(format!("panel-scroll-{}", id.key())).h(0.).grow(1.).min_h(0.).w_full()
        .child(content).scroll(Default::default())
}

// Shared internal geometry across side docks, shelves and center cells.
pub(super) const INSET: f32 = 8.;
pub(super) const GAP: f32 = 6.;
pub(super) const RADIUS: f32 = 7.;
pub(super) const CONTROL: f32 = 5.;
pub(super) const BAR: f32 = 38.;

pub(super) fn drop_index(from: usize, count: usize, columns: usize, w: f32, h: f32, dx: f32, dy: f32) -> usize {
    let shift = |i: usize, d: f32, span: f32, max: usize| {
        (i as f32 + (d / (span + GAP)).round()).clamp(0., max as f32) as usize
    };
    let x = shift(from % columns, dx, w, columns - 1);
    let y = shift(from / columns, dy, h, (count - 1) / columns);
    (y * columns + x).min(count - 1)
}

pub(super) fn segments() -> El {
    row().gap(2.).items_center().padding(2.).radius(RADIUS).fill(color(BG))
}

pub(super) fn status(label: &str, active: bool) -> El {
    row().gap(5.).items_center()
        .child(el().size(5., 5.).radius(2.5).fill(color(if active { MINT } else { theme::GRIP })))
        .child(title(label, 10., 550., if active { MINT } else { MUTED }))
}

pub(super) const DETAIL:f32=27.;
pub(super) fn view_label(view:crate::workspace::PanelView)->(&'static str,&'static str){
    use crate::workspace::PanelView::*;
    match view {
        Auto=>("auto","Auto"),
        Tiles=>("tiles","Tiles"),Meters=>("meters","Meters"),Stage=>("stage","Stage"),
        Compact=>("compact","Compact"),Expanded=>("expanded","Expanded"),
        List=>("list","List"),Player=>("player","Player"),Waveform=>("waveform","Waveform"),
        Filmstrip=>("filmstrip","Filmstrip"),Focus=>("focus","Focus"),Clean=>("clean","Clean"),Gallery=>("gallery","Gallery"),
        Director=>("director","Director"),Calendar=>("calendar","Calendar"),Directory=>("directory","Directory"),
    }
}
pub(super) fn view_hint(id:PanelId,view:crate::workspace::PanelView)->&'static str{
    use crate::workspace::PanelView::*;
    match view {
        Auto if id==PanelId::Clips=>"Time list with one selected preview",
        Auto=>"Adapts as you resize the panel",
        Compact=>match id {
            PanelId::Clips=>"Timestamps and playback without thumbnails",
            PanelId::Sources=>"Indexed rows without camera previews",
            PanelId::Scenes=>"Scene names and program status",
            PanelId::Controls=>"Layout names without thumbnails",
            PanelId::People=>"Guest names and stage controls",
            PanelId::Mixer=>"Horizontal faders and meters",
            PanelId::QuickControls=>"Small shortcuts and a single shelf",
            PanelId::Timeline=>"Short lanes with optional filmstrips",
            PanelId::Assets=>"List view with small previews",
            PanelId::Inspector=>"Groups start closed. Click to expand.",
            PanelId::Assistant=>"Chat without a preview column",
            PanelId::Network=>"Connection status without logos",
            PanelId::Publish=>"Compact queue and vertical history",
            PanelId::Sound | PanelId::Dj=>"Inline levels and playback controls",
            _=>"Slim controls for more picture space",
        },
        Tiles=>"Large source previews, even in a side dock",
        Meters=>"Watch input peaks and stereo output without faders",
        Stage=>"Show people and stage controls before invitation tools",
        Gallery if id==PanelId::Scenes=>"A preview grid with scene names",
        Focus if id==PanelId::Assistant=>"Conversation and approvals without suggestions",
        List if id==PanelId::Sound=>"One sound per row",
        List if id==PanelId::QuickControls=>"One shortcut per row",
        Expanded=>match id {
            PanelId::QuickControls=>"Action pads with live status and key assignments",
            PanelId::Sound=>"Soundboard with pad controls and progress",
            PanelId::Dj=>"Deck waveforms, mixer and music library",
            PanelId::Assets=>"Larger thumbnails and media details",
            PanelId::Timeline=>"Taller tracks, sequence details and performance",
            PanelId::Inspector=>"Open groups and selection details",
            PanelId::Sources=>"Input count, stacking order and device status",
            PanelId::Scenes=>"Scene count and current scene",
            PanelId::Controls=>"Show timing, layouts and source assignments",
            PanelId::People=>"Waiting count, guest previews and stage controls",
            PanelId::Mixer=>"Stereo output, faders and input processing",
            PanelId::Assistant=>"Conversation with studio context when space permits",
            PanelId::Publish=>"Clip previews, captions and publishing details",
            PanelId::Network=>"Contacts and available studio details",
            PanelId::Clips=>"Review the selected clip with capture status",
            _=>"Program format and live monitoring details",

        },
        List=>"Single-column controls",Player=>"One deck at a time without changing the mix",
        Filmstrip=>"Browse frames across each clip",Waveform=>"Emphasize the waveform inside each clip",
        Director=>"Keep the show rundown open",
        Calendar=>"Plan posts by day",
        Directory=>"Browse studios and connections",
        Clean=>"Picture only. Use the corner button to restore controls.",
        Focus=>"Keep one control group open at a time",Gallery=>"Thumbnails for every clip",
    }
}
pub(super) fn details(s:&Studio,id:PanelId,w:f32)->El{
    let live=s.live.as_ref().unwrap();
    let p=&live.snapshot.project;
    let n=&s.nle;
    let text=match id{
        PanelId::Sources=>format!("{} inputs · {}",p.lanes.len(),if p.mounted_set.is_some() {"Set order"}else{"Front to back"}),
        PanelId::Scenes=>format!("{} scenes · {}",p.room_scenes.len(),p.room_scenes.get(&p.active_scene).map_or(p.active_scene.as_str(), |scene|scene.name.as_str())),
        PanelId::Mixer=>format!("Program · Stereo · 48 kHz{}",if live.snapshot.recording{" · Recording"}else{""}),
        PanelId::People=>live.handle.waiting_guests.try_lock().map_or_else(|_|"Green room".into(),|g|format!("{} waiting backstage",g.len())),
        PanelId::Clips=>live.clip_view.as_ref().map_or_else(||"Clips".into(),|(st,_)|format!("{} · {}s",if st.enabled{"Capturing"}else{"Capture off"},st.settings.seconds)),
        PanelId::Assistant=>if s.chat.busy(){"Working…"}else{"Ready for a question"}.into(),
        PanelId::Assets=>format!("{} assets · {} clips",n.edit.assets.len(),n.edit.clips.len()),
        PanelId::Timeline=>format!("{} clips   ·   {} fps   ·   {:.1} s",n.edit.clips.len(),n.edit.fps,n.edit.duration() as f64 / n.edit.fps.max(1) as f64),
        PanelId::Inspector=>if n.private() {"Private timeline"}else{"Live source"}.into(),
        PanelId::QuickControls=>format!("{} shortcuts · {} sections",p.workspace.shortcuts().count(),p.workspace.shortcut_sections.len()),
        PanelId::Sound=>format!("{} pads · {} active",live.handle.studio_audio.room_sounds("",0,1).total,live.handle.studio_audio.status().active_sounds.len()),
        PanelId::Dj=>live.handle.studio_audio.status().now_playing.map_or_else(||"Music · Standby".into(),|m|format!("Playing · {m}")),
        PanelId::Controls=>p.mounted_set.as_ref().map_or_else(||"Studio scene".into(),|id|format!("On Program · {id}")),
        PanelId::Network=>format!("Studio · {}",p.production.title),
        PanelId::Publish=>if s.publish.composing{"Draft · Review before publishing"}else{"Publishing queue"}.into(),
        _=>id.label().into(),
    };
    let mut bar=row().key(format!("detail-{}",id.key())).w_full().h(DETAIL).items_center().px(INSET).gap(GAP).fill(color(theme::TRANSPORT));
    if w>=330. && id==PanelId::Timeline { bar=bar.child(title(n.monitor_readout(),11.,550.,MINT)); }
    bar.child(title(&text,11.,510.,MUTED).min_w(0.).grow(1.).help(text.clone()))
}

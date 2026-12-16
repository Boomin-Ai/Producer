//! Guest video and stage controls share geometry across docks and the center.
use super::*;
use crate::rune_studio::{monitor, panel_frame as frame, rehearsal};
use crate::workspace::MonitorTarget;

pub(super) fn panel(s: &Studio, w: f32, h: f32) -> El {
    if h <= 48. {
        return compact(s);
    }
    let mut panel = col()
        .key("people-panel")
        .role("group")
        .label("People")
        .w_full()
        .h_full()
        .min_w(0.)
        .min_h(0.)
        .clip_rounded(0.)
        .fill(color(PANEL));
    let mut bar = row()
        .h(frame::BAR)
        .items_center()
        .gap(frame::GAP)
        .px(frame::INSET);
    if s.header_label(PanelId::People) && w >= 245. {
        bar = bar.child(title("People", 13., 650., TEXT));
    }
    let width = (w - 2. * frame::INSET).max(1.);
    let height = (h - frame::BAR - frame::INSET).max(1.);
    let body = col()
        .key("panel-scroll-people")
        .min_h(0.)
        .min_w(0.)
        .h(0.)
        .grow(1.)
        .px(frame::INSET)
        .gap(frame::GAP);
    if rehearsal::active(s) {
        bar = bar.child(
            title("Rehearsal", 11., 600., MUTED)
                .help("Local footage · No invitations or guest calls"),
        );
        if w > 370. {
            let label = if rehearsal::broadcast(s) { "Local inputs" } else { "Roadside interview" };
            bar = bar.child(title(label, 11., 550., TEXT));
        }
        bar = bar
            .child(el().grow(1.))
            .child(take_button(s, "studio", "Both"));
        panel = panel.child(bar);
        return panel.child(
            body.child(interview(s, width, height))
                .scroll(Default::default()),
        );
    }
    let live = s.live.as_ref().unwrap();
    let staged = stage_guests(s).iter().flatten().count();
    let waiting = live
        .handle
        .waiting_guests
        .try_lock()
        .map_or(0, |queue| queue.len());
    if staged > 0 {
        bar = bar.child(frame::status(&format!("{staged} on stage"), true));
    } else {
        bar = bar.child(title("Green room", 11., 550., MUTED));
    }
    if waiting > 0 && w > 270. {
        bar = bar.child(title(format!("{waiting} waiting"), 11., 550., 0xe9b666));
    }
    bar = bar.child(el().grow(1.)).child(trigger(s));
    panel
        .child(bar)
        .child(roster(s, body, false, width, height).scroll(Default::default()))
}

pub(super) fn empty(w: f32, h: f32) -> El {
    if h < 125. || w < 160. {
        return title("No guests yet", 11., 500., MUTED);
    }
    let mut hint = col()
        .key("people-empty")
        .w_full()
        .h((h - 42.).clamp(68., 240.))
        .radius(frame::RADIUS)
        .fill(color(SURFACE))
        .center()
        .gap(frame::GAP)
        .child(panels::glyph("profile", 20., MUTED))
        .child(title("No guests yet", 12., 600., TEXT));
    if w >= 204. && h >= 158. {
        hint = hint.child(title("Invite a guest to join backstage", 11., 500., MUTED));
    }
    hint
}

pub(super) fn card() -> El {
    col()
        .min_w(0.)
        .gap(frame::GAP)
        .padding(frame::GAP)
        .radius(frame::RADIUS)
        .fill(color(SURFACE))
}

pub(super) fn portrait(key: &str, surface: Option<&NativeSurface>, w: f32, h: f32) -> El {
    let tile = el()
        .key(key.to_owned())
        .size(w, h)
        .clip_rounded(frame::CONTROL)
        .fill(color(BG))
        .center();
    match surface {
        Some(feed) => tile.native_surface(feed, SurfaceFit::Fit),
        None => tile
            .child(panels::glyph("camera", 16., MUTED))
            .help("Waiting for video"),
    }
}

pub(super) fn identity(name: &str, staged: bool) -> El {
    col()
        .min_w(0.)
        .grow(1.)
        .gap(2.)
        .child(title(name, 12., 650., TEXT).help_when_truncated(name))
        .child(frame::status(
            if staged { "On stage" } else { "Backstage" },
            staged,
        ))
}

// Only the local demo room uses scene cuts for its two prerecorded people.
// An old button must never take a scene after leaving the room or changing shots.
fn take_button(s: &Studio, id: &'static str, label: &'static str) -> El {
    let project = &s.live.as_ref().unwrap().snapshot.project;
    let from = project.active_scene.clone();
    let current = from == id;
    let ready = project.room_scenes.contains_key(id);
    let description = match id {
        "studio" => "Show both speakers",
        "host" => "Take host solo",
        _ => "Take guest solo",
    };
    button(format!("people-take-{id}"), label, current, move |s| {
        if !rehearsal::active(s) {
            return;
        }
        let Some(live) = &s.live else { return };
        let p = &live.snapshot.project;
        if p.active_scene == from && id != from && p.room_scenes.contains_key(id) {
            s.send(RoomCommand::SceneTake {
                id: id.to_owned(),
                from: from.clone(),
                mix_ms: 0,
            });
        }
    })
    .h(26.)
    .label(description)
    .help(description)
    .checked(current)
    .disabled(!ready || current)
}

pub(super) fn strip(s: &Studio) -> El {
    row()
        .key("compact-people")
        .role("group")
        .label("People")
        .h(34.)
        .items_center()
        .gap(frame::GAP)
        .min_w(0.)
        .scroll_x()
        .child(title("Rehearsal", 11., 550., MUTED))
        .child(take_button(s, "host", "Host"))
        .child(take_button(s, "studio", "Both"))
        .child(take_button(s, "guest", "Guest"))
}

#[derive(Clone, Copy)]
struct Pair {
    across: bool,
    width: f32,
    video_h: f32,
}

impl Pair {
    fn new(w: f32, h: f32) -> Self {
        // Fit two full 16:9 pictures down a tall rail or across a shelf.
        let across = w >= 392. && h < w * 9. / 16. + 110.;
        let width = if across { (w - frame::GAP) * 0.5 } else { w };
        let room = if across { h } else { (h - frame::GAP) * 0.5 };
        let video_h = ((width - 2. * frame::GAP) * 9. / 16.).min(room - 54.);
        Self {
            across,
            width,
            video_h: if video_h < 54. { 0. } else { video_h },
        }
    }
}

fn interview(s: &Studio, w: f32, h: f32) -> El {
    let live = s.live.as_ref().unwrap();
    let on = &live.snapshot.project.active_scene;
    let stage = s.panel_view(PanelId::People) == crate::workspace::PanelView::Stage;
    let g = Pair::new(w, if stage && w >= 392. {h.min(w * 0.5)} else {h});
    let mut pair = (if g.across { row() } else { col() }).gap(frame::GAP);
    for (scene, source, name) in [("host", "camera", "Host"), ("guest", "movie", "Guest")] {
        let mut person = card().key(format!("people-{scene}")).w(g.width);
        let staged = on == scene || (on == "studio" && (!rehearsal::broadcast(s) || scene=="host"));
        let mut line = row().gap(frame::GAP).items_center().min_w(0.);
        if !s.compact_view(PanelId::People) && (g.video_h > 0. || g.width >= 214.) {
            let surface = monitor::surface(live, &MonitorTarget::Source(source.to_owned()), 0);
            let key = format!("people-picture-{scene}");
            // Beside the name in a shallow shelf, spare width can show a much
            // larger image than the short letterboxed strip above the controls.
            let inline = ((g.width - 166.) * 9. / 16.)
                .min(h - 2. * frame::GAP)
                .min(108.);
            if g.across && inline > g.video_h && inline >= 48. {
                line = line.child(portrait(&key, surface.as_ref(), inline * 16. / 9., inline));
            } else if g.video_h > 0. {
                person = person.child(portrait(
                    &key,
                    surface.as_ref(),
                    g.width - 2. * frame::GAP,
                    g.video_h,
                ));
            } else {
                line = line.child(portrait(&key, surface.as_ref(), 50., 30.));
            }
        }
        line = line
            .child(identity(name, staged))
            .child(take_button(s, scene, "Solo"));
        pair = pair.child(person.child(line));
    }
    pair
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check_direct_guest<const W: u16, const H: u16>() {
        let root = tempfile::tempdir().unwrap();
        let (handle, commands, _) = engine::initial_room(root.path()).unwrap();
        let mut snapshot = handle.snapshot();
        snapshot.producer_rtc = serde_json::json!({
            "phase":"connected", "role":"host", "displayName":"Backstage guest",
            "sessionId":"old-guest", "stats":{"currentRoundTripTime":0.07},
        });
        let mut state = Studio::new(root.path().into());
        state.live = Some(Live {
            handle,
            snapshot,
            performance: StudioPerformance::new(0),
            clip_view: Some(Default::default()),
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
            state,
            |s, _| panel(s, W as f32, H as f32),
            (W as f32, H as f32),
            rune::Env::default(),
        );
        rt.frame(0.);
        rt.settle_all();
        for key in [
            "people-session",
            "rtc-stage",
            "card-mute",
            "card-remove",
            "card-details",
        ] {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("Missing {key}"));
            assert!(
                x > 0. && x < W as f32 && y > 0. && y < H as f32,
                "{key} outside {W}x{H} at {x}, {y}"
            );
        }
        assert!(rt.find("people-take-host").is_none());
        // The real handle has no active session, although the stale view still has an old guest.
        let (x, y) = rt.find("rtc-stage").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.05);
        assert!(!rt.state.people.busy());
        let (x, y) = rt.find("card-details").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        assert!(rt.state.people.details);
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn real_guest_fits_docks_and_cannot_stage_a_stale_session() {
        check_direct_guest::<240, 540>();
        check_direct_guest::<820, 190>();
        check_direct_guest::<820, 580>();
    }

    #[test]
    fn two_pictures_fit_rail_shelf_and_center() {
        for (w, h, across) in [
            (226., 560., false),
            (680., 164., true),
            (800., 500., true),
            (440., 720., false),
            (700., 710., false),
        ] {
            let pair = Pair::new(w, h);
            assert_eq!(pair.across, across);
            assert!(pair.video_h >= 54.);
            let width = if across {
                2. * pair.width + frame::GAP
            } else {
                pair.width
            };
            let height = if across {
                pair.video_h + 54.
            } else {
                2. * (pair.video_h + 54.) + frame::GAP
            };
            assert!(height <= h && width <= w);
        }
        assert_eq!(Pair::new(500., 73.).video_h, 0.);
    }
}

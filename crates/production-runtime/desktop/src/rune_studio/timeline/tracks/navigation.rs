//! Keep one pointer-relative time mapping for wheels, pinch, ruler and lanes.
//! A single wheel handler consumes both precise deltas, including momentum.
use super::*;

#[derive(Default, Clone, Copy)]
pub(super) struct Vertical {
    pub offset: f32,
    pub viewport: f32,
    pub limit: f32,
    pub overlays: f32,
}

impl Vertical {
    pub fn new(y: f32, height: f32, titles: usize, lanes: usize, scrollable: bool, view: crate::workspace::PanelView) -> (Self, f32) {
        let viewport = (height - RULER - if scrollable { 12. } else { 0. }).max(1.);
        let overlays = titles as f32 * TEXT_ROW;
        let row = ((viewport - overlays) / lanes.max(1) as f32)
            .floor()
            .clamp(35., match view {
                crate::workspace::PanelView::Compact=>42.,
                crate::workspace::PanelView::Expanded=>164.,
                crate::workspace::PanelView::Waveform=>112.,
                _=>94.,
            });
        let limit = (overlays + row * lanes as f32 - viewport).max(0.);
        (
            Self {
                offset: y.clamp(0., limit),
                viewport,
                limit,
                overlays,
            },
            row,
        )
    }

    pub fn wrap(self, content: El, width: f32) -> El {
        let mut viewport = el()
            .key("edit-tracks")
            .size(width, self.viewport)
            .min_h(0.)
            .clip_rounded(0.)
            .instant_changes()
            .child(
                content
                    .absolute(0., -self.offset)
                    .w_full()
                    .h(self.viewport + self.limit),
            );
        if self.limit > 0. {
            let thumb = (self.viewport * self.viewport / (self.limit + self.viewport))
                .max(14.)
                .min(self.viewport);
            let at = self.offset / self.limit * (self.viewport - thumb);
            viewport = viewport.child(
                el().key("edit-scroll-y")
                    .absolute(width - 7., 0.)
                    .size(7., self.viewport)
                    .role("slider")
                    .label("Scroll tracks")
                    .range_value(self.offset.into(), 0., self.limit.into())
                    .on_set_value(move |s: &mut Studio, value, _| {
                        s.nle.ui.track_y = (value as f32).clamp(0., self.limit)
                    })
                    .cursor(Cursor::Grab)
                    .child(
                        el().absolute(2., at)
                            .size(4., thumb)
                            .radius(2.)
                            .fill(color(theme::GRIP)),
                    )
                    .on_drag(move |s: &mut Studio, d, _| {
                        if d.phase == Phase::Down {
                            d.data = if (at..=at + thumb).contains(&d.y) {
                                d.y - at
                            } else {
                                thumb / 2.
                            };
                        }
                        if !d.cancelled() {
                            s.nle.ui.track_y = ((d.y - d.data) / (self.viewport - thumb).max(1.))
                                .clamp(0., 1.)
                                * self.limit;
                        }
                    }),
            );
        }
        viewport
    }
}

// The pointer belongs to the viewport. The original trim edge stays anchored
// to the sequence, even when scrolling shifts it out from under the pointer.
pub(super) fn trim_pan(
    ui: &mut Ui,
    view: View,
    c: &Clip,
    left: bool,
    d: &rune::Drag,
    tx: &mut Tx,
) -> f64 {
    let origin = f64::from(d.data);
    if d.cancelled() {
        ui.first = origin;
        return 0.;
    }
    if !matches!(d.phase, Phase::Down | Phase::Up) && d.dx.abs() >= 3. {
        let edge = if left { c.start } else { c.end() };
        let x = ((edge as f64 - origin) / view.span) as f32 * view.width + d.dx;
        let band = (view.width * 0.2).min(22.);
        let drift = x - x.clamp(band, view.width - band);
        // Use the latest accumulated value even on a coalesced burst of
        // pointer events before the next UI layout pass.
        let next = (ui.first + view.delta(drift.clamp(-14., 14.)))
            .clamp(0., pan_limit(view.end, view.span));
        if next != ui.first {
            ui.first = next;
            tx.drag_repeat_after(Duration::from_millis(30));
        }
    }
    ui.first - origin
}

pub(super) fn skim_line(s: &Studio, view: View, canvas: El) -> El {
    if !precision::skim(s) || view.end == 0 || s.nle.playing {
        return canvas;
    }
    let mut canvas = canvas
        .on_pointer_move_local(move |s: &mut Studio, p, _| {
            if p.pressing
                || !(HEADER..HEADER + view.width).contains(&p.x)
                || !(0.0..RULER + view.vertical.viewport).contains(&p.y)
            {
                precision::leave(s);
                return;
            }
            precision::hover(s, view.frame(p.x - HEADER));
        })
        .on_hover_change(|s: &mut Studio, inside, _| {
            if !inside {
                precision::leave(s);
            }
        });
    if let Some(at) = precision::hover_frame(s) {
        let x = view.x(at);
        if (0.0..view.width).contains(&x) {
            canvas = canvas.child(
                el().key("timeline-skim-line")
                    .absolute(HEADER + x, 0.)
                    .size(1., RULER + view.vertical.viewport)
                    .instant_changes()
                    .fill(color(MINT)),
            );
        }
    }
    canvas
}

pub(super) fn attach(canvas: El, view: View) -> El {
    canvas
        .on_magnify(move |s: &mut Studio, event, _| {
            precision::leave(s);
            if event.x < HEADER {
                return true;
            }
            pointer_zoom(s, view, event.x, 1. + f64::from(event.delta));
            true
        })
        .on_wheel(move |s: &mut Studio, event, _| {
            precision::leave(s);
            // Lane headers are fixed in time. Ignore sideways drift, Shift
            // remapping and zoom here, but keep vertical momentum intact.
            if event.x < HEADER {
                let y = &mut s.nle.ui.track_y;
                *y = (y.min(view.vertical.limit) - event.dy).clamp(0., view.vertical.limit);
                return true;
            }
            if event.mods.cmd {
                pointer_zoom(s, view, event.x, (event.dy as f64 * 0.009).exp());
                return true;
            }
            s.nle.end_source();
            let (dx, dy) = if event.mods.shift && event.dx == 0. {
                (event.dy, 0.)
            } else {
                (event.dx, event.dy)
            };
            let ui = &mut s.nle.ui;
            let max_first = pan_limit(view.end, view.span);
            let first = if s.nle.playing {
                view.first
            } else {
                ui.first.min(max_first)
            };
            ui.first = (first - view.delta(dx)).clamp(0., max_first);
            ui.track_y = (ui.track_y.min(view.vertical.limit) - dy).clamp(0., view.vertical.limit);
            true
        })
}

fn pointer_zoom(s: &mut Studio, view: View, x: f32, factor: f64) {
    if !factor.is_finite() || factor <= 0. {
        return;
    }
    s.nle.end_source();
    let ratio = f64::from(((x - HEADER) / view.width).clamp(0., 1.));
    let doc = display(s);
    let old = span(doc, s.nle.ui.zoom);
    let end = doc.duration();
    let first = if s.nle.playing {
        view.first
    } else {
        s.nle.ui.first.min(pan_limit(end, old))
    };
    let anchor = first + old * ratio;
    let zoom = (scale(s.nle.ui.zoom) * factor).clamp(1. / 16., (end as f64 / 2.).max(1.));
    let new = span(doc, zoom);
    s.nle.ui.zoom = zoom;
    s.nle.ui.first = (anchor - new * ratio).clamp(0., pan_limit(end, new));
}

#[cfg(test)]
mod compact_transport_tests {
    use super::*;
    #[test]
    fn short_dock_keeps_ruler_and_track_and_scrolls_secondary_actions() {
        fn geometry<const W: usize>() {
            let width = W as f32;
            let dir = tempfile::tempdir().unwrap();
            let mut studio = Studio::new(dir.path().into());
            let edit = Arc::make_mut(&mut studio.nle.edit);
            edit.assets.insert(
                "a".into(),
                Asset {
                    id: "a".into(),
                    name: "Synthetic".into(),
                    hash: "a".repeat(64),
                    frames: 80,
                    video: true,
                    audio: true,
                    width: 1280,
                    height: 720,
                    ..Default::default()
                },
            );
            edit.clips.push(Clip {
                id: "c".into(),
                asset: "a".into(),
                lane: 1,
                duration: 70,
                ..Default::default()
            });
            let mut ui = rune::Runtime::new(
                studio,
                |s, _| super::super::super::panel(s, W as f32, 96.),
                (width, 96.),
                rune::Env::default(),
            );
            ui.frame(0.);
            ui.settle_all();
            let ruler = ui.presented("timeline-ruler").unwrap().0;
            let clip = ui.presented("tile-c-false").unwrap().0;
            assert!(
                clip[3] >= 30. && clip[1] + clip[3] <= 97. && clip[1] >= ruler[1] + ruler[3],
                "width {width} ruler {ruler:?}, clip {clip:?}"
            );
            let mut missing = vec![
                "edit-split",
                "drop-mode",
                "roll-mode",
                "edit-undo",
                "close-timeline",
            ];
            for _ in 0..20 {
                missing.retain(|key| {
                    ui.find(key)
                        .is_none_or(|(x, y)| x < 0. || x >= width || y < 0. || y > 35.)
                });
                if missing.is_empty() {
                    break;
                }
                ui.wheel_xy(width * 0.5, 15., -90., 0.);
                ui.settle_all();
                ui.frame(0.03);
            }
            assert!(missing.is_empty(), "width {width}, unreachable {missing:?}");
            assert_eq!(ui.presented("timeline-ruler").unwrap().0, ruler);
            assert!(ui.find("edit-menu").is_none());
            assert!(ui.find("edit-export").is_none());
        }
        geometry::<270>();
        geometry::<510>();
        geometry::<960>();
    }
}

#[cfg(test)]
mod precision_tests {
    use super::*;

    #[test]
    fn pinch_and_wheel_zoom_keep_the_frame_under_the_pointer() {
        let root = tempfile::tempdir().unwrap();
        let mut s = Studio::new(root.path().into());
        Arc::make_mut(&mut s.nle.edit).clips.push(Clip {
            id: "one".into(),
            lane: 1,
            duration: 900,
            ..Default::default()
        });
        s.nle.ui.zoom = 3.;
        s.nle.ui.first = 40.;
        let view = View {
            first: 40.,
            span: span(&s.nle.edit, 3.),
            end: 900,
            vertical: Default::default(),
            width: 800.,
        };
        let at = view.first + view.span * 0.75;
        for multiplier in [1.01, 2., 0.8, 0.7, f64::NAN] {
            pointer_zoom(&mut s, view, HEADER + 600., multiplier);
            let anchor = s.nle.ui.first + span(&s.nle.edit, s.nle.ui.zoom) * 0.75;
            assert!((anchor - at).abs() < 1e-6);
        }
    }

    #[test]
    fn dragging_a_trim_at_the_edge_pans_and_cancel_keeps_the_edit() {
        let root = tempfile::tempdir().unwrap();
        let mut s = Studio::new(root.path().into());
        let e = Arc::make_mut(&mut s.nle.edit);
        e.assets.insert(
            "a".into(),
            Asset {
                id: "a".into(),
                name: "Road".into(),
                hash: "a".repeat(64),
                frames: 600,
                video: true,
                width: 1920,
                height: 1080,
                ..Default::default()
            },
        );
        e.clips.push(Clip {
            id: "clip".into(),
            asset: "a".into(),
            lane: 1,
            duration: 240,
            ..Default::default()
        });
        s.nle.seek(60);
        let mut ui = rune::Runtime::new(
            s,
            |s, _| canvas(s, 600., 170.),
            (600., 170.),
            rune::Env::default(),
        );
        ui.frame(0.);
        ui.settle_all();
        let (x, y) = ui.find("trim-clip-false-false").unwrap();
        ui.pointer_move(x, y);
        ui.pointer_down(x, y);
        ui.pointer_move(x + 10., y);
        ui.frame(0.01);
        assert!(ui.state.nle.ui.first > 0.);
        assert!(ui.state.nle.ui.gesture.is_some());
        assert!(precision::picture(&ui.state, 0, 650., 380.).is_some());
        assert_eq!(ui.state.nle.position, 60);
        assert_eq!(ui.state.nle.edit.revision, 0);
        ui.cancel_pointer();
        ui.frame(0.);
        assert!(ui.state.nle.ui.gesture.is_none());
        assert_eq!(ui.state.nle.ui.first, 0.);
        assert!(precision::picture(&ui.state, 0, 650., 380.).is_none());
        assert_eq!(ui.state.nle.edit.clips[0].duration, 240);
        assert_eq!(ui.state.nle.edit.revision, 0);
    }
}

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
                            .fill(color(0x65666a)),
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

pub(super) fn attach(canvas: El, view: View) -> El {
    canvas
        .on_magnify(move |s: &mut Studio, event, _| {
            if event.x < HEADER {
                return true;
            }
            pointer_zoom(s, view, event.x, 1. + f64::from(event.delta));
            true
        })
        .on_wheel(move |s: &mut Studio, event, _| {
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

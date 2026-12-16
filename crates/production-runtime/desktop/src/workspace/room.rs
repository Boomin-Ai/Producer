//! Canonical dock coordinates in logical window pixels. The first 48 and last
//! 26 pixel rows belong to studio chrome and never become placement targets.
use super::*;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct RoomLayout {
    /// Top left, top right, bottom left, bottom right. True means the side owns it.
    pub side_corners: [bool; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub center: Option<CenterGrid>,
    pub monitor: Option<Edge>,
    pub tabbed: [bool; 4],
    pub panel_labels: bool,
    pub center_panel: Option<PanelId>,
    pub pin_program: bool,
    pub actual_size: bool,
    pub maximized: bool,
    pub monitor_percent: Option<u8>,
}

impl RoomLayout {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub fn edit() -> Self {
        Self {
            side_corners: [false, true, false, true],
            ..Self::default()
        }
    }
    pub fn validate(&self) -> Result<()> {
        if let Some(grid) = self.center {
            grid.validate()?;
            if self.monitor.is_some()
                || self.center_panel.is_some()
                || self.monitor_percent.is_some()
            {
                bail!("Conflicting center layouts");
            }
        }
        if matches!(
            self.center_panel,
            Some(PanelId::Timeline | PanelId::Monitor)
        ) {
            bail!("Timeline supports top/bottom docks");
        }
        if self
            .monitor_percent
            .is_some_and(|n| !(25..=75).contains(&n))
        {
            bail!("Monitor split must be between 25% and 75%");
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DockRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl DockRect {
    fn rect(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            x,
            y,
            w: w.max(0.),
            h: h.max(0.),
        }
    }
    pub fn length(self, edge: Edge) -> f32 {
        if edge.side() {
            self.h
        } else {
            self.w
        }
    }
    pub fn offset(self, edge: Edge, x: f32, y: f32) -> f32 {
        if edge.side() {
            y - self.y
        } else {
            x - self.x
        }
    }
    pub fn divider(self, edge: Edge, width: f32) -> Self {
        let padding = (width - 1.) / 2.;
        match edge {
            Edge::Left => Self::rect(self.x + self.w - padding, self.y, width, self.h),
            Edge::Right => Self::rect(self.x - padding - 1., self.y, width, self.h),
            Edge::Top => Self::rect(self.x, self.y + self.h - padding, self.w, width),
            Edge::Bottom => Self::rect(self.x, self.y - padding - 1., self.w, width),
        }
    }
    /// The monitor and its companion share a one-pixel divider. Keep both usable.
    pub fn split(self, edge: Edge, percent: u8) -> (Self, Self) {
        let span = (if edge.side() { self.w } else { self.h } - 1.).max(0.);
        let min = if edge.side() { 200_f32 } else { 126_f32 }.min(span * 0.5);
        let a = (span * percent as f32 / 100.)
            .round()
            .clamp(min, span - min);
        let b = span - a;
        let rect = Self::rect;
        match edge {
            Edge::Left => (
                rect(self.x, self.y, a, self.h),
                rect(self.x + a + 1., self.y, b, self.h),
            ),
            Edge::Right => (
                rect(self.x + b + 1., self.y, a, self.h),
                rect(self.x, self.y, b, self.h),
            ),
            Edge::Top => (
                rect(self.x, self.y, self.w, a),
                rect(self.x, self.y + a + 1., self.w, b),
            ),
            Edge::Bottom => (
                rect(self.x, self.y + b + 1., self.w, a),
                rect(self.x, self.y, self.w, b),
            ),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RoomBounds {
    pub docks: [DockRect; 4],
    pub center: DockRect,
    pub extents: [f32; 4],
}

impl RoomBounds {
    pub fn new(
        width: f32,
        height: f32,
        extents: [f32; 4],
        sides: [bool; 4],
        editing: bool,
    ) -> Self {
        let [l, r, t, b] = extents;
        let [tl, tr, bl, br] = sides;
        let [li, ri, ti, bi] = extents.map(|n| if n > 0. && !editing { n + 1. } else { n });
        let top = 48.;
        let bottom = (height - 26.).max(top);
        let side = |x, size, upper, lower| {
            let y = if upper { top } else { top + ti };
            DockRect::rect(x, y, size, bottom - y - if lower { 0. } else { bi })
        };
        let shelf = |y, size, left, right| {
            let x = if left { li } else { 0. };
            DockRect::rect(x, y, width - x - if right { ri } else { 0. }, size)
        };
        Self {
            docks: [
                side(0., l, tl, bl),
                side(width - r, r, tr, br),
                shelf(top, t, tl, tr),
                shelf(bottom - b, b, bl, br),
            ],
            center: DockRect::rect(li, top + ti, width - li - ri, bottom - top - ti - bi),
            extents,
        }
    }
    pub fn target(self, x: f32, y: f32) -> Option<Edge> {
        Edge::ALL.into_iter().find(|edge| {
            let r = self.docks[*edge as usize];
            r.w > 0. && r.h > 0. && x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
        })
    }
    pub fn restore(self, edge: Edge) -> [f32; 4] {
        let r = self.docks[edge as usize];
        let span = 56_f32.min(r.length(edge));
        match edge {
            Edge::Left | Edge::Right => [
                if edge == Edge::Left {
                    0.
                } else {
                    r.x + r.w - 10.
                },
                r.y + (r.h - span) / 2.,
                10.,
                span,
            ],
            Edge::Top | Edge::Bottom => [
                r.x + (r.w - span) / 2.,
                if edge == Edge::Top {
                    r.y
                } else {
                    r.y + r.h - 10.
                },
                span,
                10.,
            ],
        }
    }
}

impl Workspace {
    pub fn bounds(&self, width: f32, height: f32, editing: bool) -> RoomBounds {
        let extents = if self.layout.maximized && !editing {
            [0.; 4]
        } else {
            self.layout_extents(width, height - 74., editing)
        };
        RoomBounds::new(width, height, extents, self.layout.side_corners, editing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_corner_has_one_owner_and_drops_use_the_painted_region() {
        for mask in 0..16 {
            let corners = std::array::from_fn(|index| mask & (1 << index) != 0);
            for editing in [false, true] {
                let b = RoomBounds::new(1280., 800., [230., 260., 120., 200.], corners, editing);
                for (i, (x, y, side, horizontal)) in [
                    (5., 50., Edge::Left, Edge::Top),
                    (1275., 50., Edge::Right, Edge::Top),
                    (5., 760., Edge::Left, Edge::Bottom),
                    (1275., 760., Edge::Right, Edge::Bottom),
                ]
                .into_iter()
                .enumerate()
                {
                    assert_eq!(
                        b.target(x, y),
                        Some(if corners[i] { side } else { horizontal })
                    );
                }
                for edge in Edge::ALL {
                    let r = b.docks[edge as usize];
                    assert_eq!(b.target(r.x + r.w / 2., r.y + r.h / 2.), Some(edge));
                    assert!(r.y >= 48. && r.y + r.h <= 774.);
                    let g = r.divider(edge, 7.);
                    assert_eq!(r.length(edge), g.length(edge));
                }
                assert_eq!(b.target(500., 300.), None);
                assert_eq!(b.target(10., 40.), None);
                assert_eq!(b.target(500., 795.), None);
                if editing {
                    let area = b
                        .docks
                        .into_iter()
                        .chain([b.center])
                        .map(|r| r.w * r.h)
                        .sum::<f32>();
                    assert_eq!(area, 1280. * 726.);
                }
            }
        }
    }

    #[test]
    fn layout_round_trip_desk_switch_and_reset_leave_previous_workspace_intact() {
        let mut ws = Workspace::default();
        let old = serde_json::to_value(&ws).unwrap();
        assert!(old.get("layout").is_none());
        ws.apply(WorkspaceCommand::EditDesk { enabled: true })
            .unwrap();
        assert_eq!(ws.layout, RoomLayout::edit());
        let layout = RoomLayout {
            monitor: Some(Edge::Top),
            monitor_percent: Some(65),
            center_panel: Some(PanelId::Assets),
            pin_program: true,
            side_corners: [true, false, true, true],
            ..Default::default()
        };
        ws.apply(WorkspaceCommand::SetLayout { layout }).unwrap();
        ws.apply(WorkspaceCommand::EditDesk { enabled: false })
            .unwrap();
        assert!(ws.layout.is_default());
        let mut restored: Workspace =
            serde_json::from_value(serde_json::to_value(&ws).unwrap()).unwrap();
        restored
            .apply(WorkspaceCommand::EditDesk { enabled: true })
            .unwrap();
        assert_eq!(restored.layout, layout);
        restored.apply(WorkspaceCommand::Reset).unwrap();
        assert_eq!(restored.layout, RoomLayout::edit());
        let legacy: Workspace = serde_json::from_value(old).unwrap();
        assert_eq!(legacy, Workspace::default());
    }

    #[test]
    fn split_projects_one_companion_with_no_duplicate_and_never_reparents_timeline() {
        let mut ws = Workspace::default();
        ws.apply(WorkspaceCommand::EditDesk { enabled: true })
            .unwrap();
        let original = ws.clone();
        for edge in Edge::ALL {
            let mut view = ws.clone();
            view.layout.monitor = Some(edge);
            assert!(view.centered(PanelId::Monitor) && view.centered(PanelId::Inspector));
            assert!(!view.at(Edge::Right).contains(&PanelId::Inspector));
            let r = view.bounds(1440., 900., false).center;
            let (a, b) = r.split(edge, 60);
            assert!(a.w > 0. && a.h > 0. && b.w > 0. && b.h > 0.);
            let gap = if edge.side() {
                r.w - a.w - b.w
            } else {
                r.h - a.h - b.h
            };
            assert_eq!(gap, 1.);
        }
        assert!(ws
            .apply(WorkspaceCommand::SetLayout {
                layout: RoomLayout {
                    center_panel: Some(PanelId::Timeline),
                    ..Default::default()
                }
            })
            .is_err());
        assert_eq!(ws, original);
    }

    #[test]
    fn compact_timeline_tracks_pointer_then_collapses_without_losing_height() {
        for edge in [Edge::Top, Edge::Bottom] {
            let mut ws = Workspace::default();
            ws.apply(WorkspaceCommand::Move {
                panel: PanelId::Timeline,
                edge,
            })
            .unwrap();
            ws.apply(Workspace::drag_with_min(edge, 190., false, -94., 96.))
                .unwrap();
            assert_eq!(ws.docks[&edge].size, 96.);
            ws.apply(Workspace::drag_with_min(edge, 96., false, -34., 96.))
                .unwrap();
            assert_eq!(ws.bounds(1200., 780., false).extents[edge as usize], 40.);
            ws.apply(WorkspaceCommand::Collapse {
                edge,
                collapsed: false,
            })
            .unwrap();
            assert_eq!(ws.bounds(1200., 780., false).extents[edge as usize], 96.);
        }
    }
}

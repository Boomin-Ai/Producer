//! Room center membership belongs to the desk. A panel has exactly one home.
//! Old rooms kept Monitor implicit and optionally projected a second panel over
//! it. Read those layouts without changing saved data until a placement edit.
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct CenterGrid {
    panels: [Option<PanelId>; 4],
    pub stacked: bool,
    pub width: u8,
    pub height: u8,
}
impl Default for CenterGrid {
    fn default() -> Self {
        Self {
            panels: [None; 4],
            stacked: false,
            width: 50,
            height: 50,
        }
    }
}

impl CenterGrid {
    pub fn ids(self) -> impl Iterator<Item = PanelId> {
        self.panels.into_iter().flatten()
    }
    pub fn index(self, panel: PanelId) -> Option<usize> {
        self.ids().position(|p| p == panel)
    }
    pub fn len(self) -> usize {
        self.ids().count()
    }
    pub(super) fn validate(self) -> Result<()> {
        if !(25..=75).contains(&self.width) || !(25..=75).contains(&self.height) {
            bail!("Center split must be between 25% and 75%")
        }
        for (i, panel) in self.ids().enumerate() {
            if panel == PanelId::Timeline {
                bail!("Timeline supports top/bottom docks");
            }
            if self.panels[i] != Some(panel) || self.index(panel) != Some(i) {
                bail!("Invalid center panel order");
            }
        }
        Ok(())
    }
    fn remove(&mut self, id: PanelId) {
        if let Some(i) = self.index(id) {
            self.panels[i..].rotate_left(1);
            self.panels[3] = None;
        }
    }
    fn place(&mut self, id: PanelId, index: Option<usize>) -> Result<()> {
        if id == PanelId::Timeline {
            bail!("Timeline supports top/bottom docks");
        }
        let count = self.len();
        let current = self.index(id);
        let to = index.unwrap_or_else(|| current.unwrap_or(count));
        if to >= 4 || to > count {
            bail!("The center holds up to four panels");
        }
        if let Some(i) = current {
            self.panels.swap(i, to.min(count - 1));
        } else {
            if count == 4 {
                bail!("Move a center panel out first");
            }
            self.panels[to..].rotate_right(1);
            self.panels[to] = Some(id);
        }
        Ok(())
    }

    /// Split one half again for a third panel, then align both halves for four.
    /// Handles span only the actual seams. All dimensions are logical pixels.
    pub fn geometry(self, area: DockRect) -> (Vec<(PanelId, DockRect)>, Vec<(Edge, DockRect)>) {
        let n = self.len();
        let mut rects = vec![area];
        let mut dividers = vec![];
        if n > 1 {
            let (a, b, p, q) = if self.stacked && n < 4 {
                (Edge::Top, Edge::Left, self.height, self.width)
            } else {
                (Edge::Left, Edge::Top, self.width, self.height)
            };
            let (first, second) = area.split(a, p);
            dividers.push((a, first));
            rects = match n {
                2 => vec![first, second],
                3 => {
                    let (c, d) = second.split(b, q);
                    dividers.push((b, c));
                    vec![first, c, d]
                }
                _ => {
                    let (tl, bl) = first.split(b, q);
                    let (tr, br) = second.split(b, q);
                    dividers.push((b, DockRect { w: area.w, ..tl }));
                    vec![tl, tr, bl, br]
                }
            };
        }
        (self.ids().zip(rects).collect(), dividers)
    }
}

impl Workspace {
    pub fn center_grid(&self) -> CenterGrid {
        if let Some(grid) = self.layout.center {
            return grid;
        }
        let mut grid = CenterGrid::default();
        if self.panels[&PanelId::Monitor].visible {
            // Legacy docked Monitor. Only an explicitly chosen companion
            // belongs in the center. Never steal the Inspector by default.
            grid.panels[0] = self.layout.center_panel;
        } else {
            grid.panels[0] = Some(PanelId::Monitor);
            if let Some(edge) = self.layout.monitor {
                grid.panels[1] = Some(self.layout.center_panel.unwrap_or(PanelId::Inspector));
                let mut percent = self.layout.monitor_percent.unwrap_or(60).clamp(25, 75);
                if matches!(edge, Edge::Right | Edge::Bottom) {
                    grid.panels.swap(0, 1);
                    percent = 100 - percent;
                }
                grid.stacked = !edge.side();
                if grid.stacked {
                    grid.height = percent
                } else {
                    grid.width = percent
                }
            }
        }
        grid
    }

    pub fn centered(&self, panel: PanelId) -> bool {
        self.center_grid().index(panel).is_some()
    }

    pub fn location(&self, panel: PanelId) -> String {
        if self.centered(panel) {
            return "Center".into();
        }
        let p = &self.panels[&panel];
        if !p.visible {
            return "Available".into();
        }
        let dock = match p.edge {
            Edge::Left => "Left dock",
            Edge::Right => "Right dock",
            Edge::Top => "Top dock",
            Edge::Bottom => "Bottom dock",
        };
        if self.docks[&p.edge].hidden {
            format!("{dock} · hidden")
        } else {
            dock.into()
        }
    }

    pub(super) fn put_center(&mut self, panel: PanelId, index: Option<usize>) -> Result<()> {
        let mut grid = self.center_grid();
        grid.place(panel, index)?;
        self.layout.set_grid(grid);
        self.layout.maximized = false;
        let p = self.panels.get_mut(&panel).unwrap();
        p.visible = true;
        p.edge = Edge::Right;
        Ok(())
    }

    pub(super) fn detach_center(&mut self, panel: PanelId) {
        let mut grid = self.center_grid();
        if grid.index(panel).is_some() {
            grid.remove(panel);
            self.layout.set_grid(grid);
        }
        if panel == PanelId::Monitor {
            self.layout.maximized = false;
        }
    }
}
impl RoomLayout {
    pub fn set_grid(&mut self, grid: CenterGrid) {
        self.center = Some(grid);
        self.monitor = None;
        self.center_panel = None;
        self.monitor_percent = None;
    }
    pub fn spans(self, edge: Edge) -> bool {
        self.corners(edge)
            .into_iter()
            .all(|i| self.side_corners[i] == edge.side())
    }
    fn corners(self, edge: Edge) -> [usize; 2] {
        match edge {
            Edge::Left => [0, 2],
            Edge::Right => [1, 3],
            Edge::Top => [0, 1],
            Edge::Bottom => [2, 3],
        }
    }
    pub fn toggle_span(&mut self, edge: Edge) {
        let on = !self.spans(edge);
        for i in self.corners(edge) {
            self.side_corners[i] = on == edge.side();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PanelId::*;
    use WorkspaceCommand::*;
    #[test]
    fn center_membership_survives_swaps_hiding_and_desk_roundtrips() {
        let mut w = Workspace::default();
        w.apply(SelectDesk { id: 1 }).unwrap();
        assert_eq!(w.location(Monitor), "Center");
        assert!(w.descriptors()["monitor"]["centered"] == true);
        w.apply(Move {
            panel: Monitor,
            edge: Edge::Right,
        })
        .unwrap();
        assert_eq!(w.center_grid().len(), 0);
        assert!(w.at(Edge::Right).contains(&Inspector));
        for panel in [Monitor, Inspector, Assets, Assistant] {
            w.apply(PlaceCenter { panel, index: None }).unwrap();
            assert!(w.centered(panel));
            assert!(Edge::ALL.into_iter().all(|e| !w.at(e).contains(&panel)));
        }
        let before = w.clone();
        for panel in [Timeline, Publish] {
            assert!(w.apply(PlaceCenter { panel, index: None }).is_err());
            assert_eq!(w, before);
        }
        w.apply(PlaceCenter {
            panel: Assistant,
            index: Some(0),
        })
        .unwrap();
        assert_eq!(
            w.center_grid().ids().collect::<Vec<_>>(),
            [Assistant, Inspector, Assets, Monitor]
        );
        w.apply(SelectDesk { id: 0 }).unwrap();
        assert_eq!(w.center_grid().ids().collect::<Vec<_>>(), [Monitor]);
        let mut w: Workspace = serde_json::from_slice(&serde_json::to_vec(&w).unwrap()).unwrap();
        w.apply(SelectDesk { id: 1 }).unwrap();
        assert_eq!(w.center_grid().index(Monitor), Some(3));
        w.apply(Visibility {
            panel: Inspector,
            visible: false,
        })
        .unwrap();
        assert!(!w.visible(Inspector));
        assert_eq!(w.center_grid().index(Assets), Some(1));
        w.apply(Place {
            panel: Assets,
            edge: Edge::Left,
            before: None,
        })
        .unwrap();
        assert_eq!(w.at(Edge::Left), [Assets]);
        assert!(!w.centered(Assets));
        w.apply(Reset).unwrap();
        assert_eq!(w.center_grid().ids().collect::<Vec<_>>(), [Monitor]);
        assert_eq!(w.at(Edge::Right), [Inspector]);
    }
    #[test]
    fn all_center_counts_fit_and_each_span_changes_only_two_corners() {
        let mut grid = CenterGrid::default();
        let area = DockRect {
            x: 77.,
            y: 140.,
            w: 757.,
            h: 447.,
        };
        for panel in [Monitor, Inspector, Assistant, Assets] {
            grid.place(panel, None).unwrap();
            for stacked in [false, true] {
                grid.stacked = stacked;
                let (cells, lines) = grid.geometry(area);
                assert_eq!(cells.len(), grid.len());
                let pixels: f32 = cells.iter().map(|(_, r)| r.w * r.h).sum();
                assert!(pixels > area.w * area.h * 0.99 && pixels <= area.w * area.h);
                for (i, (_, r)) in cells.iter().enumerate() {
                    assert!(
                        r.x >= area.x
                            && r.y >= area.y
                            && r.x + r.w <= area.x + area.w
                            && r.y + r.h <= area.y + area.h
                    );
                    for (_, other) in &cells[i + 1..] {
                        assert!(
                            r.x + r.w <= other.x
                                || other.x + other.w <= r.x
                                || r.y + r.h <= other.y
                                || other.y + other.h <= r.y
                        );
                    }
                }
                assert_eq!(lines.len(), (grid.len() - 1).min(2));
            }
        }
        for edge in Edge::ALL {
            let mut layout = RoomLayout {
                side_corners: [!edge.side(); 4],
                ..Default::default()
            };
            let initial = layout;
            layout.toggle_span(edge);
            assert!(layout.spans(edge));
            assert_eq!(layout.side_corners.iter().filter(|x| **x).count(), 2);
            layout.toggle_span(edge);
            assert_eq!(layout, initial);
        }
    }
    #[test]
    fn invalid_saved_center_fails_atomically() {
        let mut w = Workspace::default();
        let before = w.clone();
        for panels in [
            [Some(Monitor), None, Some(Assets), None],
            [Some(Monitor), Some(Monitor), None, None],
            [Some(Timeline), None, None, None],
        ] {
            let mut layout = w.layout;
            layout.set_grid(CenterGrid {
                panels,
                ..Default::default()
            });
            assert!(w.apply(SetLayout { layout }).is_err());
            assert_eq!(w, before);
        }
    }
}

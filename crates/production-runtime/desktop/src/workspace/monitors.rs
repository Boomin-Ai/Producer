//! The main viewer keeps its interactive mode. The other panels are taps on
//! existing buses and carry no audio gain, input activation or Take state.
use super::*;
use crate::model::CanvasView;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MonitorTarget {
    Program,
    Preview,
    Timeline,
    /// Stable room input id, independent of its current on-air layout.
    Source(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MonitorRoute {
    pub target: MonitorTarget,
    pub view: CanvasView,
}

impl MonitorRoute {
    /// Source taps always use the native frame. Preserve the last output
    /// orientation so returning from a source restores the operator's view.
    pub fn indices(&self) -> &'static [usize] {
        match (&self.target, self.view) {
            (MonitorTarget::Source(_), _) | (_, CanvasView::Landscape) => &[0],
            (_, CanvasView::Vertical) => &[1],
            (_, CanvasView::Both) => &[0, 1],
        }
    }
}

impl PanelId {
    pub const AUX_MONITORS: [Self; 3] = [Self::Monitor2, Self::Monitor3, Self::Monitor4];

    pub fn is_monitor(self) -> bool {
        self == Self::Monitor || Self::AUX_MONITORS.contains(&self)
    }

    pub(super) fn default_monitor_route(self) -> Option<MonitorRoute> {
        let target = match self {
            Self::Monitor2 => MonitorTarget::Program,
            Self::Monitor3 => MonitorTarget::Source("camera".into()),
            Self::Monitor4 => MonitorTarget::Timeline,
            _ => return None,
        };
        Some(MonitorRoute {
            target,
            view: CanvasView::Landscape,
        })
    }

    pub(super) fn validate_route(self, route: Option<&MonitorRoute>) -> Result<()> {
        if Self::AUX_MONITORS.contains(&self) != route.is_some() {
            bail!("Only additional monitors support a dedicated feed");
        }
        if let Some(MonitorRoute {
            target: MonitorTarget::Source(id),
            ..
        }) = route
        {
            if id.trim().is_empty() || id.len() > 512 || id.chars().any(char::is_control) {
                bail!("Invalid monitor source");
            }
        }
        Ok(())
    }
}

impl Workspace {
    /// Hidden shelves and inactive tabs must not request copies of video.
    /// This does not own the lifetime of a camera or affect delivery.
    pub fn monitor_mounted(&self, id: PanelId) -> bool {
        if !id.is_monitor() {
            return false;
        }
        self.panel_mounted(id)
    }

    pub(crate) fn panel_mounted(&self, id: PanelId) -> bool {
        if self.layout.maximized {
            return id == PanelId::Monitor;
        }
        if self.centered(id) {
            return true;
        }
        let p = &self.panels[&id];
        let dock = &self.docks[&p.edge];
        p.visible
            && !dock.hidden
            && !dock.collapsed
            && (!self.layout.tabbed[p.edge as usize] || dock.active == Some(id))
    }

    pub fn aux_monitors(&self) -> impl Iterator<Item = (PanelId, &MonitorRoute)> {
        PanelId::AUX_MONITORS
            .into_iter()
            .filter(|&id| self.monitor_mounted(id))
            .filter_map(|id| Some((id, self.panels[&id].route.as_ref()?)))
    }

    pub(crate) fn monitor_context() -> serde_json::Value {
        serde_json::json!({
            "primary": PanelId::Monitor,
            "additional": PanelId::AUX_MONITORS,
            "targets": ["program", "preview", "timeline", {"source": "room input ID"}],
            "views": [CanvasView::Landscape, CanvasView::Vertical, CanvasView::Both],
            "sourceView": "Native input aspect ratio",
            "timelineTransport": "Shares the active timeline playhead",
            "affectsOutput": false,
            "examples": [
                WorkspaceCommand::PlaceCenter { panel: PanelId::Monitor2, index: None },
                WorkspaceCommand::RouteMonitor {
                    panel: PanelId::Monitor2,
                    route: MonitorRoute {
                        target: MonitorTarget::Source("camera".into()),
                        view: CanvasView::Landscape,
                    },
                }
            ]
        })
    }

    pub fn next_monitor(&self) -> Option<PanelId> {
        PanelId::AUX_MONITORS
            .into_iter()
            .find(|&id| !self.visible(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PanelId::*;
    use WorkspaceCommand::*;

    #[test]
    fn four_up_and_dock_assignments_survive_desks_and_reopen() {
        let mut w = Workspace::default();
        for panel in PanelId::AUX_MONITORS {
            w.apply(PlaceCenter { panel, index: None }).unwrap();
        }
        let route = MonitorRoute {
            target: MonitorTarget::Source("camera-two".into()),
            view: CanvasView::Vertical,
        };
        w.apply(RouteMonitor {
            panel: Monitor3,
            route: route.clone(),
        })
        .unwrap();
        assert_eq!(w.center_grid().len(), 4);
        assert_eq!(w.aux_monitors().count(), 3);
        assert_eq!(w.next_monitor(), None);
        let before = w.clone();
        w.apply(EditDesk { enabled: true }).unwrap();
        assert_eq!(w.aux_monitors().count(), 0);
        w = serde_json::from_value(serde_json::to_value(w).unwrap()).unwrap();
        w.apply(EditDesk { enabled: false }).unwrap();
        assert_eq!(w.panels, before.panels);
        assert_eq!(w.center_grid(), before.center_grid());
        w.apply(Move {
            panel: Monitor3,
            edge: Edge::Left,
        })
        .unwrap();
        assert_eq!(w.panels[&Monitor3].route.as_ref(), Some(&route));
        w.apply(Collapse {
            edge: Edge::Left,
            collapsed: true,
        })
        .unwrap();
        assert_eq!(w.aux_monitors().count(), 2);
        w.apply(Activate { panel: Monitor3 }).unwrap();
        assert_eq!(w.aux_monitors().count(), 3);
        w.layout.tabbed[Edge::Left as usize] = true;
        w.apply(Activate { panel: Sources }).unwrap();
        assert_eq!(w.aux_monitors().count(), 2);
        w.layout.maximized = true;
        assert_eq!(w.aux_monitors().count(), 0);
        assert!(w.monitor_mounted(Monitor));
    }

    #[test]
    fn upgrade_current_and_parked_desks_from_one_monitor() {
        let mut w = Workspace::default();
        w.apply(EditDesk { enabled: true }).unwrap();
        let mut legacy = serde_json::to_value(&w).unwrap();
        let strip = |v: &mut serde_json::Value| {
            for id in PanelId::AUX_MONITORS {
                v["panels"].as_object_mut().unwrap().remove(id.key());
                v["order"]
                    .as_array_mut()
                    .unwrap()
                    .retain(|key| key != id.key());
            }
        };
        strip(&mut legacy);
        strip(&mut legacy["desks"]["entries"][0]["saved"]);
        assert_eq!(serde_json::from_value::<Workspace>(legacy).unwrap(), w);
    }

    #[test]
    fn inputs_keep_native_orientation_in_every_mode() {
        for (view, expected) in [
            (CanvasView::Landscape, &[0][..]),
            (CanvasView::Vertical, &[1][..]),
            (CanvasView::Both, &[0, 1][..]),
        ] {
            let mut route = MonitorRoute {
                target: MonitorTarget::Source("camera".into()),
                view,
            };
            assert_eq!(route.indices(), &[0]);
            for target in [
                MonitorTarget::Timeline,
                MonitorTarget::Preview,
                MonitorTarget::Program,
            ] {
                route.target = target;
                assert_eq!(route.indices(), expected);
            }
        }
    }

    #[test]
    fn advertised_examples_assign_the_expected_tap() {
        let mut w = Workspace::default();
        let descriptors = w.descriptors();
        let context = &descriptors["monitor"]["monitorRouting"];
        assert_eq!(context["examples"][1]["action"], "routeMonitor");
        assert_eq!(
            context["examples"][1]["route"]["target"]["source"],
            "camera"
        );
        for command in context["examples"].as_array().unwrap() {
            w.apply(serde_json::from_value(command.clone()).unwrap())
                .unwrap();
        }
        assert!(w.centered(Monitor));
        assert!(w.centered(Monitor2));
        assert_eq!(
            w.aux_monitors().next().unwrap().1.target,
            MonitorTarget::Source("camera".into())
        );
    }

    #[test]
    fn routes_never_replace_primary_or_bind_invalid_inputs() {
        let mut w = Workspace::default();
        let before = w.clone();
        for (panel, target) in [
            (Monitor, MonitorTarget::Preview),
            (Timeline, MonitorTarget::Program),
            (Monitor3, MonitorTarget::Source("".into())),
            (Monitor3, MonitorTarget::Source("\n".into())),
        ] {
            assert!(w
                .apply(RouteMonitor {
                    panel,
                    route: MonitorRoute {
                        target,
                        view: CanvasView::Both,
                    }
                })
                .is_err());
            assert_eq!(w, before);
        }
    }
}

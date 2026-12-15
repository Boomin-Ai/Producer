//! Only geometry belongs to a desk. Active geometry always lives in Workspace.
//! Names and stable IDs survive reorder. An inactive factory preset is lazy.
use super::*;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Entry {
    id: u32,
    name: String,
    editing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    saved: Option<ParkedDesk>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Desks {
    active: u32,
    next: u32,
    entries: Vec<Entry>,
}
impl Default for Desks {
    fn default() -> Self {
        Self {
            active: 0,
            next: 2,
            entries: vec![
                Entry {
                    id: 0,
                    name: "Live".into(),
                    editing: false,
                    saved: None,
                },
                Entry {
                    id: 1,
                    name: "Editor".into(),
                    editing: true,
                    saved: None,
                },
            ],
        }
    }
}
impl Desks {
    pub(super) fn migrate(saved: Option<Self>, legacy: Option<ParkedDesk>) -> Result<Self> {
        if legacy.is_some() && saved.is_some() {
            bail!("Conflicting desk layouts");
        }
        let mut desks = saved.unwrap_or_default();
        if let Some(parked) = legacy {
            let inactive = usize::from(parked.editing);
            desks.active = 1 - inactive as u32;
            desks.entries[inactive].saved = Some(parked);
        }
        if desks.entries.len() > 32 || !desks.entries.iter().any(|e| e.id == desks.active) {
            bail!("Invalid workspace selection");
        }
        let mut names = std::collections::HashSet::new();
        let mut ids = std::collections::HashSet::new();
        for entry in &mut desks.entries {
            if entry.id >= desks.next
                || !ids.insert(entry.id)
                || !valid_name(&entry.name)
                || !names.insert(entry.name.to_lowercase())
            {
                bail!("Invalid workspace tab");
            }
            if let Some(p) = &mut entry.saved {
                if entry.id == desks.active || entry.editing != p.editing {
                    bail!("Invalid workspace layout");
                }
                let mut check = Workspace::default();
                for id in [PanelId::Monitor, PanelId::Monitor2, PanelId::Monitor3, PanelId::Monitor4] {
                    if !p.panels.contains_key(&id) && !p.order.contains(&id) {
                        p.panels.insert(id, check.panels[&id].clone());
                        p.order.push(id);
                    }
                }
                check.restore_geometry(p.clone());
                check.validate()?;
            }
        }
        Ok(desks)
    }
}
fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= 36 && !name.chars().any(char::is_control)
}
impl ParkedDesk {
    fn preset(editing: bool) -> Self {
        let mut ws = Workspace::default();
        if editing {
            ws.layout = RoomLayout::edit();
            for p in ws.panels.values_mut() {
                p.visible = false;
            }
            for d in ws.docks.values_mut() {
                d.active = None;
            }
            for (id, size) in [
                (PanelId::Assets, 268.),
                (PanelId::Inspector, 290.),
                (PanelId::Timeline, 246.),
                (PanelId::Assistant, 240.),
            ] {
                let p = ws.panels.get_mut(&id).unwrap();
                if id == PanelId::Assistant {
                    p.edge = Edge::Top;
                }
                p.visible = true;
                let d = ws.docks.get_mut(&p.edge).unwrap();
                d.active = Some(id);
                d.size = size;
                d.collapsed = id == PanelId::Assistant;
            }
        }
        ws.geometry(editing)
    }
}
impl Workspace {
    fn geometry(&self, editing: bool) -> ParkedDesk {
        ParkedDesk {
            editing,
            layout: self.layout,
            panels: self.panels.clone(),
            docks: self.docks.clone(),
            order: self.order.clone(),
        }
    }
    fn restore_geometry(&mut self, p: ParkedDesk) {
        self.layout = p.layout;
        self.panels = p.panels;
        self.docks = p.docks;
        self.order = p.order;
    }
    fn current_index(&self) -> usize {
        self.desks
            .entries
            .iter()
            .position(|e| e.id == self.desks.active)
            .expect("validated desk")
    }
    pub fn desk_tabs(&self) -> impl Iterator<Item = (u32, &str, bool)> {
        self.desks
            .entries
            .iter()
            .map(|e| (e.id, e.name.as_str(), e.id == self.desks.active))
    }
    pub fn editing(&self) -> bool {
        self.desks.entries[self.current_index()].editing
    }
    pub(super) fn switch_desk(&mut self, editing: bool) {
        if editing == self.editing() {
            return;
        }
        if let Some(id) = self
            .desks
            .entries
            .iter()
            .find(|e| e.editing == editing)
            .map(|e| e.id)
        {
            self.select_desk(id).expect("existing workspace");
        } else {
            // Explicitly deleted presets stay deleted. Legacy callers can still request a layout.
            self.restore_geometry(ParkedDesk::preset(editing));
            let i = self.current_index();
            self.desks.entries[i].editing = editing;
        }
    }
    pub(super) fn select_desk(&mut self, id: u32) -> Result<()> {
        if self.desks.active == id {
            return Ok(());
        }
        let target = self
            .desks
            .entries
            .iter()
            .position(|e| e.id == id)
            .ok_or_else(|| anyhow::anyhow!("Unknown workspace"))?;
        let current = self.current_index();
        self.desks.entries[current].saved = Some(self.geometry(self.editing()));
        let e = &mut self.desks.entries[target];
        let next = e
            .saved
            .take()
            .unwrap_or_else(|| ParkedDesk::preset(e.editing));
        self.desks.active = id;
        self.restore_geometry(next);
        Ok(())
    }
    pub(super) fn create_desk(&mut self) -> Result<()> {
        if self.desks.entries.len() >= 32 {
            bail!("You can have up to 32 workspace tabs");
        }
        let id = self.desks.next;
        self.desks.next = id
            .checked_add(1)
            .ok_or_else(|| anyhow::anyhow!("Workspace ID exhausted"))?;
        let name = (1..=33)
            .map(|i| format!("Workspace {i}"))
            .find(|n| {
                !self
                    .desks
                    .entries
                    .iter()
                    .any(|e| e.name.eq_ignore_ascii_case(n))
            })
            .unwrap();
        let editing = self.editing();
        self.desks.entries.push(Entry {
            id,
            name,
            editing,
            saved: Some(self.geometry(editing)),
        });
        self.select_desk(id)
    }
    pub(super) fn rename_desk(&mut self, name: &str) -> Result<()> {
        let name = name.trim();
        if !valid_name(name)
            || self
                .desks
                .entries
                .iter()
                .any(|e| e.id != self.desks.active && e.name.to_lowercase() == name.to_lowercase())
        {
            bail!("Choose a unique workspace name up to 36 characters");
        }
        let i = self.current_index();
        self.desks.entries[i].name = name.into();
        Ok(())
    }
    pub(super) fn shift_desk(&mut self, left: bool) {
        let i = self.current_index();
        let j = if left {
            i.saturating_sub(1)
        } else {
            (i + 1).min(self.desks.entries.len() - 1)
        };
        self.desks.entries.swap(i, j);
    }
    pub(super) fn delete_desk(&mut self) -> Result<()> {
        if self.desks.entries.len() < 2 {
            bail!("Keep at least one workspace");
        }
        let i = self.current_index();
        let next = if i == 0 { 1 } else { i - 1 };
        self.select_desk(self.desks.entries[next].id)?;
        self.desks.entries.remove(i);
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use WorkspaceCommand::*;
    #[test]
    fn preset_roundtrip_retains_geometry_and_never_changes_shared_controls() {
        let mut w = Workspace::default();
        let controls = w.quick_controls.clone();
        w.apply(SelectDesk { id: 1 }).unwrap();
        w.apply(AddDesk).unwrap();
        w.apply(RenameDesk {
            name: "Color".into(),
        })
        .unwrap();
        w.apply(ShiftDesk { left: true }).unwrap();
        w.apply(Move {
            panel: PanelId::Monitor,
            edge: Edge::Left,
        })
        .unwrap();
        w.apply(SetLayout {
            layout: RoomLayout {
                tabbed: [true; 4],
                panel_labels: true,
                ..w.layout
            },
        })
        .unwrap();
        w.apply(SelectDesk { id: 1 }).unwrap();
        assert!(w.centered(PanelId::Monitor) && w.visible(PanelId::Monitor));
        let mut w: Workspace = serde_json::from_value(serde_json::to_value(w).unwrap()).unwrap();
        w.apply(SelectDesk { id: 2 }).unwrap();
        assert!(w.visible(PanelId::Monitor) && w.layout.panel_labels);
        assert!(w
            .apply(RenameDesk {
                name: "Live".into()
            })
            .is_err());
        w.apply(CenterMonitor).unwrap();
        assert!(w.centered(PanelId::Monitor) && w.visible(PanelId::Monitor));
        w.apply(DeleteDesk).unwrap();
        w.apply(DeleteDesk).unwrap();
        assert!(w.apply(DeleteDesk).is_err());
        assert_eq!(w.quick_controls, controls);
    }
    #[test]
    fn migrate_two_legacy_layouts_without_monitor() {
        let w = Workspace::default();
        let mut json = serde_json::to_value(&w).unwrap();
        json.as_object_mut().unwrap().remove("desks");
        json["parked"] = serde_json::to_value(ParkedDesk::preset(true)).unwrap();
        for d in [&mut json] {
            fn legacy(d: &mut serde_json::Value) {
                d["order"]
                    .as_array_mut()
                    .unwrap()
                    .retain(|i| i != "monitor");
                d["panels"].as_object_mut().unwrap().remove("monitor");
            }
            legacy(d);
            legacy(&mut d["parked"]);
        }
        let mut w: Workspace = serde_json::from_value(json).unwrap();
        w.apply(SelectDesk { id: 1 }).unwrap();
        assert!(w.timeline_visible() && !w.layout.panel_labels);
        assert!(w.descriptors().contains_key("monitor"));
    }
}

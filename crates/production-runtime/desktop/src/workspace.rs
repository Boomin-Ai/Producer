//! Room workspace state. This document never enters the production render plan.
use anyhow::{bail, Result};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;
mod room;
mod center;
pub use center::CenterGrid;
mod desks;
mod monitors;
pub use monitors::{MonitorRoute, MonitorTarget};
use desks::Desks;
pub use room::{DockRect, RoomBounds, RoomLayout};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PanelId {
    Sources,
    Scenes,
    Mixer,
    #[serde(rename = "guests")]
    People,
    Controls,
    QuickControls,
    Assistant,
    Timeline,
    Assets,
    Inspector,
    Monitor,
    Monitor2,
    Monitor3,
    Monitor4,
    Clips,
    Dj,
    Sound,
    Network,
    Publish,
}
impl PanelId {
    pub const ALL: [Self; 19] = [
        Self::Sources,
        Self::Scenes,
        Self::Mixer,
        Self::People,
        Self::Controls,
        Self::Timeline,
        Self::Clips,
        Self::Assistant,
        Self::Dj,
        Self::Sound,
        Self::Network,
        Self::Publish,
        Self::QuickControls,
        Self::Assets,
        Self::Inspector,
        Self::Monitor,
        Self::Monitor2,
        Self::Monitor3,
        Self::Monitor4,
    ];
    pub fn launch_panels() -> impl Iterator<Item = Self> {
        let boomin = crate::boomin_account::STUDIO_PANELS;
        Self::ALL.into_iter()
            .filter(move |panel| !boomin.contains(panel))
            .chain(boomin.iter().copied())
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Sources => "Sources",
            Self::Scenes => "Scenes",
            Self::Mixer => "Audio mixer",
            Self::People => "People",
            Self::Controls => "Set Controls",
            Self::QuickControls => "Shortcuts",
            Self::Timeline => "Timeline",
            Self::Assets => "Assets",
            Self::Inspector => "Inspector",
            Self::Monitor => "Monitor",
            Self::Monitor2 => "Monitor 2",
            Self::Monitor3 => "Monitor 3",
            Self::Monitor4 => "Monitor 4",
            Self::Assistant => "Assistant",
            Self::Clips => "Clips",
            Self::Dj => "DJ",
            Self::Sound => "Sound",
            Self::Network => "Network",
            Self::Publish => "Publish",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Sources => "sources",
            Self::Scenes => "scenes",
            Self::Mixer => "mixer",
            Self::People => "guests",
            Self::Controls => "controls",
            Self::QuickControls => "quickControls",
            Self::Timeline => "timeline",
            Self::Assets => "assets",
            Self::Inspector => "inspector",
            Self::Monitor => "monitor",
            Self::Monitor2 => "monitor2",
            Self::Monitor3 => "monitor3",
            Self::Monitor4 => "monitor4",
            Self::Assistant => "assistant",
            Self::Clips => "clips",
            Self::Dj => "dj",
            Self::Sound => "sound",
            Self::Network => "network",
            Self::Publish => "publish",
        }
    }
    pub fn parse(s: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|p| p.key() == s)
            .ok_or_else(|| anyhow::anyhow!("Unknown panel"))
    }
    pub fn views(self) -> &'static [PanelView] {
        use PanelView::*;
        match self {
            Self::Sources => &[Auto, Compact, Expanded, Tiles],
            Self::Scenes => &[Auto, Compact, Expanded, Gallery],
            Self::People => &[Auto, Compact, Expanded, Stage],
            Self::Mixer => &[Auto, Compact, Expanded, Meters],
            Self::Assistant => &[Auto, Compact, Expanded, Focus],
            Self::Controls => &[Auto, Compact, Expanded, Director],
            Self::Publish => &[Auto, Compact, Expanded, Calendar],
            Self::Network => &[Auto, Compact, Expanded, Directory],
            Self::Clips => &[Auto, Compact, Expanded, Gallery],
            Self::QuickControls => &[Auto, Compact, Expanded, List],
            Self::Sound => &[Auto, Compact, Expanded, List],
            Self::Dj => &[Auto, Compact, Expanded, Player],
            Self::Assets => &[Auto, Compact, Expanded, Filmstrip],
            Self::Inspector => &[Auto, Compact, Expanded, Focus],
            Self::Timeline => &[Auto, Compact, Expanded, Waveform],
            Self::Monitor | Self::Monitor2 | Self::Monitor3 | Self::Monitor4 =>
                &[Auto, Compact, Expanded, Clean],
        }
    }
    pub fn accepts(self, edge: Edge) -> bool {
        self != Self::Timeline || !edge.side()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QuickControl {
    Camera,
    Microphone,
    ScreenShare,
    Layouts,
    Headline,
    SaveClip,
    Publish,
    Sound(String),
}

/// A shortcut can also issue a short sequence of explicit studio cues.
/// No arbitrary commands or unattended publishing, streaming or device changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all="camelCase")]
pub enum Cue {
    StopPads, PlayMusic, PauseMusic, StopMusic, SaveClip, Sound(String)
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all="camelCase",deny_unknown_fields)]
pub struct ShortcutStyle {
    pub icon: u8,
    pub color: u8,
    pub digit: u8,
    pub cues: Vec<Cue>,
}

impl QuickControl {
    pub const BUILT_INS: [Self; 7] = [
        Self::Camera, Self::Microphone, Self::ScreenShare, Self::Layouts,
        Self::Headline, Self::SaveClip, Self::Publish,
    ];

    fn defaults() -> Vec<Self> {
        Self::BUILT_INS.to_vec()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShortcutSection {
    pub id: Uuid,
    pub name: String,
    pub controls: Vec<QuickControl>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ShortcutColumns {
    #[default]
    One,
    Two,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}
impl Edge {
    pub const ALL: [Self; 4] = [Self::Left, Self::Right, Self::Top, Self::Bottom];
    pub fn key(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Top => "top",
            Self::Bottom => "bottom",
        }
    }
    pub fn side(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PanelView {
    #[default]
    Auto,
    Compact,
    Gallery,
    Expanded,
    List,
    Player,
    Filmstrip,
    Focus,
    Waveform,
    Clean,
    Director,
    Calendar,
    Directory,
    Tiles,
    Meters,
    Stage,
}
impl PanelView {
    fn is_default(&self) -> bool { *self == Self::Auto }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HeaderMode {
    #[default]
    Standard,
    Compact,
    Hidden,
}
impl HeaderMode {
    pub const ALL: [Self; 3] = [Self::Standard, Self::Compact, Self::Hidden];
    fn is_default(&self) -> bool { *self == Self::Standard }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Panel {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<MonitorRoute>,
    #[serde(default, skip_serializing_if = "HeaderMode::is_default")]
    pub header: HeaderMode,
    #[serde(default, skip_serializing_if = "PanelView::is_default")]
    pub view: PanelView,
    pub edge: Edge,
    pub visible: bool,
    #[serde(default = "default_panel_weight")]
    pub weight: f32,
}
fn default_panel_weight() -> f32 {
    1.
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Dock {
    pub size: f32,
    pub collapsed: bool,
    #[serde(default)]
    pub hidden: bool,
    pub active: Option<PanelId>,
}
#[derive(Debug, Default, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeskTheme {
    #[default]
    Classic,
    OrbitalGreen,
    Pink,
    White,
    Walnut,
}

impl DeskTheme {
    pub const ALL: [Self; 5] = [Self::Classic, Self::OrbitalGreen, Self::Pink, Self::White, Self::Walnut];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DockControl { PlayerOrLayouts, Sources, SetControls, LayoutControls }

impl DockControl {
    pub const ALL: [Self; 4] = [Self::PlayerOrLayouts, Self::Sources, Self::SetControls, Self::LayoutControls];
    pub fn label(self) -> &'static str {
        match self {
            Self::PlayerOrLayouts => "Show player or layouts",
            Self::Sources => "Sources",
            Self::SetControls => "Set controls",
            Self::LayoutControls => "Layout controls",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::PlayerOrLayouts => "dock-primary",
            Self::Sources => "dock-control-sources",
            Self::SetControls => "dock-set-controls",
            Self::LayoutControls => "dock-layout-controls",
        }
    }
}

// Only panel geometry switches with the desk. Studio controls, shortcuts,
// theme, output and document selection are shared across both arrangements.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ParkedDesk {
    #[serde(default, skip_serializing_if = "RoomLayout::is_default")]
    layout: RoomLayout,
    editing: bool,
    panels: BTreeMap<PanelId, Panel>,
    docks: BTreeMap<Edge, Dock>,
    order: Vec<PanelId>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Workspace {
    #[serde(skip_serializing_if = "RoomLayout::is_default")]
    pub layout: RoomLayout,
    desks: Desks,
    pub theme: DeskTheme,
    pub panels: BTreeMap<PanelId, Panel>,
    pub docks: BTreeMap<Edge, Dock>,
    pub order: Vec<PanelId>,
    pub selected: Option<String>,
    pub quick_controls: Vec<QuickControl>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shortcut_sections: Vec<ShortcutSection>,
    pub shortcut_columns: ShortcutColumns,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shortcut_styles: Vec<(QuickControl,ShortcutStyle)>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    hidden_dock_controls: BTreeMap<String, std::collections::BTreeSet<DockControl>>,
}
// The first native prototype wrote visibility flags. Upgrade in memory; do not
// rewrite a user's project just because it was opened.
impl<'de> Deserialize<'de> for Workspace {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum SavedShortcut {
            Action(QuickControl),
            LegacyPanel { #[serde(rename = "panel")] _panel: PanelId },
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields, rename_all = "camelCase")]
        struct Wire {
            #[serde(default)]
            layout: RoomLayout,
            #[serde(default)]
            theme: DeskTheme,
            parked: Option<ParkedDesk>,
            desks: Option<Desks>,
            panels: Option<BTreeMap<PanelId, Panel>>,
            docks: Option<BTreeMap<Edge, Dock>>,
            order: Option<Vec<PanelId>>,
            selected: Option<String>,
            quick_controls: Option<Vec<SavedShortcut>>,
            #[serde(default)]
            shortcut_sections: Vec<ShortcutSection>,
            #[serde(default)]
            shortcut_columns: ShortcutColumns,
            #[serde(default)]
            shortcut_styles: Vec<(QuickControl,ShortcutStyle)>,
            #[serde(default)]
            hidden_dock_controls: BTreeMap<String, std::collections::BTreeSet<DockControl>>,
            sources: Option<bool>,
            controls: Option<bool>,
            timeline: Option<bool>,
            timeline_top: Option<bool>,
        }
        let w = Wire::deserialize(d)?;
        let mut out = Self::default();
        out.theme = w.theme;
        out.layout = w.layout;
        out.desks = Desks::migrate(w.desks,w.parked).map_err(serde::de::Error::custom)?;
        out.hidden_dock_controls = w.hidden_dock_controls;
        match (w.panels, w.docks, w.order) {
            (Some(p), Some(d), Some(o))
                if [w.sources, w.controls, w.timeline, w.timeline_top]
                    .iter()
                    .all(Option::is_none) =>
            {
                let mut panels = p;
                let mut order = o;
                for id in [PanelId::Clips, PanelId::People, PanelId::Assistant, PanelId::Dj, PanelId::Sound, PanelId::Network, PanelId::Publish, PanelId::QuickControls, PanelId::Assets, PanelId::Inspector, PanelId::Monitor, PanelId::Monitor2, PanelId::Monitor3, PanelId::Monitor4] {
                    if !panels.contains_key(&id) && !order.contains(&id) {
                        panels.insert(id, out.panels[&id].clone());
                        order.push(id);
                    }
                }
                out.panels = panels;
                out.docks = d;
                out.order = order;
                out.validate_registry().map_err(serde::de::Error::custom)?;
                out.reconcile();
            }
            (None, None, None) => {
                for (p, v) in [
                    (PanelId::Sources, w.sources),
                    (PanelId::Controls, w.controls),
                    (PanelId::Timeline, w.timeline),
                ] {
                    if let Some(v) = v {
                        out.panels.get_mut(&p).unwrap().visible = v;
                    }
                }
                if w.timeline_top == Some(true) {
                    out.panels.get_mut(&PanelId::Timeline).unwrap().edge = Edge::Top;
                }
                out.reconcile();
            }
            _ => {
                return Err(serde::de::Error::custom(
                    "Incomplete or conflicting workspace layout",
                ))
            }
        }
        out.selected = w.selected;
        out.quick_controls = w.quick_controls.map_or_else(QuickControl::defaults, |shortcuts| {
            shortcuts.into_iter().filter_map(|saved| match saved {
                SavedShortcut::Action(control) => Some(control),
                SavedShortcut::LegacyPanel { .. } => None,
            }).collect()
        });
        out.shortcut_sections = w.shortcut_sections;
        out.shortcut_columns = w.shortcut_columns;
        out.shortcut_styles = w.shortcut_styles;
        out.validate().map_err(serde::de::Error::custom)?;
        Ok(out)
    }
}
impl Default for Workspace {
    fn default() -> Self {
        Self {
            desks: Desks::default(),
            layout: RoomLayout::default(),
            theme: DeskTheme::Classic,
            panels: [
                (PanelId::Sources, Edge::Left, true),
                (PanelId::Scenes, Edge::Left, false),
                (PanelId::Mixer, Edge::Right, false),
                (PanelId::People, Edge::Left, false),
                (PanelId::Assistant, Edge::Right, false),
                (PanelId::Clips, Edge::Right, false),
                (PanelId::Dj, Edge::Bottom, false),
                (PanelId::Sound, Edge::Left, false),
                (PanelId::Network, Edge::Right, false),
                (PanelId::Publish, Edge::Right, false),
                (PanelId::Controls, Edge::Right, true),
                (PanelId::QuickControls, Edge::Right, false),
                (PanelId::Timeline, Edge::Bottom, false),
                (PanelId::Assets, Edge::Left, false),
                (PanelId::Inspector, Edge::Right, false),
                (PanelId::Monitor, Edge::Right, false),
                (PanelId::Monitor2, Edge::Right, false),
                (PanelId::Monitor3, Edge::Left, false),
                (PanelId::Monitor4, Edge::Right, false),
            ]
            .into_iter()
            .map(|(p, edge, visible)| {
                (
                    p,
                    Panel {
                        route: p.default_monitor_route(),
                        header: HeaderMode::default(),
                        view: PanelView::default(),
                        edge,
                        visible,
                        weight: 1.,
                    },
                )
            })
            .collect(),
            docks: [
                (Edge::Left, 240., Some(PanelId::Sources)),
                (Edge::Right, 288., Some(PanelId::Controls)),
                (Edge::Top, 240., None),
                (Edge::Bottom, 266., None),
            ]
            .into_iter()
            .map(|(e, size, active)| {
                (
                    e,
                    Dock {
                        size,
                        collapsed: false,
                        hidden: false,
                        active,
                    },
                )
            })
            .collect(),
            order: PanelId::ALL.to_vec(),
            selected: None,
            quick_controls: QuickControl::defaults(),
            shortcut_sections: Vec::new(),
            shortcut_columns: ShortcutColumns::default(),
            shortcut_styles: vec![],
            hidden_dock_controls: Default::default(),
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
pub enum WorkspaceCommand {
    SetLayout { layout: RoomLayout },
    EditDesk { enabled: bool },
    SelectDesk { id: u32 },
    AddDesk,
    RenameDesk { name: String },
    ShiftDesk { left: bool },
    DeleteDesk,
    CenterMonitor,
    RouteMonitor { panel: PanelId, route: MonitorRoute },
    PlaceCenter { panel: PanelId, index: Option<usize> },
    SetTheme { theme: DeskTheme },
    SetHeader { panel: PanelId, mode: HeaderMode },
    SetPanelView { panel: PanelId, view: PanelView },
    SetDockControl { set: String, control: DockControl, visible: bool },
    SetShortcutColumns { columns: ShortcutColumns },
    StyleShortcut {control:QuickControl, style:ShortcutStyle},
    PinControl { control: QuickControl },
    UnpinControl { control: QuickControl },
    MoveControl { control: QuickControl, before: QuickControl },
    MoveControlToSection { control: QuickControl, section: Option<Uuid> },
    AddShortcutSection { name: String },
    RenameShortcutSection { section: Uuid, name: String },
    ShiftShortcutSection { section: Uuid, up: bool },
    RemoveShortcutSection { section: Uuid },
    Place {
        panel: PanelId,
        edge: Edge,
        before: Option<PanelId>,
    },
    Move {
        panel: PanelId,
        edge: Edge,
    },
    Activate {
        panel: PanelId,
    },
    Visibility {
        panel: PanelId,
        visible: bool,
    },
    Collapse {
        edge: Edge,
        collapsed: bool,
    },
    HideDock {
        edge: Edge,
        hidden: bool,
    },
    Resize {
        edge: Edge,
        size: f32,
    },
    /// Commit a resize and compact/expanded state together after a dock drag.
    ResizeDock {
        edge: Edge,
        size: f32,
        collapsed: bool,
    },
    ResizeSplit {
        first: PanelId,
        second: PanelId,
        ratio: f32,
    },
    Reset,
}
impl Workspace {
    /// Resolve a divider drag from its original geometry, never from the moving
    /// preview. Horizontal docks snap across the otherwise unusable 40–160px gap.
    pub fn dock_drag(
        edge: Edge,
        start: f32,
        collapsed: bool,
        opening_delta: f32,
    ) -> WorkspaceCommand {
        Self::drag_with_min(edge, start, collapsed, opening_delta, 160.)
    }
    pub fn drag_with_min(edge: Edge, start: f32, collapsed: bool, opening_delta: f32, min: f32) -> WorkspaceCommand {
        if edge.side() {
            return WorkspaceCommand::Resize {
                edge,
                size: (start + opening_delta).clamp(160., 520.),
            };
        }
        if collapsed {
            if opening_delta < 12. {
                return WorkspaceCommand::Collapse {
                    edge,
                    collapsed: true,
                };
            }
            return WorkspaceCommand::ResizeDock {
                edge,
                size: (min + opening_delta - 12.).clamp(min, 440.),
                collapsed: false,
            };
        }
        let size = start + opening_delta;
        if size < (40. + min) / 2. {
            // Keep the expanded size for a subsequent click-to-restore.
            WorkspaceCommand::Collapse {
                edge,
                collapsed: true,
            }
        } else {
            WorkspaceCommand::ResizeDock {
                edge,
                size: size.clamp(min, 440.),
                collapsed: false,
            }
        }
    }
    pub fn descriptors(&self) -> BTreeMap<&'static str, serde_json::Value> {
        PanelId::ALL.into_iter().map(|id| {
            let mut panel = self.panels[&id].clone();
            panel.visible = self.visible(id);
            let edges: Vec<_> = Edge::ALL.into_iter().filter(|edge| id.accepts(*edge)).collect();
            let mut descriptor = serde_json::json!({
                "id": id.key(), "label": id.label(), "allowedEdges": edges,
                "view": panel.view, "views": id.views(),
                "headerMode": panel.header, "headerModes": HeaderMode::ALL,
                "centered": self.centered(id), "centerIndex": self.center_grid().index(id),
                "location": self.location(id), "placement": panel, "dockCollapsed": !self.centered(id) && self.docks[&panel.edge].collapsed,
                "dockHidden": !self.centered(id) && self.docks[&panel.edge].hidden, "scope": "workspace"
            });
            if id == PanelId::Monitor {
                descriptor["monitorRouting"] = Self::monitor_context();
            }
            (id.key(), descriptor)
        }).collect()
    }

    fn validate_registry(&self) -> Result<()> {
        if self.panels.len() != PanelId::ALL.len()
            || self.docks.len() != 4
            || self.order.len() != PanelId::ALL.len()
            || PanelId::ALL.iter().any(|p| {
                !self.panels.contains_key(p) || self.order.iter().filter(|v| *v == p).count() != 1
            })
        {
            bail!("Invalid workspace registry");
        }
        Ok(())
    }
    pub fn validate(&self) -> Result<()> {
        self.validate_registry()?;
        self.layout.validate()?;
        let mut styled = std::collections::HashSet::new();
        let mut keys = std::collections::HashSet::new();
        for (control,style) in &self.shortcut_styles {
            if !self.shortcuts().any(|c| c==control) || !styled.insert(control)
                || style.color>6 || style.icon>8 || style.cues.len()>6
                || style.cues.iter().any(|c| matches!(c,Cue::Sound(id) if id.trim().is_empty() || id.len()>256))
                || style.digit>9 || (style.digit>0 && !keys.insert(style.digit)) {
                bail!("Invalid shortcut or key already assigned");
            }
        }
        let mut controls = std::collections::HashSet::new();
        for control in self.shortcuts() {
            if !controls.insert(control) {
                bail!("Duplicate shortcuts");
            }
            if matches!(control, QuickControl::Sound(id) if id.trim().is_empty()) {
                bail!("Choose a sound");
            }
        }
        let mut ids = std::collections::HashSet::new();
        for section in &self.shortcut_sections {
            self.validate_shortcut_name(&section.name, Some(section.id))?;
            if !ids.insert(section.id) {
                bail!("Duplicate shortcut section");
            }
        }
        for (p, s) in &self.panels {
            p.validate_route(s.route.as_ref())?;
            if !p.views().contains(&s.view) { bail!("Unsupported view for {}", p.label()); }
            if !s.weight.is_finite() || !(0.0001..=16.).contains(&s.weight) {
                bail!("Invalid panel size weight");
            }
            if !p.accepts(s.edge) {
                bail!("Timeline supports top/bottom docks");
            }
        }
        for (edge, d) in &self.docks {
            let max = if edge.side() { 520. } else { 440. };
            let min = if edge.side() { 160. } else { 96. };
            if !d.size.is_finite() || !(min..=max).contains(&d.size) {
                bail!("Dock size outside supported range");
            }
            let visible = self.at(*edge);
            if d.active.is_some_and(|p| !visible.contains(&p))
                || (d.active.is_none() && !visible.is_empty())
            {
                bail!("Dock selection must reference a visible panel");
            }
        }
        Ok(())
    }
    pub fn at(&self, edge: Edge) -> Vec<PanelId> {
        self.order
            .iter()
            .copied()
            .filter(|p| self.panels[p].visible && self.panels[p].edge == edge && !self.centered(*p))
            .collect()
    }
    /// Same geometry drives painting, hit targets and timeline pointer mapping.
    pub fn panel_spans(&self, edge: Edge, length: f32, editing: bool) -> Vec<(PanelId, f32, f32)> {
        let ids = self.at(edge);
        if ids.is_empty() {
            return vec![];
        }
        let add = if editing {
            if edge.side() {
                32.
            } else {
                80.
            }
        } else {
            0.
        };
        let usable = (length - add - 4. * (ids.len() - 1) as f32).max(0.);
        let total: f32 = ids.iter().map(|p| self.panels[p].weight).sum();
        let mut offset = 0.;
        ids.into_iter()
            .map(|p| {
                let size = usable * self.panels[&p].weight / total;
                let result = (p, offset, size);
                offset += size + 4.;
                result
            })
            .collect()
    }
    /// Resolve insertion against the drag-start layout; moving a placeholder must
    /// never move the hit boundaries beneath the pointer.
    pub fn insertion_before(
        &self,
        panel: PanelId,
        edge: Edge,
        coordinate: f32,
        length: f32,
    ) -> Option<PanelId> {
        self.panel_spans(edge, length, true)
            .into_iter()
            .filter(|(p, _, _)| *p != panel)
            .find(|(_, offset, size)| coordinate < offset + size * 0.5)
            .map(|(p, _, _)| p)
    }
    /// Popovers open inward from the actual inline add tile, never across it.
    pub fn panel_picker(
        &self,
        edge: Edge,
        width: f32,
        height: f32,
        extents: [f32; 4],
        count: usize,
    ) -> ([f32; 4], [f32; 4]) {
        let populated = !self.at(edge).is_empty();
        let r = RoomBounds::new(width, height, extents, self.layout.side_corners, true).docks[edge as usize];
        let anchor = if edge.side() {
            [r.x + 2., r.y + if populated { r.h - 30. } else { (r.h - 28.) / 2. }, (r.w - 4.).max(0.), 28.]
        } else {
            [r.x + if populated { r.w - 78. } else { (r.w - 76.) / 2. }, r.y + 2., 76., (r.h - 4.).max(0.)]
        };
        let w = 228_f32.min((width - 16.).max(1.));
        let h = (50. + count.max(1) as f32 * 34.).min((height - 90.).max(1.));
        let (x, y) = match edge {
            Edge::Left => (anchor[0] + anchor[2] + 8., anchor[1] + anchor[3] - h),
            Edge::Right => (anchor[0] - w - 8., anchor[1] + anchor[3] - h),
            Edge::Top => (anchor[0] + anchor[2] - w, anchor[1] + anchor[3] + 8.),
            Edge::Bottom => (anchor[0] + anchor[2] - w, anchor[1] - h - 8.),
        };
        (
            anchor,
            [
                x.clamp(8., (width - w - 8.).max(8.)),
                y.clamp(56., (height - h - 34.).max(56.)),
                w,
                h,
            ],
        )
    }
    pub fn visible(&self, p: PanelId) -> bool {
        self.centered(p) || self.panels[&p].visible
    }

    pub fn shortcuts(&self) -> impl Iterator<Item = &QuickControl> {
        self.quick_controls.iter().chain(self.shortcut_sections.iter().flat_map(|section| &section.controls))
    }

    pub fn validate_shortcut_name(&self, name: &str, section: Option<Uuid>) -> Result<()> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 40 {
            bail!("Enter a section name up to 40 characters");
        }
        if self.shortcut_sections.iter().any(|item| Some(item.id) != section && item.name.eq_ignore_ascii_case(name)) {
            bail!("Choose a different section name");
        }
        Ok(())
    }

    fn unpin_shortcut(&mut self, control: &QuickControl) {
        self.quick_controls.retain(|pinned| pinned != control);
        for section in &mut self.shortcut_sections {
            section.controls.retain(|pinned| pinned != control);
        }
    }

    fn shortcut_section_index(&self, id: Uuid) -> Result<usize> {
        self.shortcut_sections.iter().position(|section| section.id == id)
            .ok_or_else(|| anyhow::anyhow!("Shortcut section unavailable"))
    }
    pub fn dock_control_visible(&self, set: &str, control: DockControl) -> bool {
        !self.hidden_dock_controls.get(set).is_some_and(|hidden| hidden.contains(&control))
    }
    pub fn apply_studio(&mut self, command: WorkspaceCommand) -> Result<()> {
        self.apply(command)
    }
    pub fn timeline_visible(&self) -> bool {
        self.panel_mounted(PanelId::Timeline)
    }
    fn reconcile(&mut self) {
        for e in Edge::ALL {
            let ids = self.at(e);
            let d = self.docks.get_mut(&e).unwrap();
            if !d.active.is_some_and(|p| ids.contains(&p)) {
                d.active = ids.first().copied();
            }
        }
    }
    pub fn apply(&mut self, c: WorkspaceCommand) -> Result<()> {
        let mut next = self.clone();
        match c {
            WorkspaceCommand::SetLayout { layout } => next.layout = layout,
            WorkspaceCommand::EditDesk { enabled } => next.switch_desk(enabled),
            WorkspaceCommand::SelectDesk { id } => next.select_desk(id)?,
            WorkspaceCommand::AddDesk => next.create_desk()?,
            WorkspaceCommand::RenameDesk { name } => next.rename_desk(&name)?,
            WorkspaceCommand::ShiftDesk { left } => next.shift_desk(left),
            WorkspaceCommand::DeleteDesk => next.delete_desk()?,
            WorkspaceCommand::CenterMonitor => next.put_center(PanelId::Monitor, None)?,
            WorkspaceCommand::RouteMonitor { panel, route } => {
                panel.validate_route(Some(&route))?;
                next.panels.get_mut(&panel).unwrap().route = Some(route);
            }
            WorkspaceCommand::PlaceCenter { panel, index } => next.put_center(panel, index)?,
            WorkspaceCommand::SetTheme { theme } => next.theme = theme,
            WorkspaceCommand::SetPanelView { panel, view } => {
                next.panels.get_mut(&panel).unwrap().view = view;
            }
            WorkspaceCommand::SetHeader { panel, mode } => {
                next.panels.get_mut(&panel).unwrap().header = mode;
            }
            WorkspaceCommand::SetDockControl { set, control, visible } => {
                if visible {
                    if let Some(hidden) = next.hidden_dock_controls.get_mut(&set) {
                        hidden.remove(&control);
                        if hidden.is_empty() { next.hidden_dock_controls.remove(&set); }
                    }
                } else {
                    next.hidden_dock_controls.entry(set).or_default().insert(control);
                }
            }
            WorkspaceCommand::SetShortcutColumns { columns } => next.shortcut_columns = columns,
            WorkspaceCommand::StyleShortcut {control,style} => {
                next.shortcut_styles.retain(|(c,_)|c!=&control);
                if style!=ShortcutStyle::default(){next.shortcut_styles.push((control,style));}
            }
            WorkspaceCommand::PinControl { control } => {
                if !next.shortcuts().any(|pinned| pinned == &control) {
                    next.quick_controls.push(control);
                }
            }
            WorkspaceCommand::UnpinControl { control } => {
                next.shortcut_styles.retain(|(c,_)|c!=&control);
                next.unpin_shortcut(&control);
            }
            WorkspaceCommand::MoveControl { control, before } => {
                if control == before || !next.shortcuts().any(|pinned| pinned == &control) {
                    bail!("Choose two different pinned controls");
                }
                next.unpin_shortcut(&control);
                let mut lists = std::iter::once(&mut next.quick_controls)
                    .chain(next.shortcut_sections.iter_mut().map(|section| &mut section.controls));
                let Some((pins, index)) = lists.find_map(|pins| {
                    let index = pins.iter().position(|pinned| pinned == &before)?;
                    Some((pins, index))
                }) else {
                    bail!("Choose two different pinned controls");
                };
                pins.insert(index, control);
            }
            WorkspaceCommand::MoveControlToSection { control, section } => {
                if !next.shortcuts().any(|pinned| pinned == &control) {
                    bail!("Shortcut unavailable");
                }
                let index = section.map(|id| next.shortcut_section_index(id)).transpose()?;
                next.unpin_shortcut(&control);
                match index {
                    Some(index) => next.shortcut_sections[index].controls.push(control),
                    None => next.quick_controls.push(control),
                }
            }
            WorkspaceCommand::AddShortcutSection { name } => {
                next.validate_shortcut_name(&name, None)?;
                next.shortcut_sections.push(ShortcutSection {
                    id: Uuid::new_v4(), name: name.trim().into(), controls: Vec::new(),
                });
            }
            WorkspaceCommand::RenameShortcutSection { section, name } => {
                let index = next.shortcut_section_index(section)?;
                next.validate_shortcut_name(&name, Some(section))?;
                next.shortcut_sections[index].name = name.trim().into();
            }
            WorkspaceCommand::ShiftShortcutSection { section, up } => {
                let index = next.shortcut_section_index(section)?;
                let target = if up { index.saturating_sub(1) } else { (index + 1).min(next.shortcut_sections.len() - 1) };
                next.shortcut_sections.swap(index, target);
            }
            WorkspaceCommand::RemoveShortcutSection { section } => {
                let index = next.shortcut_section_index(section)?;
                next.quick_controls.extend(next.shortcut_sections.remove(index).controls);
            }
            WorkspaceCommand::Place {
                panel,
                edge,
                before,
            } => {
                next.detach_center(panel);
                if !panel.accepts(edge) {
                    bail!("Timeline supports top/bottom docks");
                }
                if let Some(anchor) = before {
                    if anchor == panel || !next.at(edge).contains(&anchor) {
                        bail!("Insertion must reference another visible panel in the target dock");
                    }
                }
                next.order.retain(|p| *p != panel);
                let index = before
                    .and_then(|p| next.order.iter().position(|v| *v == p))
                    .unwrap_or_else(|| {
                        next.order
                            .iter()
                            .rposition(|p| next.panels[p].edge == edge)
                            .map_or(next.order.len(), |i| i + 1)
                    });
                next.order.insert(index, panel);
                let p = next.panels.get_mut(&panel).unwrap();
                p.edge = edge;
                p.visible = true;
                let d = next.docks.get_mut(&edge).unwrap();
                d.active = Some(panel);
                if edge.side() || panel == PanelId::Timeline || panel.is_monitor() {
                    d.collapsed = false;
                }
                d.hidden = false;
            }
            WorkspaceCommand::Move { panel, edge } => {
                next.detach_center(panel);
                if !panel.accepts(edge) {
                    bail!("Timeline supports top/bottom docks");
                }
                let p = next.panels.get_mut(&panel).unwrap();
                p.edge = edge;
                p.visible = true;
                let d = next.docks.get_mut(&edge).unwrap();
                d.active = Some(panel);
                if edge.side() || panel == PanelId::Timeline || panel.is_monitor() {
                    d.collapsed = false;
                }
                d.hidden = false;
            }
            WorkspaceCommand::Activate { panel } if next.centered(panel) => {},
            WorkspaceCommand::Activate { panel } => {
                let p = next.panels.get_mut(&panel).unwrap();
                p.visible = true;
                let d = next.docks.get_mut(&p.edge).unwrap();
                d.active = Some(panel);
                d.collapsed = false;
                d.hidden = false;
            }
            WorkspaceCommand::Visibility { panel, visible: true } if next.centered(panel) => {},
            WorkspaceCommand::Visibility { panel, visible } => {
                if !visible { next.detach_center(panel); }
                next.panels.get_mut(&panel).unwrap().visible = visible;
                if visible {
                    let e = next.panels[&panel].edge;
                    let dock = next.docks.get_mut(&e).unwrap();
                    dock.active = Some(panel);
                    if panel.is_monitor() || matches!(panel, PanelId::Timeline | PanelId::Assets | PanelId::Inspector) {
                        dock.collapsed = false;
                    }
                    dock.hidden = false;
                }
            }
            WorkspaceCommand::Collapse { edge, collapsed } => {
                let dock = next.docks.get_mut(&edge).unwrap();
                dock.collapsed = collapsed;
                if !collapsed {
                    dock.hidden = false;
                }
            }
            WorkspaceCommand::HideDock { edge, hidden } => {
                next.docks.get_mut(&edge).unwrap().hidden = hidden
            }
            WorkspaceCommand::Resize { edge, size } => {
                next.docks.get_mut(&edge).unwrap().size = size
            }
            WorkspaceCommand::ResizeDock {
                edge,
                size,
                collapsed,
            } => {
                let dock = next.docks.get_mut(&edge).unwrap();
                dock.size = size;
                dock.collapsed = collapsed;
                dock.hidden = false;
            }
            WorkspaceCommand::ResizeSplit {
                first,
                second,
                ratio,
            } => {
                if !ratio.is_finite() || !(0.05..=0.95).contains(&ratio) {
                    bail!("Invalid panel split");
                }
                let edge = next.panels[&first].edge;
                let ids = next.at(edge);
                let adjacent=ids.windows(2).any(|pair| pair == [first, second]);
                let across_hidden_timeline=next.docks[&edge].collapsed && ids.windows(3).any(|trio|trio==[first,PanelId::Timeline,second]);
                if !adjacent && !across_hidden_timeline {
                    bail!("Panel split must join adjacent visible panels");
                }
                let total = next.panels[&first].weight + next.panels[&second].weight;
                next.panels.get_mut(&first).unwrap().weight = total * ratio;
                next.panels.get_mut(&second).unwrap().weight = total * (1. - ratio);
            }
            WorkspaceCommand::Reset => {
                let mut fresh = Self::default();
                fresh.switch_desk(next.editing());
                next.layout = fresh.layout;
                next.panels = fresh.panels;
                next.order = fresh.order;
                next.docks = fresh.docks;
            }
        }
        if next.panels[&PanelId::Monitor].visible && !next.centered(PanelId::Monitor) { next.layout.monitor=None; }
        next.reconcile();
        for edge in Edge::ALL {
            let ids = next.at(edge);
            let sum: f32 = ids.iter().map(|p| next.panels[p].weight).sum();
            if sum > 0. {
                for panel in &ids {
                    next.panels.get_mut(panel).unwrap().weight *= ids.len() as f32 / sum;
                }
            }
        }
        next.validate()?;
        *self = next;
        Ok(())
    }
    /// Fit the workspace while reserving a useful canvas. Stored sizes are never
    /// overwritten when a small window temporarily constrains a dock.
    pub fn extents(&self, width: f32, height: f32) -> [f32; 4] {
        self.layout_extents(width, height, false)
    }
    pub fn layout_extents(&self, width: f32, height: f32, editing: bool) -> [f32; 4] {
        let mut out = [0.; 4];
        for (i, e) in Edge::ALL.into_iter().enumerate() {
            if editing {
                out[i] = if self.at(e).is_empty() {
                    if e.side() {
                        84.
                    } else {
                        56.
                    }
                } else {
                    // Edit placeholders expose membership without consuming the saved live-room footprint.
                    self.docks[&e].size.min(if e.side() { 200. } else { 112. })
                };
            } else if !self.at(e).is_empty() && !self.docks[&e].hidden {
                let d = &self.docks[&e];
                out[i] = if d.collapsed {
                    if e.side() {
                        0.
                    } else {
                        40.
                    }
                } else {
                    d.size
                };
            }
        }
        // In a short editor window reserve the compact prompt's hit area.
        // Shrink the preview before squeezing the Assistant or time ruler.
        let edit = self.editing() && !editing;
        let preview_width = if edit { 232. } else { 320. };
        let preview_height = if edit { 188. } else { 330. };
        for (a, b, budget) in [
            (0, 1, (width - preview_width).max(0.)),
            (2, 3, (height - preview_height).max(0.)),
        ] {
            let total = out[a] + out[b];
            if edit && a == 2 && total > budget && budget >= 80. {
                if out[a] == 40. { out[b] = budget - out[a]; continue; }
                if out[b] == 40. { out[a] = budget - out[b]; continue; }
            }
            if total > budget && total > 0. {
                let scale = budget / total;
                out[a] *= scale;
                out[b] *= scale;
            }
        }
        out
    }
    #[cfg(test)]
    pub fn restore_bounds(edge: Edge, width: f32, height: f32, extents: [f32; 4]) -> [f32; 4] {
        RoomBounds::new(width, height, extents, [false; 4], false).restore(edge)
    }
    #[cfg(test)]
    pub fn drop_target(x: f32, y: f32, width: f32, height: f32, extents: [f32; 4]) -> Option<Edge> {
        RoomBounds::new(width, height, extents, [false; 4], true).target(x, y)
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn compact_set_control_preferences_are_local_to_the_set_and_round_trip() {
        let mut workspace = Workspace::default();
        let set = "classic".to_owned();
        let update = |visible| WorkspaceCommand::SetDockControl {
            set: set.clone(), control: DockControl::Sources, visible,
        };
        let original = serde_json::to_value(&workspace).unwrap();
        workspace.apply(update(false)).unwrap();
        let mut restored: Workspace = serde_json::from_value(serde_json::to_value(workspace).unwrap()).unwrap();
        assert!(!restored.dock_control_visible(&set, DockControl::Sources));
        assert!(restored.dock_control_visible("another-set", DockControl::Sources));
        restored.apply(update(true)).unwrap();
        assert_eq!(original, serde_json::to_value(restored).unwrap());
    }

    #[test]
    fn shortcut_sections_keep_named_sounds_and_moves_durable() {
        let mut workspace = Workspace::default();
        let sound = QuickControl::Sound("effect-002".into());
        workspace.apply(WorkspaceCommand::PinControl { control: sound.clone() }).unwrap();
        workspace.apply(WorkspaceCommand::AddShortcutSection { name: "Sound effects".into() }).unwrap();
        workspace.apply(WorkspaceCommand::AddShortcutSection { name: "Studio".into() }).unwrap();
        let section = workspace.shortcut_sections[0].id;
        workspace.apply(WorkspaceCommand::MoveControlToSection {
            control: sound.clone(), section: Some(section),
        }).unwrap();
        workspace.apply(WorkspaceCommand::PinControl { control: sound.clone() }).unwrap();
        workspace.apply(WorkspaceCommand::RenameShortcutSection { section, name: "Cues".into() }).unwrap();
        workspace.apply(WorkspaceCommand::ShiftShortcutSection { section, up: false }).unwrap();
        let saved = serde_json::to_value(&workspace).unwrap();
        let mut restored: Workspace = serde_json::from_value(saved).unwrap();
        assert_eq!(restored.shortcuts().filter(|control| *control == &sound).count(), 1);
        assert_eq!(restored.shortcut_sections[1].name, "Cues");
        assert_eq!(restored.shortcut_sections[1].controls, [sound.clone()]);
        restored.apply(WorkspaceCommand::RemoveShortcutSection { section }).unwrap();
        assert_eq!(restored.quick_controls.last(), Some(&sound));
        assert_eq!(restored.shortcut_sections.len(), 1);
    }

    #[test]
    fn quick_controls_upgrade_and_persist_independently_of_panel_visibility() {
        let mut legacy = serde_json::to_value(Workspace::default()).unwrap();
        legacy.as_object_mut().unwrap().remove("quickControls");
        legacy.as_object_mut().unwrap().remove("shortcutColumns");
        legacy["panels"].as_object_mut().unwrap().remove("quickControls");
        legacy["order"].as_array_mut().unwrap().retain(|id| id != "quickControls");
        let mut workspace: Workspace = serde_json::from_value(legacy).unwrap();
        assert!(!workspace.panels[&PanelId::QuickControls].visible);
        assert_eq!(workspace.quick_controls, QuickControl::BUILT_INS);
        assert_eq!(workspace.shortcut_columns, ShortcutColumns::One);

        workspace.apply(WorkspaceCommand::MoveControl { control: QuickControl::Publish, before: QuickControl::Camera }).unwrap();
        workspace.apply(WorkspaceCommand::UnpinControl { control: QuickControl::Headline }).unwrap();
        workspace.apply(WorkspaceCommand::SetShortcutColumns { columns: ShortcutColumns::Two }).unwrap();
        let mut saved = serde_json::to_value(&workspace).unwrap();
        saved["quickControls"].as_array_mut().unwrap()
            .insert(0, serde_json::json!({"panel":"mixer"}));
        let restored: Workspace = serde_json::from_value(saved).unwrap();
        assert_eq!(restored.quick_controls, workspace.quick_controls);
        assert_eq!(restored.quick_controls.first(), Some(&QuickControl::Publish));
        assert!(!restored.quick_controls.contains(&QuickControl::Headline));
        assert_eq!(restored.shortcut_columns, ShortcutColumns::Two);
        assert!(!restored.panels[&PanelId::QuickControls].visible);
        assert!(!restored.panels[&PanelId::Mixer].visible);

        assert!(serde_json::from_value::<WorkspaceCommand>(serde_json::json!({
            "action":"pinControl", "control":{"panel":"mixer"}
        })).is_err());
    }


    #[test]
    fn edit_desk_preserves_both_layouts_and_horizontal_timeline() {
        let mut layout = Workspace::default();
        assert!(!layout.timeline_visible());
        assert!(PanelId::launch_panels().any(|panel| panel == PanelId::Timeline));
        let original = layout.panels.clone();
        layout.apply_studio(WorkspaceCommand::EditDesk { enabled:true }).unwrap();
        assert!(layout.timeline_visible());
        assert!(layout.visible(PanelId::Assets) && layout.visible(PanelId::Inspector));
        assert!(!layout.visible(PanelId::Assistant));
        let [left,right,top,bottom] = layout.extents(580.,446.);
        assert_eq!(top,0.);
        assert!(bottom >= 160. && left+right <= 348.01);
        assert!(layout.apply_studio(WorkspaceCommand::Move {panel: PanelId::Timeline,edge: Edge::Left}).is_err());
        layout.apply_studio(WorkspaceCommand::Move { panel:PanelId::Timeline, edge:Edge::Top }).unwrap();
        let mut restored: Workspace = serde_json::from_value(serde_json::to_value(layout).unwrap()).unwrap();
        restored.apply_studio(WorkspaceCommand::EditDesk { enabled:false }).unwrap();
        assert_eq!(original, restored.panels);
        restored.apply_studio(WorkspaceCommand::EditDesk { enabled:true }).unwrap();
        assert_eq!(restored.panels[&PanelId::Timeline].edge,Edge::Top);
        assert!(restored.timeline_visible());
    }

    #[test]
    fn shortcut_keys_are_unique_and_follow_pinned_actions() {
        let mut ws=Workspace::default();
        let style=ShortcutStyle{icon:4,color:2,digit:3,cues:vec![Cue::PlayMusic,Cue::Sound("wind-whoosh".into())]};
        let control=QuickControl::Camera;
        ws.apply(WorkspaceCommand::StyleShortcut{control:control.clone(),style:style.clone()}).unwrap();
        assert!(ws.apply(WorkspaceCommand::StyleShortcut{control:QuickControl::Layouts,style:style.clone()}).is_err());
        ws.apply(WorkspaceCommand::MoveControlToSection{control:control.clone(),section:None}).unwrap();
        let mut reloaded:Workspace=serde_json::from_value(serde_json::to_value(&ws).unwrap()).unwrap();
        assert_eq!(reloaded.shortcut_styles,vec![(control.clone(),style)]);
        reloaded.apply(WorkspaceCommand::UnpinControl{control}).unwrap();
        assert!(reloaded.shortcut_styles.is_empty());
    }
    #[test]
    fn panel_views_are_local_to_the_panel_and_desk() {
        use PanelView::*;
        let mut ws = Workspace::default();
        let legacy = serde_json::to_value(&ws).unwrap();
        assert!(legacy["panels"]["clips"].get("view").is_none());
        ws = serde_json::from_value(legacy).unwrap();
        for panel in PanelId::ALL {
            assert_eq!(ws.panels[&panel].view, Auto);
            assert_eq!(panel.views().len(),4);
            assert!(panel.views().starts_with(&[Auto,Compact,Expanded]));
            for &view in panel.views(){
                ws.apply(WorkspaceCommand::SetPanelView{panel,view}).unwrap();
                assert_eq!(ws.panels[&panel].view,view);
            }
            ws.apply(WorkspaceCommand::SetPanelView { panel, view: Compact }).unwrap();
            assert_eq!(ws.panels[&panel].header, HeaderMode::Standard);
        }
        let clips = PanelId::Clips;
        ws.apply(WorkspaceCommand::Move { panel: clips, edge: Edge::Left }).unwrap();
        ws.apply(WorkspaceCommand::SetHeader { panel: clips, mode: HeaderMode::Hidden }).unwrap();
        ws.apply(WorkspaceCommand::EditDesk { enabled: true }).unwrap();
        ws.apply(WorkspaceCommand::SetPanelView { panel: clips, view: Gallery }).unwrap();
        assert!(ws.apply(WorkspaceCommand::SetPanelView { panel: PanelId::Sources, view: Gallery }).is_err());
        ws = serde_json::from_value(serde_json::to_value(ws).unwrap()).unwrap();
        assert_eq!(ws.panels[&clips].view, Gallery);
        ws.apply(WorkspaceCommand::EditDesk { enabled: false }).unwrap();
        assert_eq!(ws.panels[&clips].header, HeaderMode::Hidden);
        assert!(ws.panels.values().all(|p| p.view == Compact));
    }

    #[test]
    fn header_mode_survives_moves_and_round_trips() {
        let mut ws = Workspace::default();
        let legacy = serde_json::to_value(&ws).unwrap();
        assert!(legacy["panels"]["guests"].get("header").is_none());
        for mode in HeaderMode::ALL {
            ws.apply(WorkspaceCommand::SetHeader { panel: PanelId::People, mode }).unwrap();
            ws.apply(WorkspaceCommand::Move { panel: PanelId::People, edge: Edge::Right }).unwrap();
            ws = serde_json::from_value(serde_json::to_value(&ws).unwrap()).unwrap();
            assert_eq!(ws.panels[&PanelId::People].header, mode);
        }
        for panel in PanelId::ALL {
            ws.apply(WorkspaceCommand::SetHeader { panel, mode: HeaderMode::Hidden }).unwrap();
        }
        ws.apply(WorkspaceCommand::SetTheme { theme: DeskTheme::OrbitalGreen }).unwrap();
        let restored: Workspace = serde_json::from_value(serde_json::to_value(&ws).unwrap()).unwrap();
        assert_eq!(restored, ws);
    }

    #[test]
    fn earlier_five_panel_layout_keeps_its_docks_and_adds_people_to_the_picker() {
        let original = Workspace::default();
        let mut old = serde_json::to_value(&original).unwrap();
        old["panels"].as_object_mut().unwrap().remove("guests");
        old["order"].as_array_mut().unwrap().retain(|p| p != "guests");
        let restored: Workspace = serde_json::from_value(old).unwrap();
        assert_eq!(restored.docks, original.docks);
        assert_eq!(restored.panels, original.panels);
        assert_eq!(restored.order[..5], [PanelId::Sources, PanelId::Scenes, PanelId::Mixer, PanelId::Controls, PanelId::Timeline]);
        assert_eq!(restored.order.last(), Some(&PanelId::People));
        assert!(!restored.visible(PanelId::People));
    }
    #[test]
    fn old_workspace_gains_the_optional_boomin_panel_once() {
        let mut old = serde_json::to_value(Workspace::default()).unwrap();
        old["panels"].as_object_mut().unwrap().remove("network");
        old["order"].as_array_mut().unwrap().retain(|id| id != "network");
        let mut workspace: Workspace = serde_json::from_value(old).unwrap();
        assert!(!workspace.visible(PanelId::Network));
        assert_eq!(PanelId::launch_panels().filter(|id| *id == PanelId::Network).count(), 1);
        for edge in Edge::ALL {
            workspace.apply(WorkspaceCommand::Place { panel: PanelId::Network, edge, before: None }).unwrap();
            assert_eq!(workspace.panels[&PanelId::Network].edge, edge);
        }
    }
    #[test]
    fn insertion_reorders_and_persists_in_every_dock_without_changing_sizes() {
        for edge in Edge::ALL {
            let mut w = Workspace::default();
            for panel in [PanelId::Sources, PanelId::Scenes, PanelId::Mixer] {
                w.apply(WorkspaceCommand::Move { panel, edge }).unwrap();
            }
            let sizes = w.docks.clone();
            w.apply(WorkspaceCommand::Place {
                panel: PanelId::Mixer,
                edge,
                before: Some(PanelId::Scenes),
            })
            .unwrap();
            assert_eq!(
                w.at(edge)
                    .into_iter()
                    .filter(|p| [PanelId::Sources, PanelId::Scenes, PanelId::Mixer].contains(p))
                    .collect::<Vec<_>>(),
                vec![PanelId::Sources, PanelId::Mixer, PanelId::Scenes]
            );
            w.apply(WorkspaceCommand::Place {
                panel: PanelId::Scenes,
                edge,
                before: Some(PanelId::Sources),
            })
            .unwrap();
            w.apply(WorkspaceCommand::Place {
                panel: PanelId::Scenes,
                edge,
                before: None,
            })
            .unwrap();
            assert_eq!(w.at(edge).last(), Some(&PanelId::Scenes));
            for e in Edge::ALL {
                assert_eq!(sizes[&e].size, w.docks[&e].size);
            }
            let restored: Workspace =
                serde_json::from_str(&serde_json::to_string(&w).unwrap()).unwrap();
            assert_eq!(w, restored);
        }
    }
    #[test]
    fn insertion_preview_is_local_and_invalid_drops_are_atomic() {
        let original = Workspace::default();
        let mut preview = original.clone();
        preview
            .apply(WorkspaceCommand::Place {
                panel: PanelId::Mixer,
                edge: Edge::Top,
                before: None,
            })
            .unwrap();
        assert!(!original.visible(PanelId::Mixer));
        assert!(preview.visible(PanelId::Mixer));
        for c in [
            WorkspaceCommand::Place {
                panel: PanelId::Sources,
                edge: Edge::Right,
                before: Some(PanelId::Sources),
            },
            WorkspaceCommand::Place {
                panel: PanelId::Timeline,
                edge: Edge::Left,
                before: None,
            },
            WorkspaceCommand::Place {
                panel: PanelId::Sources,
                edge: Edge::Top,
                before: Some(PanelId::Controls),
            },
        ] {
            let before = preview.clone();
            assert!(preview.apply(c).is_err());
            assert_eq!(before, preview);
        }
    }
    #[test]
    fn insertion_hit_tests_find_before_between_and_after_for_both_axes() {
        for edge in Edge::ALL {
            let mut w = Workspace::default();
            for panel in [PanelId::Sources, PanelId::Scenes, PanelId::Mixer] {
                w.apply(WorkspaceCommand::Move { panel, edge }).unwrap();
            }
            let spans = w.panel_spans(edge, 1000., true);
            let target = spans
                .iter()
                .find(|(p, _, _)| *p == PanelId::Scenes)
                .unwrap();
            assert_eq!(
                w.insertion_before(PanelId::Mixer, edge, 0., 1000.),
                Some(PanelId::Sources)
            );
            assert_eq!(
                w.insertion_before(PanelId::Mixer, edge, target.1 + 1., 1000.),
                Some(PanelId::Scenes)
            );
            assert_eq!(w.insertion_before(PanelId::Mixer, edge, 1000., 1000.), None);
        }
    }
    use super::*;
    #[test]
    fn hiding_each_dock_preserves_panels_and_geometry_on_reopen() {
        for edge in Edge::ALL {
            let mut w = Workspace::default();
            w.apply(WorkspaceCommand::Move {
                panel: PanelId::Sources,
                edge,
            })
            .unwrap();
            w.apply(WorkspaceCommand::Move {
                panel: PanelId::Mixer,
                edge,
            })
            .unwrap();
            let panels = w.at(edge);
            let size = w.docks[&edge].size;
            w.apply(WorkspaceCommand::HideDock { edge, hidden: true })
                .unwrap();
            assert_eq!(
                w.extents(1800., 1400.)[Edge::ALL.iter().position(|e| *e == edge).unwrap()],
                0.
            );
            let mut restored: Workspace =
                serde_json::from_str(&serde_json::to_string(&w).unwrap()).unwrap();
            restored
                .apply(WorkspaceCommand::Activate {
                    panel: PanelId::Sources,
                })
                .unwrap();
            assert!(!restored.docks[&edge].hidden);
            assert_eq!(restored.docks[&edge].size, size);
            assert_eq!(restored.at(edge), panels);
        }
        // Documents saved before hidden docks existed still load normally.
        let mut json = serde_json::to_value(Workspace::default()).unwrap();
        for dock in json["docks"].as_object_mut().unwrap().values_mut() {
            dock.as_object_mut().unwrap().remove("hidden");
        }
        let legacy: Workspace = serde_json::from_value(json).unwrap();
        assert!(legacy.docks.values().all(|d| !d.hidden));
    }
    #[test]
    fn panel_picker_opens_inward_for_every_dock_and_stays_on_screen() {
        for (width, height) in [(1440., 900.), (480., 360.)] {
            for edge in Edge::ALL {
                let mut w = Workspace::default();
                w.apply(WorkspaceCommand::Move {
                    panel: PanelId::Sources,
                    edge,
                })
                .unwrap();
                let extents = w.layout_extents(width, height, true);
                let (a, b) = w.panel_picker(edge, width, height, extents, 4);
                assert!(b[0] >= 8. && b[0] + b[2] <= width - 8.);
                assert!(b[1] >= 56. && b[1] + b[3] <= height - 34.);
                if width == 1440. {
                    match edge {
                        Edge::Left => assert!(b[0] > a[0] + a[2]),
                        Edge::Right => assert!(b[0] + b[2] < a[0]),
                        Edge::Top => assert!(b[1] > a[1] + a[3]),
                        Edge::Bottom => assert!(b[1] + b[3] < a[1]),
                    }
                }
            }
        }
    }
    #[test]
    fn split_resize_is_persistent_bounded_and_only_affects_adjacent_panels() {
        let mut w = Workspace::default();
        w.apply(WorkspaceCommand::Activate { panel: PanelId::Timeline }).unwrap();
        w.apply(WorkspaceCommand::Move {
            panel: PanelId::Scenes,
            edge: Edge::Bottom,
        })
        .unwrap();
        w.apply(WorkspaceCommand::ResizeSplit {
            first: PanelId::Scenes,
            second: PanelId::Timeline,
            ratio: 0.25,
        })
        .unwrap();
        let spans = w.panel_spans(Edge::Bottom, 1000., false);
        assert_eq!(
            spans,
            vec![(PanelId::Scenes, 0., 249.), (PanelId::Timeline, 253., 747.)]
        );
        let edit = w.panel_spans(Edge::Bottom, 1000., true);
        assert_eq!(edit[1].1 + edit[1].2, 920.);
        let saved: Workspace = serde_json::from_str(&serde_json::to_string(&w).unwrap()).unwrap();
        assert_eq!(w, saved);
        for (first, second, ratio) in [
            (PanelId::Sources, PanelId::Timeline, 0.5),
            (PanelId::Scenes, PanelId::Timeline, 0.),
            (PanelId::Scenes, PanelId::Timeline, f32::NAN),
        ] {
            assert!(w
                .apply(WorkspaceCommand::ResizeSplit {
                    first,
                    second,
                    ratio
                })
                .is_err());
            assert_eq!(w, saved);
        }
        let mut old = serde_json::to_value(Workspace::default()).unwrap();
        for panel in old["panels"].as_object_mut().unwrap().values_mut() {
            panel.as_object_mut().unwrap().remove("weight");
        }
        assert_eq!(
            serde_json::from_value::<Workspace>(old).unwrap(),
            Workspace::default()
        );
    }
    #[test]
    fn editing_exposes_all_members_without_changing_room_dock_state() {
        let mut w = Workspace::default();
        w.apply(WorkspaceCommand::Activate { panel: PanelId::Timeline }).unwrap();
        for panel in [PanelId::Sources, PanelId::Mixer, PanelId::Controls] {
            w.apply(WorkspaceCommand::Move {
                panel,
                edge: Edge::Right,
            })
            .unwrap();
        }
        w.apply(WorkspaceCommand::Collapse {
            edge: Edge::Right,
            collapsed: true,
        })
        .unwrap();
        w.apply(WorkspaceCommand::HideDock {
            edge: Edge::Bottom,
            hidden: true,
        })
        .unwrap();
        let saved = w.clone();
        let edit = w.layout_extents(1440., 900., true);
        assert_eq!(edit[1], 200.);
        assert_eq!(edit[3], 112.);
        assert_eq!(
            w.at(Edge::Right),
            vec![PanelId::Sources, PanelId::Mixer, PanelId::Controls]
        );
        assert_eq!(w, saved);
        assert_eq!(w.extents(1440., 900.)[1], 0.);
        assert_eq!(w.extents(1440., 900.)[3], 0.);
    }
    #[test]
    fn edit_mode_exposes_empty_docks_and_hit_tests_real_regions() {
        let mut w = Workspace::default();
        w.apply(WorkspaceCommand::Activate { panel: PanelId::Timeline }).unwrap();
        let extents = w.layout_extents(1440., 900., true);
        assert_eq!(extents[2], 56.);
        assert_eq!(w.extents(1440., 900.)[2], 0.);
        for (x, y, expected) in [
            (700., 70., Some(Edge::Top)),
            (700., 820., Some(Edge::Bottom)),
            (30., 300., Some(Edge::Left)),
            (1400., 300., Some(Edge::Right)),
            (700., 300., None),
            (700., 20., None),
            (-1., 300., None),
            (700., 890., None),
        ] {
            assert_eq!(Workspace::drop_target(x, y, 1440., 900., extents), expected);
        }
        let mut empty = w.clone();
        for panel in PanelId::ALL {
            empty
                .apply(WorkspaceCommand::Visibility {
                    panel,
                    visible: false,
                })
                .unwrap();
        }
        assert_eq!(
            empty.layout_extents(1440., 900., true),
            [84., 84., 56., 56.]
        );
        assert_eq!(empty.extents(1440., 900.), [0.; 4]);
    }
    #[test]
    fn loading_repairs_stale_dock_selection() {
        let mut saved = Workspace::default();
        saved.docks.get_mut(&Edge::Left).unwrap().active = Some(PanelId::Mixer);
        saved.docks.get_mut(&Edge::Top).unwrap().active = Some(PanelId::Timeline);
        saved.docks.get_mut(&Edge::Right).unwrap().active = None;
        let restored: Workspace = serde_json::from_value(serde_json::to_value(saved).unwrap()).unwrap();
        assert_eq!(restored, Workspace::default());
    }
    #[test]
    fn horizontal_drag_snaps_and_expands_symmetrically() {
        for edge in [Edge::Top, Edge::Bottom] {
            let mut base = Workspace::default();
            base.apply(WorkspaceCommand::Move {
                panel: PanelId::Timeline,
                edge,
            })
            .unwrap();
            base.apply(WorkspaceCommand::Resize { edge, size: 266. })
                .unwrap();
            // No unusable intermediate height on the way down; collapse only
            // after crossing the midpoint between compact and expanded.
            for (delta, extent) in [(-50., 216.), (-130., 160.), (-165., 160.), (-167., 40.)] {
                let mut w = base.clone();
                w.apply(Workspace::dock_drag(edge, 266., false, delta))
                    .unwrap();
                assert_eq!(
                    w.extents(1600., 1200.)[if edge == Edge::Top { 2 } else { 3 }],
                    extent
                );
                if extent == 40. {
                    assert_eq!(w.docks[&edge].size, 266.);
                }
            }
            base.apply(WorkspaceCommand::Collapse {
                edge,
                collapsed: true,
            })
            .unwrap();
            for (delta, collapsed, size) in [
                (4., true, 266.),
                (12., false, 160.),
                (62., false, 210.),
                (500., false, 440.),
                (0., true, 266.),
            ] {
                let mut w = base.clone();
                let command = Workspace::dock_drag(edge, 40., true, delta);
                let wire = serde_json::to_string(&command).unwrap();
                w.apply(serde_json::from_str(&wire).unwrap()).unwrap();
                assert_eq!(w.docks[&edge].collapsed, collapsed);
                assert_eq!(w.docks[&edge].size, size);
            }
        }
    }
    #[test]
    fn adding_panels_and_hiding_a_horizontal_dock_preserve_its_compact_mode() {
        for (edge, index) in [(Edge::Top, 2), (Edge::Bottom, 3)] {
            let mut w = Workspace::default();
            w.apply(WorkspaceCommand::Move { panel: PanelId::Sources, edge }).unwrap();
            w.apply(WorkspaceCommand::Collapse { edge, collapsed: true }).unwrap();
            let size = w.docks[&edge].size;
            w.apply(WorkspaceCommand::Move { panel: PanelId::Clips, edge }).unwrap();
            w.apply(WorkspaceCommand::Place {
                panel: PanelId::People,
                edge,
                before: Some(PanelId::Sources),
            }).unwrap();
            assert!(w.docks[&edge].collapsed);
            assert_eq!(w.docks[&edge].size, size);
            assert_eq!(w.extents(1440., 900.)[index], 40.);
            w.apply(WorkspaceCommand::HideDock { edge, hidden: true }).unwrap();
            assert_eq!(w.extents(1440., 900.)[index], 0.);
            w.apply(WorkspaceCommand::HideDock { edge, hidden: false }).unwrap();
            assert!(w.docks[&edge].collapsed);
            assert_eq!(w.extents(1440., 900.)[index], 40.);
        }
    }
    #[test]
    fn adding_panels_keeps_existing_dock_contents() {
        let mut w = Workspace::default();
        for panel in [PanelId::Scenes, PanelId::Mixer, PanelId::Controls] {
            w.apply(WorkspaceCommand::Move {
                panel,
                edge: Edge::Left,
            })
            .unwrap();
        }
        assert_eq!(w.at(Edge::Left).len(), 4);
        assert!(w.at(Edge::Left).contains(&PanelId::Sources));
        assert_eq!(w.docks[&Edge::Left].active, Some(PanelId::Controls));
        let before = w.clone();
        assert!(w
            .apply(WorkspaceCommand::Move {
                panel: PanelId::Timeline,
                edge: Edge::Left
            })
            .is_err());
        assert_eq!(w, before);
        w.apply(WorkspaceCommand::Activate {
            panel: PanelId::Sources,
        })
        .unwrap();
        assert_eq!(w.at(Edge::Left).len(), 4);
    }
    #[test]
    fn legacy_visibility_upgrades_and_roundtrips() {
        let w:Workspace=serde_json::from_str(r#"{"sources":false,"controls":true,"timeline":true,"timelineTop":true,"selected":"clip"}"#).unwrap();
        assert!(!w.visible(PanelId::Sources));
        assert_eq!(w.panels[&PanelId::Timeline].edge, Edge::Top);
        let json = serde_json::to_string(&w).unwrap();
        assert!(!json.contains("timelineTop"));
        assert_eq!(w, serde_json::from_str(&json).unwrap());
    }
    #[test]
    fn move_close_reopen_and_collapse_preserve_position() {
        let mut w = Workspace::default();
        w.apply(WorkspaceCommand::Move {
            panel: PanelId::Controls,
            edge: Edge::Top,
        })
        .unwrap();
        w.apply(WorkspaceCommand::Visibility {
            panel: PanelId::Controls,
            visible: false,
        })
        .unwrap();
        w.apply(WorkspaceCommand::Activate {
            panel: PanelId::Controls,
        })
        .unwrap();
        assert_eq!(w.docks[&Edge::Top].active, Some(PanelId::Controls));
        w.apply(WorkspaceCommand::Collapse {
            edge: Edge::Top,
            collapsed: true,
        })
        .unwrap();
        assert!(w.visible(PanelId::Controls));
        w.validate().unwrap();
    }
    #[test]
    fn invalid_workspace_edit_is_atomic() {
        let mut w = Workspace::default();
        let original = w.clone();
        for c in [
            WorkspaceCommand::Move {
                panel: PanelId::Timeline,
                edge: Edge::Left,
            },
            WorkspaceCommand::Resize {
                edge: Edge::Left,
                size: f32::NAN,
            },
            WorkspaceCommand::Resize {
                edge: Edge::Top,
                size: 10000.,
            },
        ] {
            assert!(w.apply(c).is_err());
            assert_eq!(w, original);
        }
    }
    #[test]
    fn selected_tab_recovers_when_closed_or_moved() {
        let mut w = Workspace::default();
        w.apply(WorkspaceCommand::Move {
            panel: PanelId::Mixer,
            edge: Edge::Left,
        })
        .unwrap();
        w.apply(WorkspaceCommand::Visibility {
            panel: PanelId::Mixer,
            visible: false,
        })
        .unwrap();
        assert_eq!(w.docks[&Edge::Left].active, Some(PanelId::Sources));
        w.apply(WorkspaceCommand::Move {
            panel: PanelId::Sources,
            edge: Edge::Right,
        })
        .unwrap();
        assert_eq!(w.docks[&Edge::Left].active, None);
        w.validate().unwrap();
    }
    #[test]
    fn collapsed_sides_leave_no_rail_and_reopen_at_saved_size() {
        let mut w = Workspace::default();
        w.apply(WorkspaceCommand::Activate { panel: PanelId::Timeline }).unwrap();
        for edge in Edge::ALL {
            w.apply(WorkspaceCommand::Collapse {
                edge,
                collapsed: true,
            })
            .unwrap();
        }
        let saved: Workspace = serde_json::from_str(&serde_json::to_string(&w).unwrap()).unwrap();
        assert_eq!(saved.extents(1440., 900.), [0., 0., 0., 40.]);
        assert_eq!(
            saved.layout_extents(1440., 900., true),
            [200., 200., 56., 112.]
        );
        let size = w.docks[&Edge::Left].size;
        w.apply(WorkspaceCommand::Activate {
            panel: PanelId::Sources,
        })
        .unwrap();
        assert_eq!(w.extents(1440., 900.)[0], size);
        w.apply(WorkspaceCommand::Move {
            panel: PanelId::Controls,
            edge: Edge::Top,
        })
        .unwrap();
        w.apply(WorkspaceCommand::Collapse {
            edge: Edge::Top,
            collapsed: true,
        })
        .unwrap();
        assert_eq!(w.extents(1440., 900.)[2], 40.);
    }
    #[test]
    fn hidden_docks_have_in_bounds_restore_targets_and_editing_preserves_sizes() {
        for (width, height) in [(1440., 900.), (480., 360.)] {
            let mut w = Workspace::default();
            for edge in Edge::ALL {
                w.apply(WorkspaceCommand::HideDock { edge, hidden: true })
                    .unwrap();
            }
            let saved = w.clone();
            let extents = w.extents(width, height);
            for edge in Edge::ALL {
                let b = Workspace::restore_bounds(edge, width, height, extents);
                assert!(b[0] >= 0. && b[0] + b[2] <= width);
                assert!(b[1] >= 48. && b[1] + b[3] <= height - 26.);
                let mut restored = w.clone();
                restored
                    .apply(WorkspaceCommand::Collapse {
                        edge,
                        collapsed: false,
                    })
                    .unwrap();
                assert!(!restored.docks[&edge].hidden && !restored.docks[&edge].collapsed);
                assert_eq!(restored.docks[&edge].size, saved.docks[&edge].size);
            }
            let edit = w.layout_extents(width, height, true);
            assert!(edit[0] <= 200. && edit[1] <= 200. && edit[2] <= 112. && edit[3] <= 112.);
            assert_eq!(w, saved);
        }
    }
    #[test]
    fn small_window_preserves_canvas_and_saved_sizes() {
        let w = Workspace::default();
        let e = w.extents(800., 600.);
        assert!(e[0] + e[1] <= 480.01);
        assert!(e[2] + e[3] <= 270.01);
        assert_eq!(w.docks[&Edge::Left].size, 240.);
    }
}

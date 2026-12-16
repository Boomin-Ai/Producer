use crate::model::{discussion_layout, CanvasView, RoomProject, SetLayoutPair, GUEST_SOURCES};
use crate::workspace::{Edge, PanelId, Workspace};
use anyhow::{Context, Result};
use producer_production_contract::{Flow, Orientation, Role, Set, Show, Source};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Starter {
    Clips,
    Classic,
    AtmosphereAerie,
    Pilot,
    GameShow,
}

#[derive(Deserialize)]
pub(crate) struct AuthoredStudio {
    pub set: Set,
    pub show: Show,
}

pub(crate) const RELEASE_EPISODE: &[u8] = include_bytes!("../../../../site/updates/shows/0.5.52.json");

pub(crate) fn classic() -> Result<AuthoredStudio> {
    let mut classic: AuthoredStudio = serde_json::from_slice(include_bytes!("../starter-sets/classic.json"))?;
    add_discussion(&mut classic.set, false);
    Ok(classic)
}

pub(crate) fn discussion_pair() -> SetLayoutPair {
    SetLayoutPair { landscape: "discussion-landscape".into(), vertical: "discussion-vertical".into() }
}

fn add_discussion(set: &mut Set, upgrade_preview: bool) {
    let pair = discussion_pair();
    if !upgrade_preview && pair.exists_in(set) {
        return;
    }
    for (id, original, orientation, fallback) in [
        (pair.landscape, "landscape", Orientation::Landscape, (1280, 720)),
        (pair.vertical, "vertical", Orientation::Vertical, (720, 1280)),
    ] {
        let (width, height) = set.layouts.get(original).map_or(fallback, |layout| (layout.width, layout.height));
        if upgrade_preview && set.layouts.get(&id).is_some_and(|layout| {
            matches!(layout.root.flow, Flow::Overlay)
                && layout.root.children.iter().map(|child| child.id.as_str()).eq(["classic-title", "discussion-stage"])
        }) {
            set.layouts.insert(id, discussion_layout(width, height, orientation));
            continue;
        }
        set.layouts.entry(id).or_insert_with(|| discussion_layout(width, height, orientation));
    }
    *set = set.clone().with_output_graphs();
}

pub(crate) fn install_discussion(project: &mut RoomProject, upgrade_preview: bool) {
    if let Some(set) = project.production.sets.get_mut("classic") {
        add_discussion(set, upgrade_preview);
        for source in GUEST_SOURCES {
            project.production.sources.entry(source.into()).or_insert(Source::Live { role: Role::Guest });
        }
    }
}

/// Sets and shows determine the picture. The starting desk only arranges controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum StudioLayout {
    #[default]
    Live,
    Interview,
    Highlights,
    Editor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Setup {
    pub starter: Starter,
    pub layout: StudioLayout,
}

impl Default for Setup {
    fn default() -> Self {
        Self { starter: Starter::Classic, layout: StudioLayout::Live }
    }
}

impl Setup {
    pub fn apply(self, project: &mut RoomProject) -> Result<()> {
        self.starter.apply(project)?;
        project.workspace = self.layout.workspace()?;
        Ok(())
    }
}

impl StudioLayout {
    pub const ALL: [Self; 4] = [Self::Live, Self::Interview, Self::Highlights, Self::Editor];

    pub fn workspace(self) -> Result<Workspace> {
        use crate::workspace::{PanelView, WorkspaceCommand};
        use Edge::{Bottom, Left, Right};
        use PanelId::{Clips, Controls, Mixer, People, Scenes, Sources};
        let mut ws = Workspace::default();
        if self == Self::Editor {
            ws.apply(WorkspaceCommand::EditDesk { enabled: true })?;
            return Ok(ws);
        }
        // The same description drives both the miniature and the saved desk.
        let groups: &[(Edge, f32, &[PanelId])] = match self {
            Self::Live => &[(Left, 244., &[Sources, Scenes]), (Right, 290., &[Controls]), (Bottom, 172., &[Mixer])],
            Self::Interview => &[(Left, 232., &[Sources]), (Right, 288., &[Controls]), (Bottom, 192., &[People])],
            Self::Highlights => &[(Left, 244., &[Sources, Controls]), (Right, 308., &[Clips])],
            Self::Editor => unreachable!(),
        };
        ws.layout.side_corners = match self {
            Self::Live => [true; 4],
            Self::Interview => [false, true, false, true],
            _ => [false; 4],
        };
        for panel in ws.panels.values_mut() { panel.visible = false; }
        for dock in ws.docks.values_mut() { dock.active = None; }
        ws.order.clear();
        for &(edge, size, ids) in groups {
            let dock = ws.docks.get_mut(&edge).unwrap();
            dock.size = size;
            dock.active = ids.first().copied();
            for &id in ids {
                let p = ws.panels.get_mut(&id).unwrap();
                p.edge = edge;
                p.visible = true;
                if matches!(id, Scenes | Mixer) || (id == Sources && self == Self::Highlights) {
                    p.view = PanelView::Compact;
                }
                ws.order.push(id);
            }
        }
        ws.order.extend(PanelId::ALL.into_iter().filter(|id| !ws.panels[id].visible));
        ws.validate()?;
        Ok(ws)
    }
}

impl Starter {
    pub(crate) const ALL: [Self; 5] = [
        Self::Classic, Self::AtmosphereAerie, Self::Clips, Self::Pilot, Self::GameShow,
    ];

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Clips => "clips",
            Self::Classic => "classic",
            Self::AtmosphereAerie => "atmosphere-aerie",
            Self::Pilot => "pilot",
            Self::GameShow => "game-show",
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Clips => "Clips Studio",
            Self::Classic => "Classic",
            Self::AtmosphereAerie => "Atmosphere Aerie",
            Self::Pilot => "Pilot Studio",
            Self::GameShow => "Game Show",
        }
    }

    pub(crate) fn is_show(self) -> bool {
        matches!(self, Self::Classic | Self::GameShow)
    }

    pub(crate) fn description(self) -> &'static str {
        match self {
            Self::Clips => "Turn a shared window into portrait clips.",
            Self::Classic => "Start with your camera, guests and screen share.",
            Self::AtmosphereAerie => "Present from a mountain observatory.",
            Self::Pilot => "Demo a project and shape a Set as you go.",
            Self::GameShow => "Ask a Yes or No question and reveal the answer.",
        }
    }

    pub(crate) fn art(self) -> &'static [u8] {
        match self {
            Self::Clips => include_bytes!("../starter-studios/clips.jpg"),
            Self::Classic => include_bytes!("../starter-studios/classic.jpg"),
            Self::AtmosphereAerie => include_bytes!("../starter-studios/atmosphere-aerie.jpg"),
            Self::Pilot => include_bytes!("../starter-studios/pilot.jpg"),
            Self::GameShow => include_bytes!("../starter-studios/game-show.jpg"),
        }
    }

    pub(crate) fn workspace(self) -> Workspace {
        use Edge::{Bottom, Left, Right};
        use PanelId::{Assistant, Clips, Controls, Mixer, People, Scenes, Sources};

        let mut workspace = Workspace::default();
        for panel in workspace.panels.values_mut() {
            panel.visible = false;
        }
        for dock in workspace.docks.values_mut() {
            dock.active = None;
        }
        let sides = match self {
            Self::Clips => [(Left, [Some(Sources), Some(Controls)]), (Right, [Some(Clips), None])],
            Self::Classic | Self::AtmosphereAerie | Self::GameShow => {
                [(Left, [Some(People), Some(Sources)]), (Right, [Some(Controls), None])]
            }
            Self::Pilot => [(Left, [Some(Sources), Some(Controls)]), (Right, [Some(Assistant), None])],
        };
        let bottom = if matches!(self, Self::Classic | Self::AtmosphereAerie) {
            [None, None]
        } else {
            [Some(Scenes), Some(Mixer)]
        };
        let layout = sides.into_iter().chain([(Bottom, bottom)]);
        let mut order = Vec::new();
        for (edge, panels) in layout {
            let dock = workspace.docks.get_mut(&edge).unwrap();
            dock.active = panels[0];
            dock.size = match edge {
                Left => 248.,
                Right => 300.,
                Bottom => 162.,
                _ => dock.size,
            };
            for id in panels.into_iter().flatten() {
                let panel = workspace.panels.get_mut(&id).unwrap();
                panel.edge = edge;
                panel.visible = true;
                order.push(id);
            }
        }
        order.extend(PanelId::ALL.into_iter().filter(|id| !workspace.panels[id].visible));
        workspace.order = order;
        workspace
    }

    fn authored(self, project: &mut RoomProject) -> Result<AuthoredStudio> {
        match self {
            Self::Classic => {
                crate::starter_sets::register_classic_skyline(project);
                classic()
            }
            Self::AtmosphereAerie => crate::starter_sets::aerie(project),
            _ => {
                let mut catalog: BTreeMap<String, AuthoredStudio> =
                    serde_json::from_slice(include_bytes!("../starter-studios/catalog.json"))?;
                catalog.remove(self.key()).context("Starter studio is missing")
            }
        }
    }

    pub(crate) fn apply(self, project: &mut RoomProject) -> Result<()> {
        let studio = self.authored(project)?;
        let id = studio.show.set.clone();
        if matches!(self, Self::Classic | Self::GameShow) {
            project.production.sources.entry("rtc-guest".into()).or_insert(Source::Live { role: Role::Guest });
        }
        project.production.sets.insert(id.clone(), studio.set);
        if self == Self::Classic {
            install_discussion(project, false);
        }
        if self.is_show() {
            project.production.shows.insert(id.clone(), studio.show);
        }
        project.workspace = self.workspace();
        if self == Self::Clips {
            project.canvas.view = CanvasView::Vertical;
        }
        project.scene = id.clone();
        project.mount_set(Some(id.clone()), None)?;
        if let Some(scene) = project.room_scenes.get_mut(&project.active_scene) {
            scene.mounted_show = self.is_show().then_some(id);
            scene.name = "Main".into();
        }
        Ok(())
    }
}

/// Compare a saved design with the shipped composition before using its packaged posters.
pub(crate) fn stock_sets() -> &'static BTreeMap<String, Set> {
    static STOCK: std::sync::OnceLock<BTreeMap<String, Set>> = std::sync::OnceLock::new();
    STOCK.get_or_init(|| {
        Starter::ALL.into_iter().map(|starter| {
            let mut project = RoomProject::demo();
            let authored = starter.authored(&mut project).expect("valid bundled starter");
            (authored.show.set, authored.set.with_output_graphs())
        }).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_starter_opens_with_a_valid_set_and_its_workflow_panels() {
        use PanelId::{Assistant, Clips, Controls, Mixer, People, Scenes, Sources, Timeline};
        for (starter, focus) in [
            (Starter::Clips, Clips), (Starter::Classic, People), (Starter::AtmosphereAerie, People),
            (Starter::Pilot, Assistant), (Starter::GameShow, Controls),
        ] {
            let mut room = RoomProject::demo();
            starter.apply(&mut room).unwrap();
            assert_eq!(room.mounted_set.as_deref(), Some(room.scene.as_str()));
            assert_eq!(room.room_scenes[&room.active_scene].mounted_show.is_some(), starter.is_show());
            assert_eq!(room.production.shows.contains_key(&room.scene), starter.is_show());
            assert!(room.playing_segment.is_none());
            assert_eq!(room.canvas.view == CanvasView::Vertical, starter == Starter::Clips);
            for panel in [focus, Controls, Sources] {
                assert!(room.workspace.visible(panel), "{starter:?} missing {panel:?}");
            }
            let simple = matches!(starter, Starter::Classic | Starter::AtmosphereAerie);
            for panel in [Mixer, Scenes] {
                assert_eq!(room.workspace.visible(panel), !simple);
            }
            assert!(!room.workspace.visible(Timeline));
            room.workspace.validate().unwrap();
            room.compile().unwrap();
            let set = &room.production.sets[&room.scene];
            crate::render_graph::inspect(set).unwrap();
            for choice in room.set_layout_choices(&room.scene) {
                room.mount_set(Some(room.scene.clone()), Some(choice.pair)).unwrap();
                room.live_set().unwrap().compile().unwrap();
            }
        }
    }
}

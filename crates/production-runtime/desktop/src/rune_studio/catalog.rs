use crate::studio_presets::Starter;
use anyhow::{ensure, Result};
use std::{
    fs,
    path::{Path, PathBuf},
};
pub(super) struct RoomEntry {
    pub path: PathBuf,
    pub title: String,
    pub last_set: Option<String>,
    project: Option<Project>,
}

#[derive(Clone)]
struct Project {
    name: String,
    revision: u64,
    modified: Option<std::time::SystemTime>,
}

fn saved_project(path: &Path) -> Option<Project> {
    #[derive(serde::Deserialize)]
    struct Name { name: String }
    #[derive(serde::Deserialize)]
    struct Summary { project: Option<Name>, edit: Edit }
    #[derive(serde::Deserialize)]
    struct Edit { name: String, revision: u64 }
    let dir = path.join("Editorial");
    let file = dir.join("current.json");
    if !dir.symlink_metadata().ok()?.is_dir() || !file.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let summary: Summary = serde_json::from_slice(&fs::read(&file).ok()?).ok()?;
    Some(Project {
        name: summary.project.filter(|p| !p.name.trim().is_empty()).map(|p| p.name).unwrap_or(summary.edit.name),
        revision: summary.edit.revision,
        modified: file.metadata().and_then(|m| m.modified()).ok(),
    })
}

fn private_project(base: &Path, path: &Path) -> bool {
    path.parent() == Some(base) && path != base.join("rooms") && path != base.join("boomin-workspaces")
}

pub(super) struct Destination {
    pub path: PathBuf,
    pub name: String,
    pub main: bool,
    pub last_set: Option<String>,
    project: Option<Project>,
    pub remote: Option<(String, crate::boomin_account::RemoteRoom)>,
}

impl Destination {
    pub fn open(&self, s: &mut Studio) {
        if let Some((brand, room)) = &self.remote {
            s.open_remote(brand.clone(), room.clone(), None);
        } else {
            s.open(self.path.clone());
        }
    }
}
pub(super) fn catalog(root: &Path) -> Result<Vec<RoomEntry>> {
    let mut paths = vec![root.to_path_buf()];
    let dir = root.join("rooms");
    if dir.exists() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() && entry.path().join("room.json").is_file() {
                paths.push(entry.path());
            }
        }
    }
    let mut rooms: Vec<_> = paths
        .into_iter()
        .map(|path| {
            let (title, last_set) = crate::model::saved_studio(&path)
                .unwrap_or_else(|| ("Native Studio".into(), None));
            RoomEntry { project: saved_project(&path), path, title, last_set }
        }).collect();
    // Private editing studios can live directly under Studio. Never walk
    // boomin-workspaces here. Membership is supplied by the active account.
    let Ok(children) = fs::read_dir(root) else { return Ok(rooms) };
    for entry in children.flatten() {
        let path = entry.path();
        if !private_project(root, &path) || !entry.file_type().is_ok_and(|t| t.is_dir())
            || !path.join("room.json").symlink_metadata().is_ok_and(|m| m.is_file()) {
            continue;
        }
        let Some(project) = saved_project(&path) else { continue };
        if let Some((title, last_set)) = crate::model::saved_studio(&path) {
            rooms.push(RoomEntry { path, title, last_set, project: Some(project) });
        }
    }
    rooms.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(rooms)
}
pub(super) fn create_room(root: &Path, name: &str, starter: Option<Starter>) -> Result<PathBuf> {
    let name = name.trim();
    ensure!(
        !name.is_empty() && name.chars().count() <= 80,
        "Enter a studio name (up to 80 characters)"
    );
    let parent = root.join("rooms");
    fs::create_dir_all(&parent)?;
    let dir = tempfile::Builder::new()
        .prefix("room-")
        .tempdir_in(parent)?;
    let mut project = crate::model::RoomProject::demo();
    project.room = dir
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_ascii_lowercase();
    project.production.id = project.room.clone();
    project.production.title = name.into();
    starter.unwrap_or(Starter::Classic).apply(&mut project)?;
    project.compile()?;
    let mut file = fs::File::create(dir.path().join("room.json"))?;
    serde_json::to_writer_pretty(&mut file, &project)?;
    file.sync_all()?;
    Ok(dir.keep())
}

use super::{
    button, col, color, el, field, row, theme, title, El, Page, Studio, SurfaceFit, TextEdit, MINT, MUTED,
    PANEL, SURFACE, TEXT,
};
pub(super) fn starters(s: &Studio, width: f32) -> El {
    let available = (width - 48.).clamp(160., 782.);
    let mut page = col().w(available).max_w(available).gap(14.);
    page = page.child(row().child(button(
        "starter-back",
        if s.naming {
            "‹ Starters"
        } else {
            "‹ Studios"
        },
        false,
        |s| {
            if s.naming {
                s.naming = false;
            } else {
                s.page = Page::Studios;
            }
        },
    )));
    if s.naming {
        page = page
            .child(title(
                s.starter.unwrap_or(Starter::Classic).name(),
                26.,
                700.,
                TEXT,
            ))
            .child(title("Studio name", 12., 500., MUTED))
            .child(
                field("studio-name", &s.name, |s| &mut s.name)
                    .max_w(440.)
                    .on_submit(|s: &mut Studio, _| s.create()),
            )
            .child(row().child(button("create", "Create Studio", true, Studio::create)));
    } else {
        page = page.child(title("Choose a starter", 28., 700., TEXT));
        let columns = if available >= 610. { 3 } else if available >= 340. { 2 } else { 1 };
        let card_width = (available - 14. * (columns - 1) as f32) / columns as f32;
        for (r, starters) in Starter::ALL.chunks(columns).enumerate() {
            let mut cards = row().key(format!("starter-row-{r}")).gap(14.);
            for (i, &starter) in starters.iter().enumerate() {
                let mut art = el()
                    .w(card_width)
                    .h(card_width * 0.39)
                    .fill(color(PANEL));
                if let Some(images) = &s.starter_images {
                    art = art.pixels_fit(images[r * columns + i].pixels(), SurfaceFit::Fill);
                }
                cards = cards.child(
                    col()
                        .key(starter.key())
                        .w(card_width)
                        .radius(13.)
                        .clip_rounded(13.)
                        .border(1., color(0x263443))
                        .fill(color(0x101924))
                        .role("button")
                        .focusable(true)
                        .label(starter.name())
                        .child(art)
                        .child(
                            col()
                                .padding(10.)
                                .gap(3.)
                                .child(title(if starter.is_show() { "Show" } else { "Set" }, 11., 650., MINT))
                                .child(title(starter.name(), 16., 700., TEXT))
                                .child(title(starter.description(), 12., 450., MUTED)),
                        )
                        .on_press(move |s: &mut Studio| {
                            s.starter = Some(starter);
                            s.name = TextEdit::new(starter.name());
                            s.naming = true;
                        }),
                );
            }
            page = page.child(cards);
        }
    }
    col()
        .w_full()
        .key("starters-scroll")
        .min_h(0.)
        .grow(1.)
        .items_center()
        .padding(20.)
        .child(page)
        .scroll(Default::default())
}
fn studio_card(width: f32) -> El {
    col().w(width).h(116.).padding(12.).gap(5.).radius(12.)
        .fill(color(theme::ROW)).border(1., color(theme::SEAM))
}

fn interactive_card(card: El) -> El {
    card.role("button").focusable(true)
        .focus_ring(2., 2., color(MINT))
        .hover_fill(color(SURFACE)).hover_border(color(theme::SLIDER_VALUE))
        .press_fill(color(theme::TOOL_SELECTED))
}

// Studio cards and the set picker must agree on who may open a room.
pub(super) fn destinations(s: &Studio) -> Vec<Destination> {
    let mut entries = Vec::new();
    if let Some(a) = &s.settings.account {
        for room in &a.rooms {
            entries.push(Destination {
                path: crate::boomin_account::room_path(&s.base, &a.login.storage_brand, room.id),
                name: room.title.clone().unwrap_or_else(|| "Studio".into()),
                main: room.is_default,
                last_set: room.last_set.clone(),
                project: None,
                remote: Some((a.login.brand.clone(), room.clone())),
            });
        }
    }
    for room in &s.rooms {
        if s.settings.account.is_some() && !private_project(&s.base, &room.path) { continue; }
        entries.push(Destination {
            path: room.path.clone(), name: room.title.clone(), main: room.path == s.base,
            last_set: room.last_set.clone(), project: room.project.clone(), remote: None,
        });
    }
    entries.sort_by_key(|entry| (
        !s.live.as_ref().is_some_and(|live| entry.path == live.handle.root),
        std::cmp::Reverse(entry.project.as_ref().and_then(|project| project.modified)),
    ));
    entries
}

pub(super) fn studios(s: &Studio, width: f32) -> El {
    let available = (width - 44.).max(160.);
    let cols = ((available + 14.) / 234.).floor().max(1.) as usize;
    let tile_width = (available - 14. * (cols - 1) as f32) / cols as f32;
    let mut page = col().w_full().px(22.).py(14.).gap(14.);
    let mut tiles = Vec::new();
    for (i, destination) in destinations(s).into_iter().enumerate() {
        let path = destination.path.clone();
        let main = destination.main;
        let remote = &destination.remote;
        let private = private_project(&s.base, &path);
        let name = destination.name.clone();
        let last_set = destination.last_set.clone();
        let active = s.live.as_ref().is_some_and(|l| l.handle.root == path);
        let name = if remote.is_none() && active {
            s.live.as_ref().unwrap().snapshot.project.production.title.clone()
        } else { name };
        let current = s.live.as_ref().filter(|live| live.handle.root == path);
        let last_set = current.and_then(|live| {
            let project = &live.snapshot.project;
            live.snapshot.program_segment.as_ref().and_then(|(show,_)| project.production.shows.get(show))
                .map(|show| &show.set).or(project.last_output_set.as_ref()).or(project.mounted_set.as_ref()).map(|id| crate::model::set_label(id))
        }).or(last_set);
        let detail = if let Some(project) = &destination.project {
            let attached = active && s.nle.edit.revision >= project.revision;
            let label = if attached { s.nle.project_name() } else { &project.name };
            let revision = if attached { s.nle.edit.revision } else { project.revision };
            format!("{label} · rev {revision}")
        } else { last_set.map_or_else(|| "No set history".into(), |set| format!("Last set · {set}")) };
        let history = title(&detail, 12., 450., MUTED).help_when_truncated(detail);
        let menu = s.card_menu.as_ref().filter(|m| m.path == path && m.belongs_to(s));
        let tile = col().key(format!("studio-card-{i}")).w(tile_width).h(116.);
        let mut card = studio_card(tile_width);
        if main || active {
            card = card.border(1., color(MINT).alpha(0.42));
        }
        if let Some(menu) = menu {
            let heading = row().w_full().items_center().gap(4.)
                .child(title(&name, 15., 650., TEXT).grow(1.).help_when_truncated(name.clone()))
                .child(super::panels::tool("dismiss-studio-actions", "more", "Close studio actions",
                    true, |s| s.card_menu = None).size(25., 24.));
            card = card.child(heading);
            if menu.mode == CardMode::Actions {
                card = card.child(history);
            }
            tiles.push(tile.child(card.child(manage_controls(s, menu, active))));
            continue;
        }
        let can_manage = remote.as_ref().is_none_or(|(_, studio)| studio.can_manage != Some(false));
        let badge = if active { "Open on this Mac" } else if main { "Main stage" } else if private { "On this Mac" } else { "" };
        let heading = row().w_full().h(24.).items_center()
            .child(title(badge, 11., 600., MINT).grow(1.));
        let manage = if !private && (can_manage || active) {
            let edit_path = path.clone();
            let edit_name = name.clone();
            let edit_remote = remote.as_ref().map(|(brand, studio)| (brand.clone(), studio.id));
            Some(super::panels::tool(&format!("manage-studio-{i}"), "more",
                "Manage studio", false, move |s| {
                    s.card_menu = Some(Manage {
                        path: edit_path.clone(), main, remote: edit_remote.clone(),
                        edit: TextEdit::new(&edit_name), mode: CardMode::Actions, submitted: false,
                    });
                }).size(25., 24.).absolute(tile_width - 37., 12.))
        } else { None };
        let open = interactive_card(card)
            .key(format!("room-{i}")).label(name.clone())
            .child(heading)
            .child(title(&name, 17., 650., TEXT).wrap().max_lines(2).help_when_truncated(name))
            .child(history)
            .on_press(move |s: &mut Studio| {
                s.card_menu = None;
                destination.open(s);
            });
        let tile = tile.child(open);
        tiles.push(if let Some(manage) = manage { tile.child(manage) } else { tile });
    }
    tiles.push(
        interactive_card(studio_card(tile_width))
            .key("new")
            .justify_center()
            .label("New Studio")
            .focusable(true)
            .child(title("+", 17., 550., TEXT))
            .child(title("New Studio", 16., 600., TEXT))
            .on_press(|s: &mut Studio| {
                s.settings.reference = uuid::Uuid::new_v4().to_string();
                s.page = Page::Starters;
                s.naming = false;
                s.starter = Some(Starter::Classic);
            }),
    );
    let mut iter = tiles.into_iter();
    while iter.len() > 0 {
        let mut line = row().w_full().gap(14.);
        for card in iter.by_ref().take(cols) {
            line = line.child(card);
        }
        page = page.child(line);
    }
    page.scroll(Default::default())
}

#[derive(Clone, Copy, PartialEq)]
enum CardMode { Actions, Rename, Stop, Delete }

pub(super) struct Manage {
    path: PathBuf,
    main: bool,
    remote: Option<(String, uuid::Uuid)>,
    edit: TextEdit,
    mode: CardMode,
    submitted: bool,
}

impl Manage {
    fn name_error(&self) -> Option<&'static str> {
        if self.mode != CardMode::Rename { return None; }
        match self.edit.text.trim().chars().count() {
            0 => Some("Name required"),
            1..=80 => None,
            _ => Some("80 characters max"),
        }
    }

    fn belongs_to(&self, s: &Studio) -> bool {
        match (&self.remote, &s.settings.account) {
            (Some((brand, id)), Some(account)) => account.login.brand == *brand && account.rooms.iter().any(|entry| entry.id == *id),
            (None, None) => s.rooms.iter().any(|entry| entry.path == self.path),
            _ => false,
        }
    }

    fn can_manage(&self, s: &Studio) -> bool {
        self.belongs_to(s) && self.remote.as_ref().is_none_or(|(_, id)| s.settings.account.as_ref()
            .and_then(|a| a.rooms.iter().find(|r| r.id == *id)).is_some_and(|r| r.can_manage != Some(false)))
    }
}

fn choose(s: &mut Studio, mode: CardMode) {
    if let Some(menu) = &mut s.card_menu { menu.mode = mode; }
}

fn manage_controls(s: &Studio, menu: &Manage, active: bool) -> El {
    let actions = row().w_full().items_center().gap(6.);
    let (prompt, commit) = match menu.mode {
        CardMode::Actions => {
            let mut actions = actions;
            let can_manage = menu.can_manage(s);
            if can_manage {
                actions = actions.child(button("rename-studio", "Rename", false, |s| choose(s, CardMode::Rename)));
            }
            if active {
                actions = actions.child(button("stop-studio", "Stop studio", false, |s| choose(s, CardMode::Stop)));
            } else if !menu.main && can_manage {
                actions = actions.child(button("delete-studio", "Delete", false, |s| choose(s, CardMode::Delete)));
            }
            return actions;
        }
        CardMode::Rename => (
            field("studio-new-name", &menu.edit, |s| &mut s.card_menu.as_mut().unwrap().edit)
                .label("Studio name").h(27.).on_submit(|s: &mut Studio, _| apply_card(s)),
            button("save-studio-name", "Save", true, apply_card),
        ),
        CardMode::Stop => (title("Stop this studio?", 13., 500., TEXT),
            button("confirm-stop-studio", "Stop studio", true, apply_card)),
        CardMode::Delete => {
            let busy = s.settings.busy();
            let status = if menu.submitted && busy { "Deleting studio…" }
                else if menu.submitted && !s.settings.auth_error.is_empty() { &s.settings.auth_error }
                else { "Delete this studio?" };
            (title(status, 12., 500., TEXT).wrap().max_lines(2).help(status),
             button("confirm-delete-studio", if menu.submitted && !busy { "Retry delete" } else { "Delete" },
                    true, apply_card).disabled(busy))
        },
    };
    let cancel = button("cancel-studio-action", "Cancel", false, |s| s.card_menu = None);
    let hint = menu.name_error();
    let mut footer = actions.child(cancel).child(commit.disabled(hint.is_some()));
    if let Some(hint) = hint {
        footer = footer.child(title(hint, 11., 500., MUTED).help_when_truncated(hint));
    }
    col().w_full().gap(5.).child(prompt).child(footer)
}

fn apply_card(s: &mut Studio) {
    let Some(menu) = s.card_menu.as_ref() else { return };
    if !menu.belongs_to(s) || s.settings.busy() { return; }
    let active = s.live.as_ref().is_some_and(|l| l.handle.root == menu.path);
    if menu.mode == CardMode::Stop {
        if active { s.close_room(); }
        s.card_menu = None;
        return;
    }
    if !menu.can_manage(s) { return; }
    let name = menu.edit.text.trim().to_string();
    if menu.name_error().is_some() { return; }
    if menu.mode == CardMode::Delete && (menu.main || active) { return; }
    if let (Some((_, id)), Some(account)) = (&menu.remote, &s.settings.account) {
        use crate::boomin_account::Action;
        let op = match menu.mode {
            CardMode::Rename => Action::RenameStudio(account.login.clone(), *id, name),
            CardMode::Delete => Action::DeleteStudio(account.login.clone(), *id),
            _ => return,
        };
        let deleting = menu.mode == CardMode::Delete;
        s.settings.dispatch(s.base.clone(), op);
        if deleting {
            if let Some(menu) = &mut s.card_menu { menu.submitted = true; }
            return;
        }
    } else if active && menu.mode == CardMode::Rename {
        s.send(crate::engine::RoomCommand::RenameStudio { title: name });
    } else {
        let result = (|| -> Result<()> {
            ensure!(menu.path.join("room.json").is_file(), "Studio is unavailable");
            let _lock = crate::ipc::lock_studio(&menu.path)?;
            match menu.mode {
                CardMode::Rename => {
                    let mut project: crate::model::RoomProject = serde_json::from_slice(&fs::read(menu.path.join("room.json"))?)?;
                    project.production.title = name;
                    crate::engine::persist(&menu.path, &project)?;
                }
                CardMode::Delete => {
                    ensure!(menu.path.parent() == Some(s.base.join("rooms").as_path()), "Select a local studio");
                    let archive = s.base.join("archived-studios");
                    fs::create_dir_all(&archive)?;
                    fs::rename(&menu.path, archive.join(uuid::Uuid::new_v4().to_string()))?;
                }
                _ => return Ok(()),
            }
            Ok(())
        })();
        if let Err(e) = result { s.error = e.to_string(); return; }
        match catalog(&s.base) {
            Ok(rooms) => s.rooms = rooms,
            Err(e) => s.error = e.to_string(),
        }
    }
    s.card_menu = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_card_delete_can_cancel_then_confirm() {
        let root = tempfile::tempdir().unwrap();
        let room = create_room(root.path(), "Disposable studio", None).unwrap();
        let mut studio = Studio::new(root.path().into());
        studio.rooms = catalog(root.path()).unwrap();
        let mut ui = rune::Runtime::new(studio, |s, _| studios(s, 1000.), (1000., 600.), rune::Env::default());
        ui.frame(0.);
        let click = |ui: &mut rune::Runtime<Studio>, key: &str| {
            ui.settle_all();
            let (x, y) = ui.find(key).unwrap_or_else(|| panic!("Missing {key}"));
            ui.pointer_down(x, y);
            ui.pointer_up(x, y);
            ui.frame(0.05);
        };
        click(&mut ui, "manage-studio-1");
        click(&mut ui, "delete-studio");
        click(&mut ui, "cancel-studio-action");
        assert!(room.join("room.json").is_file());
        click(&mut ui, "manage-studio-1");
        click(&mut ui, "delete-studio");
        click(&mut ui, "confirm-delete-studio");
        assert!(!room.exists());
        assert_eq!(catalog(root.path()).unwrap().len(), 1);
        assert!(ui.find("room-1").is_none());
    }
}

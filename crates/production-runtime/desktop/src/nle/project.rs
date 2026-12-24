use super::*;
use anyhow::ensure;
use serde::{Deserialize, Serialize};

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct View {
    position: u64,
    selected: Option<String>,
    title: Option<String>,
    zoom: f64,
    first: f64,
    y: f32,
    tracks: [i32; 2],
    expanded: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    instruments: Option<bool>,
    audio: bool,
    free: bool,
    no_strip: bool,
    portrait: bool,
}
struct Tab {
    edit: Edit,
    view: View,
    history: VecDeque<Document>,
    future: Vec<Document>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: String,
    closed: bool,
    view: View,
    #[serde(skip_serializing_if = "Option::is_none")]
    edit: Option<Edit>,
}
pub(super) const VERSION: &str = "producer.project/2";
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Meta {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    instruments: instruments::Scores,
    id: String,
    name: String,
    active: String,
    tabs: Vec<Entry>,
    #[serde(default)]
    favorites: std::collections::BTreeSet<String>,
    #[serde(default)]
    quality: String,
    #[serde(default)]
    exact_scrub: bool,
}
pub(super) type Loaded = (Edit, Paths, Option<Meta>);
fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}
impl Meta {
    pub(super) fn validate(&self, edit: &Edit) -> Result<()> {
        ensure!(
            uuid::Uuid::parse_str(&self.id).is_ok()
                && self.name.len() <= 512
                && self.tabs.len() <= 64
                && self.favorites.len() <= 4096,
            "Invalid project"
        );
        for (id, part) in &self.instruments {
            ensure!(edit.assets.get(id).is_some_and(|a| a.audio && !a.video), "Missing instrument audio");
            part.validate()?;
        }
        let mut ids = std::collections::BTreeSet::new();
        for t in &self.tabs {
            ensure!(
                uuid::Uuid::parse_str(&t.id).is_ok()
                    && ids.insert(&t.id)
                    && t.edit.is_none() == (t.id == self.active)
                    && (!t.closed || t.id != self.active),
                "Invalid timeline tab"
            );
            if let Some(e) = &t.edit {
                ensure!(
                    e.assets.is_empty() && e.fps == edit.fps,
                    "Invalid shared catalog"
                );
                let mut e = e.clone();
                e.assets.clone_from(&edit.assets);
                e.validate().map_err(anyhow::Error::msg)?;
            }
        }
        ensure!(ids.contains(&self.active), "Missing active timeline");
        Ok(())
    }
}
pub(super) struct Project {
    id: String,
    name: String,
    active: String,
    order: Vec<String>,
    hidden: Vec<String>,
    inactive: BTreeMap<String, Tab>,
    deleted: Option<(usize, String, Tab)>,
    pub(super) source: Option<Arc<Edit>>,
    before_source: u64,
    pub(super) marks: BTreeMap<String, (u64, u64)>,
    favorites: std::collections::BTreeSet<String>,
}
impl Default for Project {
    fn default() -> Self {
        let active = id();
        Self {
            id: id(),
            name: String::new(),
            order: vec![active.clone()],
            active,
            hidden: vec![],
            inactive: Default::default(),
            deleted: None,
            source: None,
            before_source: 0,
            marks: Default::default(),
            favorites: Default::default(),
        }
    }
}
impl Session {
    pub fn source_preview(&self) -> bool {
        self.project.source.is_some()
    }
    pub fn source_id(&self) -> Option<&str> {
        Some(&self.project.source.as_ref()?.clips.first()?.asset)
    }
    pub fn end_source(&mut self) {
        if self.project.source.take().is_some() {
            self.position = self.project.before_source;
            self.refresh();
        }
    }
    pub fn marked_range(&self, id: &str) -> (u64, u64) {
        self.project
            .marks
            .get(id)
            .copied()
            .unwrap_or((0, self.edit.assets.get(id).map_or(0, |a| a.frames)))
    }
    pub fn mark(&mut self, start: bool) {
        let Some(id) = self.source_id().map(str::to_owned) else {
            return;
        };
        let (at, dur) = self.marked_range(&id);
        let pos = self
            .position
            .min(self.edit.assets[&id].frames.saturating_sub(1));
        self.project.marks.insert(
            id,
            if start {
                (pos, (at + dur).saturating_sub(pos).max(1))
            } else {
                (at.min(pos), pos + 1 - at.min(pos))
            },
        );
    }
    pub fn audition(&mut self, id: &str) {
        if self.review.is_some() {
            return;
        }
        let Some(a) = self.edit.assets.get(id) else {
            return;
        };
        let source = Edit {
            fps: self.edit.fps,
            assets: BTreeMap::from([(id.to_owned(), a.clone())]),
            ..Default::default()
        };
        match source.apply(
            0,
            &[Op::Insert {
                id: "audition".into(),
                asset: id.to_owned(),
                start: 0,
                source_in: 0,
                duration: a.frames,
                lane: if a.video { 1 } else { -1 },
            }],
        ) {
            Ok(e) => {
                self.end_source();
                self.project.before_source = self.position;
                self.project.source = Some(Arc::new(e));
                self.selected = None;
                self.ui.clear_titles();
                self.adjustment = None;
                self.seek(self.marked_range(id).0);
            }
            Err(err) => self.status = err,
        }
    }
    pub fn favorite(&self, name: &str) -> bool {
        self.project.favorites.contains(name)
    }
    pub fn star(&mut self, name: &str) {
        if !self.project.favorites.remove(name) {
            self.project.favorites.insert(name.to_string());
        }
        self.persist();
    }
    pub fn timeline_id(&self) -> &str {
        &self.project.active
    }
    pub fn project_id(&self) -> &str {
        &self.project.id
    }
    pub fn project_name(&self) -> &str {
        if self.project.name.is_empty() {
            &self.edit.name
        } else {
            &self.project.name
        }
    }
    fn view_state(&self) -> View {
        let u = &self.ui;
        View {
            position: if self.source_preview() {
                self.project.before_source
            } else if self.review.is_some() {
                self.saved_position
            } else {
                self.position
            },
            selected: self.selected.clone(),
            title: self.ui.selected_title_id().map(str::to_owned),
            zoom: u.zoom,
            first: u.first,
            y: u.track_y,
            tracks: [u.video_tracks, u.audio_tracks],
            expanded: u.expanded_lanes,
            instruments: u.instruments.then_some(true),
            audio: u.expand_audio,
            free: u.free,
            no_strip: u.no_strip,
            portrait: u.portrait,
        }
    }
    fn show_view(&mut self, v: View) {
        self.position = v.position.min(self.edit.duration());
        self.selected = v
            .selected
            .filter(|id| self.edit.clips.iter().any(|c| &c.id == id));
        self.ui.reset_for_tab();
        let u = &mut self.ui;
        u.instruments = v.instruments.unwrap_or(false);
        u.zoom = v.zoom.clamp(0., 1e6);
        u.first = v.first.clamp(0., self.edit.duration() as f64);
        u.track_y = v.y.clamp(0., 1e5);
        u.video_tracks = v.tracks[0].clamp(0, 8);
        u.audio_tracks = v.tracks[1].clamp(0, 8);
        u.expand_audio = v.audio;
        u.expanded_lanes = v.expanded;
        u.free = v.free;
        u.no_strip = v.no_strip;
        u.portrait = v.portrait;
        if self.selected.is_none() {
            if let Some(t) = self
                .edit
                .titles
                .iter()
                .find(|t| Some(&t.id) == v.title.as_ref())
            {
                u.restore_title(t);
            }
        }
    }
    pub(super) fn metadata(&self) -> Meta {
        let p = &self.project;
        Meta {
            instruments: self.music.catalog(&self.edit),
            id: p.id.clone(),
            name: self.project_name().into(),
            active: p.active.clone(),
            quality: self.preview_quality().into(),
            exact_scrub: !self.fast_scrub(),
            favorites: p.favorites.clone(),
            tabs: p
                .order
                .iter()
                .map(|k| {
                    let t = p.inactive.get(k);
                    Entry {
                        id: k.clone(),
                        closed: p.hidden.contains(k),
                        view: t.map_or_else(|| self.view_state(), |t| t.view.clone()),
                        edit: t.map(|t| t.edit.clone()),
                    }
                })
                .collect(),
        }
    }
    pub(super) fn set_project(&mut self, meta: Option<Meta>) {
        self.capture.stop_auto_add();
        self.music = Default::default();
        self.project = Project::default();
        self.history.clear();
        self.future.clear();
        self.position = 0;
        self.selected = None;
        self.ui = Ui::default();
        self.project.name = self.edit.name.clone();
        if let Some(m) = meta {
            self.set_preview_quality(&m.quality);
            self.set_fast_scrub(!m.exact_scrub);
            self.project.id = m.id;
            self.project.name = m.name;
            self.project.active = m.active;
            self.project.order.clear();
            self.music.scores = m.instruments;
            self.project.favorites = m.favorites;
            for t in m.tabs {
                if t.closed {
                    self.project.hidden.push(t.id.clone());
                }
                self.project.order.push(t.id.clone());
                if let Some(edit) = t.edit {
                    self.project.inactive.insert(
                        t.id,
                        Tab {
                            edit,
                            view: t.view,
                            history: Default::default(),
                            future: vec![],
                        },
                    );
                } else {
                    self.show_view(t.view);
                }
            }
        }
    }
    // Serial zero reconciles a reopened studio, including a crash between
    // autosave and Set adoption. Preview/scrub drafts never trigger a save.
    pub(super) fn sync_motion(&mut self, handle: &Handle, snapshot: &Snapshot) {
        let Some(link) = snapshot.project.motion_link.as_ref() else { return };
        if self.motion_sync_serial == Some(self.saved)
            || self.read_only || self.failed_save || self.saved != self.save_serial.load(Ordering::Acquire)
            || snapshot.recording || snapshot.take.busy() || snapshot.edit_on_output
            || link.project != self.project_id()
        {
            return;
        }
        let Ok(media) = handle.media.try_lock() else { return };
        if media.as_ref().is_some_and(|m| !m.broadcast.try_view().is_some_and(|(v, _)| !v.active)) {
            return;
        }
        drop(media);
        let Some(edit) = self.motion_source(link) else { return };
        let command = crate::engine::RoomCommand::SyncMotion { link: link.clone(), edit };
        if handle.send(command).is_ok() {
            self.motion_sync_serial = Some(self.saved);
        }
    }

    fn motion_source(&self, link: &crate::authored_set::motion::Link) -> Option<Arc<Edit>> {
        if link.project != self.project_id() {
            return None;
        }
        if link.tab == self.timeline_id() {
            return Some(self.edit.clone());
        }
        let tab = &self.project.inactive.get(&link.tab)?.edit;
        // A linked stage can end with a media-only gap. Keep the same edit
        // duration after switching tabs as while its timeline is active.
        Some(Arc::new(tab.clone()))
    }

    pub(super) fn next_open_edit(&self) -> Option<&Edit> {
        let p = &self.project;
        let index = p.order.iter().position(|k| k == &p.active)?;
        p.order[index + 1..].iter().chain(&p.order[..index])
            .filter(|k| !p.hidden.contains(k))
            .find_map(|k| p.inactive.get(k).map(|t| &t.edit))
    }

    pub(crate) fn run_for_tab(&self, key: &str) -> Option<&producer_production_contract::editorial::ShowRun> {
        if key == self.timeline_id() {
            self.edit.show_run.as_ref()
        } else {
            self.project.inactive.get(key)?.edit.show_run.as_ref()
        }
    }

    pub fn tabs(&self) -> Vec<(&str, &str, bool)> {
        let p = &self.project;
        p.order
            .iter()
            .map(|k| {
                let edit = p.inactive.get(k).map_or(self.edit.as_ref(), |t| &t.edit);
                (k.as_str(), edit.name.as_str(), p.hidden.contains(k))
            })
            .collect()
    }
    pub fn switch_tab(&mut self, key: &str) {
        let Some(mut next) = self.project.inactive.remove(key) else {
            return;
        };
        self.capture.stop_auto_add();
        self.end_source();
        self.review(None);
        self.project.hidden.retain(|x| x != key);
        next.edit.assets.clone_from(&self.edit.assets);
        next.edit.revision = self.edit.revision + 1;
        let mut prev = (*self.edit).clone();
        prev.assets.clear();
        let view = self.view_state();
        let old = std::mem::replace(&mut self.project.active, key.to_owned());
        self.project.inactive.insert(
            old,
            Tab {
                edit: prev,
                view,
                history: std::mem::replace(&mut self.history, next.history),
                future: std::mem::replace(&mut self.future, next.future),
            },
        );
        self.edit = Arc::new(next.edit);
        self.show_view(next.view);
        self.status.clear();
        self.focus_timeline();
        self.changed();
    }
    pub fn add_tab(&mut self, duplicate: bool) {
        if self.project.order.len() >= 64 {
            self.status = "Project limit of 64 timelines reached".into();
            return;
        }
        if self.project.name.is_empty() {
            self.project.name = self.edit.name.clone();
        }
        let mut e = if duplicate {
            (*self.edit).clone()
        } else {
            Edit {
                fps: self.edit.fps,
                ..Default::default()
            }
        };
        e.assets.clear();
        e.name = if duplicate {
            format!("{} copy", e.name.chars().take(54).collect::<String>())
        } else {
            format!("Timeline {}", self.project.order.len() + 1)
        };
        let k = id();
        self.project.order.push(k.clone());
        self.project.inactive.insert(
            k.clone(),
            Tab {
                edit: e,
                view: if duplicate {
                    self.view_state()
                } else {
                    View::default()
                },
                history: Default::default(),
                future: vec![],
            },
        );
        self.switch_tab(&k);
    }
    pub fn move_tab(&mut self, right: bool) {
        let p = &mut self.project;
        if let Some(i) = p.order.iter().position(|k| k == &p.active) {
            let j = if right {
                (i + 1).min(p.order.len() - 1)
            } else {
                i.saturating_sub(1)
            };
            p.order.swap(i, j);
            self.persist();
        }
    }
    pub fn close_tab(&mut self, remove: bool) {
        let key = self.project.active.clone();
        let Some(next) = self
            .project
            .order
            .iter()
            .find(|k| **k != key && !self.project.hidden.contains(k))
            .cloned()
        else {
            self.status = "Keep one open timeline".into();
            return;
        };
        self.switch_tab(&next);
        if remove {
            let i = self.project.order.iter().position(|k| k == &key).unwrap();
            self.project.order.remove(i);
            if let Some(tab) = self.project.inactive.remove(&key) {
                self.project.deleted = Some((i, key, tab));
            }
        } else {
            self.project.hidden.push(key);
        }
        // A show may have been the only populated tab. Its empty replacement
        // has no frame for the main monitor to display.
        if self.edit.duration() == 0 {
            self.select_program();
        }
        self.persist();
    }
    pub fn can_restore_tab(&self) -> bool {
        self.project.deleted.is_some() && self.project.order.len() < 64
    }
    pub fn restore_tab(&mut self) {
        if !self.can_restore_tab() {
            return;
        }
        if let Some((i, k, t)) = self.project.deleted.take() {
            self.project
                .order
                .insert(i.min(self.project.order.len()), k.clone());
            self.project.inactive.insert(k.clone(), t);
            self.switch_tab(&k);
        }
    }
}
impl Session {
    pub fn save_view(&self) {
        self.persist()
    }
    pub fn save_state(&self) -> String {
        if self.read_only {
            return "Recovery · Save as…".into();
        }
        if self.saved < self.save_serial.load(Ordering::Acquire) {
            return "Saving…".into();
        }
        if self.failed_save {
            return "Save failed · Save as…".into();
        }
        if self.last_saved.is_some() {
            "Saved".into()
        } else {
            "Local draft".into()
        }
    }
    pub fn reveal(&self, key: Option<&str>) {
        let p = if let Some(id) = key {
            let Some(path) = self.paths.get(id) else {
                return;
            };
            path.clone()
        } else {
            self.root.join("Editorial/current.json")
        };
        if p.is_file() {
            #[cfg(target_os = "macos")]
            {
                let _ = std::process::Command::new("open").arg("-R").arg(p).spawn();
            }
            #[cfg(target_os = "windows")]
            {
                let _ = std::process::Command::new("explorer")
                    .arg("/select,")
                    .arg(p)
                    .spawn();
            }
        }
    }
    pub fn recent(&self) -> &[PathBuf] {
        &self.recent
    }
    pub(super) fn load_recent(&mut self) {
        let p = self.root.join("Editorial/recent.json");
        if p.symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() < 65536)
        {
            self.recent = std::fs::read(p)
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default();
            self.recent
                .retain(|p| p.is_absolute() && p.extension().is_some_and(|x| x == "produceredit"));
            self.recent.truncate(5);
        }
    }
    pub(super) fn remember_path(&mut self, p: PathBuf) {
        self.recent.retain(|x| *x != p);
        self.recent.insert(0, p);
        self.recent.truncate(5);
        let dir = self.root.join("Editorial");
        if !self.read_only && dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            if let Ok(file) = tempfile::NamedTempFile::new_in(&dir) {
                if serde_json::to_writer(&file, &self.recent).is_ok() {
                    let _ = file.persist(dir.join("recent.json"));
                }
            }
        }
    }
    pub fn online(&self, id: &str) -> bool {
        self.sizes.contains_key(id)
    }
    pub fn collection_bytes(&self) -> u64 {
        let mut seen = std::collections::BTreeSet::new();
        self.edit
            .assets
            .values()
            .filter(|a| seen.insert(&a.hash))
            .filter_map(|a| self.sizes.get(&a.id))
            .sum()
    }
}
impl Session {
    /// A project-scoped graphics shelf mustn't deep-copy media or transcripts
    /// just to list the reusable designs on another timeline.
    pub(crate) fn project_titles(&self) -> impl Iterator<Item = (&str, &producer_production_contract::editorial::Title)> {
        self.project.order.iter().flat_map(move |id| {
            let edit = self.project.inactive.get(id).map_or(self.edit.as_ref(), |tab| &tab.edit);
            edit.titles.iter().map(move |t| (id.as_str(), t))
        })
    }

    pub(crate) fn tab_copy(&self, key: &str) -> Option<Edit> {
        if key == self.timeline_id() {
            return Some((*self.edit).clone());
        }
        let mut edit = self.project.inactive.get(key)?.edit.clone();
        edit.assets.clone_from(&self.edit.assets);
        edit.revision = self.edit.revision;
        Some(edit)
    }
}
impl Session {
    pub(crate) fn timeline_position(&self) -> u64 {
        if self.source_preview() {
            self.project.before_source
        } else {
            self.position
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use producer_production_contract::editorial::{Grade, Title};
    fn loaded((edit, paths, meta): Loaded) -> Session {
        let mut n = Session::default();
        n.edit = Arc::new(edit);
        n.paths = Arc::new(paths);
        n.set_project(meta);
        n
    }
    #[test]
    fn linked_motion_follows_undo_redo_and_reopens_on_another_tab() -> Result<()> {
        let mut s = Session::default();
        let mut link = crate::authored_set::motion::Link {
            project: s.project_id().into(), tab: s.timeline_id().into(), set: "marks".into(),
        };
        let title = Title { id: "mark".into(), text: "Hello".into(), duration: 60, ..Title::default() };
        s.apply(vec![Op::Title { value: title.clone() }]);
        assert_eq!(s.motion_source(&link).unwrap().titles, [title.clone()]);
        s.undo();
        assert!(s.motion_source(&link).unwrap().titles.is_empty());
        s.redo();
        s.add_tab(false);
        assert!(s.edit.titles.is_empty());
        let dir = tempfile::tempdir()?;
        storage::save_project(dir.path(), &s.edit, &s.paths, Some(s.metadata()))?;
        let reopened = loaded(storage::load_project(dir.path())?.unwrap());
        assert_eq!(reopened.motion_source(&link).unwrap().titles, [title]);
        link.project = id();
        assert!(reopened.motion_source(&link).is_none());
        Ok(())
    }

    #[test]
    fn lookahead_skips_closed_tabs_and_wraps_without_returning_self() {
        let mut s = Session::default();
        assert!(s.next_open_edit().is_none());
        let first = s.timeline_id().to_owned();
        s.add_tab(false);
        let second = s.timeline_id().to_owned();
        assert!(s.next_open_edit().is_some());
        s.project.hidden.push(first.clone());
        assert!(s.next_open_edit().is_none());
        assert_eq!(s.timeline_id(),second);
    }
    #[test]
    fn independent_history_tabs_migrate_reopen_and_recover() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let original = Edit {
            name: "Master".into(),
            ..Edit::default()
        };
        storage::save(root, &original, &Paths::default())?;
        let mut n = loaded(storage::load_project(root)?.unwrap());
        n.apply(vec![Op::Title {
            value: Title {
                id: "test".into(),
                text: "Hello".into(),
                duration: 60,
                ..Default::default()
            },
        }]);
        n.position = 24;
        n.ui.zoom = 2.;
        n.ui.first = 12.;
        n.ui.expand_audio = true;
        let master = n.timeline_id().to_owned();
        n.add_tab(true);
        let duplicate = n.timeline_id().to_owned();
        assert_ne!(master, duplicate);
        n.apply(vec![Op::Rename {
            name: "Short".into(),
        }]);
        n.position = 14;
        n.ui.zoom = 3.;
        n.switch_tab(&master);
        assert_eq!((n.position, n.ui.zoom, n.ui.first), (24, 2., 12.));
        let rev = n.edit.revision;
        n.undo();
        assert!(n.edit.titles.is_empty());
        n.redo();
        assert_eq!(n.edit.titles.len(), 1);
        n.switch_tab(&duplicate);
        assert!(n.edit.revision > rev);
        assert_eq!(n.position, 14);
        n.undo();
        assert_eq!(n.edit.name, "Master copy");
        n.redo();
        assert_eq!(n.edit.name, "Short");
        n.move_tab(false);
        n.close_tab(true);
        assert_eq!(n.tabs().len(), 1);
        n.restore_tab();
        assert_eq!(n.tabs()[0].0, duplicate);
        n.close_tab(false);
        n.set_preview_quality("1080p");
        n.set_fast_scrub(false);
        storage::save_project(root, &n.edit, &n.paths, Some(n.metadata()))?;
        let old: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join("Editorial/previous.json"))?)?;
        assert_eq!(
            old["version"],
            producer_production_contract::editorial::VERSION
        );
        let mut other = loaded(storage::load_project(root)?.unwrap());
        assert_eq!(other.project_id(), n.project_id());
        assert_eq!(other.timeline_id(), master);
        assert_eq!(other.preview_quality(), "1080p");
        assert!(!other.fast_scrub());
        assert!(other.tabs()[0].2);
        other.switch_tab(&duplicate);
        assert_eq!(other.edit.name, "Short");
        assert_eq!(other.ui.zoom, 3.);
        let portable = root.join("copy.produceredit");
        package::collect_project(&other.edit, &other.paths, &portable, Some(other.metadata()))?;
        let archived = loaded(package::load_project(&portable)?);
        assert_eq!(archived.tabs(), other.tabs());
        let mut invalid = other.metadata();
        invalid.tabs[1].id = invalid.tabs[0].id.clone();
        assert!(storage::save_project(root, &other.edit, &other.paths, Some(invalid)).is_err());
        assert_eq!(
            loaded(storage::load_project(root)?.unwrap()).timeline_id(),
            master
        );
        Ok(())
    }

    // Replay the Assistant tools in process. No provider, app, device or live
    // session is attached. The only persisted project is in a fresh tempdir.
    #[test]
    #[ignore = "requires PRODUCER_MONITOR_FIXTURE with six shots and LIVE_TEST_FFMPEG"]
    fn local_assistant_six_shot_review() -> Result<()> {
        use crate::assistant::timeline::{Scope, Snapshot};
        use serde_json::json;

        let src = PathBuf::from(std::env::var_os("PRODUCER_MONITOR_FIXTURE").unwrap());
        let mut session = loaded(storage::load_project(&src)?.unwrap());
        let original = session.edit.clone();
        assert_eq!((original.clips.len(), original.duration()), (6, 450));
        let master = session.timeline_id().to_owned();
        let previous_tabs = session.tabs().len();
        let c = &original.clips[2];
        let tail = &original.clips[5];
        session.position = c.start + 15;
        session.selected = Some(c.id.clone());
        let scope = Scope::new(&session, Some(review::Approval::capture(&session)));
        let snap = Snapshot {
            edit: original.clone(),
            playhead: session.position,
            selected: session.selected.clone(),
        };
        let mut request = json!({
            "projectId":session.project_id(),"timelineId":master,
            "expected":original.revision,"operations":[]
        });
        let mut before = vec![];
        let info = scope.preview(&snap, request.clone(), &mut before, || true)?;
        assert_eq!(info["imageCount"], 6, "{}", info["frameStatus"]);
        request["destination"] = json!("duplicate");
        request["operations"] = json!([
            {"op":"rename","name":"Road highlights"},
            {"op":"trim","id":tail.id,"start":tail.start,"sourceIn":tail.source_in,"duration":tail.duration-15},
            {"op":"move","id":c.id,"start":c.start,"lane":2},
            {"op":"transform","id":c.id,"value":{
                "effects":[{"kind":"warm","amount":0.25}],
                "keys":[{"property":"scale","at":c.source_in,"value":1.0,"easing":"ease"},
                        {"property":"scale","at":c.source_in+30,"value":1.15}]
            }},
            {"op":"title","value":{"id":"trip-graphic","kind":"title","text":"On the road",
                "start":c.start,"duration":60,"x":0.5,"y":0.74,"background":true}},
            {"op":"title","value":{"id":"trip-caption","kind":"caption","text":"Road test",
                "start":c.start+10,"duration":35,"x":0.5,"y":0.88}}
        ]);
        let mut after = vec![];
        let info = scope.preview(&snap, request.clone(), &mut after, || true)?;
        assert_eq!(info["imageCount"], 6, "{}", info["frameStatus"]);
        for i in 0..6 {
            let index = 2 * i + 1;
            assert!(
                before[index]["image_url"].as_str() != after[index]["image_url"].as_str(),
                "preview image {i} never changed"
            );
        }
        let mut draft = scope.submit(&snap, request)?.timeline.unwrap();
        assert!(draft.prepare_review(&session));
        assert_eq!(session.timeline_id(), master);
        assert_eq!(session.edit, original);
        let mut expected = original
            .apply(original.revision, &draft.batch.operations)
            .map_err(anyhow::Error::msg)?;
        assert!(draft.commit(&mut session));
        assert!(!draft.commit(&mut session), "stale approval was reused");
        assert_eq!(session.tabs().len(), previous_tabs + 1);
        assert_ne!(session.timeline_id(), master);
        assert_eq!(session.edit.duration(), 435);
        expected.revision = session.edit.revision;
        assert_eq!(*session.edit, expected);
        session.undo();
        assert_eq!(session.edit.clips, original.clips);
        assert_eq!(session.edit.titles, original.titles);
        session.redo();
        let dest = tempfile::tempdir()?;
        storage::save_project(
            dest.path(),
            &session.edit,
            &session.paths,
            Some(session.metadata()),
        )?;
        let mut restored = loaded(storage::load_project(dest.path())?.unwrap());
        expected.revision = restored.edit.revision;
        assert_eq!(*restored.edit, expected);
        restored.switch_tab(&master);
        assert_eq!(restored.edit.clips, original.clips);
        assert_eq!(restored.edit.titles, original.titles);
        assert!(restored.private() && !restored.preparing_output());
        Ok(())
    }

    #[test]
    #[ignore = "requires a six-shot private copy supplied as PRODUCER_MONITOR_FIXTURE"]
    fn road_trip_project_round_trip() -> Result<()> {
        let src = PathBuf::from(std::env::var_os("PRODUCER_MONITOR_FIXTURE").unwrap());
        let mut n = loaded(storage::load_project(&src)?.unwrap());
        let original = n.edit.clone();
        assert_eq!((original.clips.len(), original.duration()), (6, 450));
        assert!(n.paths.values().all(|p| p.is_file()));
        let first = n.timeline_id().to_owned();
        n.position = 141;
        let asset = n.edit.clips[2].asset.clone();
        n.audition(&asset);
        assert!(n.source_preview());
        n.seek(10);
        n.mark(true);
        n.seek(39);
        n.mark(false);
        assert_eq!(n.marked_range(&asset), (10, 30));
        n.end_source();
        assert_eq!(n.position, 141);
        n.add_tab(true);
        let new_id = n.timeline_id().to_owned();
        let c = &original.clips[2];
        n.apply(vec![
            Op::Rename {
                name: "Social cut".into(),
            },
            Op::Move {
                id: c.id.clone(),
                start: c.start,
                lane: 2,
            },
            Op::Grade {
                id: c.id.clone(),
                value: Grade {
                    exposure: 0.2,
                    ..c.grade.clone()
                },
            },
            Op::Title {
                value: Title {
                    id: "road-lower-third".into(),
                    text: "On the road".into(),
                    start: c.start,
                    duration: 60,
                    x: 0.5,
                    y: 0.8,
                    ..Default::default()
                },
            },
        ]);
        assert_eq!(n.edit.name, "Social cut", "{}", n.status);
        assert_eq!(n.edit.clips.iter().find(|x| x.id == c.id).unwrap().lane, 2);
        n.undo();
        assert!(n.edit.titles.is_empty());
        n.redo();
        assert_eq!(n.edit.titles.len(), 1);
        assert!(n.private() && !n.preparing_output());
        n.selected = Some(c.id.clone());
        let dest = tempfile::tempdir()?;
        storage::save_project(dest.path(), &n.edit, &n.paths, Some(n.metadata()))?;
        let mut m = loaded(storage::load_project(dest.path())?.unwrap());
        assert_eq!(m.timeline_id(), new_id);
        assert_eq!(m.selected.as_ref(), Some(&c.id));
        assert_eq!(m.edit, n.edit);
        m.switch_tab(&first);
        let mut expected = (*original).clone();
        expected.revision = m.edit.revision;
        assert_eq!(m.edit.as_ref(), &expected);
        assert_eq!(m.paths, n.paths);
        Ok(())
    }
}

//! The library owns discovery and local receipts. Only the engine installs a
//! design into a room, through the same revision check used by authoring.
use super::*;
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

// The three shelves use the same native package format as the CLI. Keep
// previews independent of the old starter poster names (notably "classic").
pub(super) struct Template {
    pub id: &'static str,
    pub title: &'static str,
    pub use_case: &'static str,
    pub show: Option<&'static str>,
}
pub(super) const FLAT: &[Template] = &[
    Template { id:"classic", title:"Classic", use_case:"Camera · Titles and headlines", show:Some("The Daily Brief") },
    Template { id:"screen", title:"Screen Studio", use_case:"Tutorial · Screen and presenter", show:Some("Show Me How") },
    Template { id:"dialogue", title:"Dialogue", use_case:"Interview · Guest and host", show:Some("The Hot Seat") },
];
pub(super) const SPATIAL: &[Template] = &[
    Template { id:"mercer", title:"Mercer Studio", use_case:"Conversation · New York loft", show:Some("After Hours") },
    Template { id:"gallery", title:"The Gallery", use_case:"Exhibition · Product showcase", show:Some("The Reveal") },
    Template { id:"kitchen", title:"Test Kitchen", use_case:"Cooking · Counter and overhead", show:Some("Mise en Place") },
];
pub(super) const MOTION: &[Template] = &[
    Template { id:"kinetic", title:"Kinetic", use_case:"Motion · Kinetic", show:None },
    Template { id:"orchard", title:"Orchard", use_case:"Motion · Orchard", show:None },
    Template { id:"headline", title:"Headline", use_case:"Motion · Headline", show:None },
];
pub(super) fn templates() -> impl Iterator<Item=&'static Template> {
    FLAT.iter().chain(SPATIAL).chain(MOTION)
}

pub(super) fn root() -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("PRODUCER_DEV_EDITION") {
        let dir = PathBuf::from(path);
        if dir.is_absolute() && dir.is_dir() { return Some(dir) }
    }
    let exe = std::env::current_exe().ok()?;
    let path = exe.parent()?.parent()?.join("Resources/Edition");
    path.is_dir().then_some(path)
}

impl Template {
    pub(super) fn destination(&self, project:&RoomProject) -> String {
        // Never replace a studio's own classic or headline with a namesake.
        if project.production.sets.contains_key(self.id)
            && !(project.authored_designs.contains_key(self.id)
                && project.entry_show_for_set(self.id).is_some()) {
            return format!("edition-{}",self.id);
        }
        self.id.to_string()
    }
}

pub(super) const MIX: Template = Template {
    id:"kleveland-live-mix", title:"Kleveland · Live Mix",
    use_case:"DJ · Reactive lights and editable track titles", show:None
};
const MIX_DESIGN: &str = include_str!("../../../starter-sets/essentials/kleveland-live-mix.json");
pub(super) const MIX_PREVIEW: &[u8] = include_bytes!("../../../starter-sets/essentials/kleveland-live-mix.jpg");

const SKY: &str = "3c6d8d6fff729639b0395e84790ed7f9576cb5b086e3b0b46d1e5cf5390c18c4";
const DJ: &str = "b934430ce920f8e87dbdc87547256ece643d8fb036d636aafaa049428d6678ed";
pub(super) fn port(digest: &str) -> Option<&'static str> {
    match digest {
        SKY => Some("atmosphere"),
        DJ => Some(MIX.id),
        _ => None,
    }
}
pub(super) fn downloads(base: &Path) -> std::collections::BTreeSet<String> {
    [SKY, DJ]
        .into_iter()
        .filter(|hash| base.join("SetDownloads").join(hash).is_file())
        .filter_map(port)
        .map(str::to_owned)
        .collect()
}
pub(super) fn download(s: &mut Studio, handle: String, slug: String, sha: String) {
    if !valid_segment(&handle)
        || !valid_segment(&slug)
        || sha.len() != 64
        || !sha.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return;
    }
    let path = s.base.join("SetDownloads");
    let (tx, rx) = mpsc::channel();
    s.set_library.download = Some(rx);
    s.set_library.notice = "Downloading and verifying…".into();
    std::thread::spawn(move || {
        let result = (|| -> Result<String> {
            let bytes = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let url = format!(
                        "{}/v1/connect/producer/{handle}/sets/{slug}/download",
                        crate::boomin::DEFAULT_BOOMIN_API_ROOT
                    );
                    let response = crate::boomin_account::http()?
                        .get(url)
                        .send()
                        .await?
                        .error_for_status()?;
                    read_bounded(response, 32 * 1024 * 1024).await
                })?;
            ensure!(
                format!("{:x}", Sha256::digest(&bytes)) == sha,
                "Publication changed. Browse again."
            );
            let id = port(&sha).context("No native version of this publication yet")?;
            fs::create_dir_all(&path)?;
            let mut file = tempfile::NamedTempFile::new_in(&path)?;
            std::io::Write::write_all(&mut file, &bytes)?;
            file.persist(path.join(sha))?;
            Ok(id.to_owned())
        })();
        let _ = tx.send(result);
    });
}
pub(super) fn add(s: &mut Studio, item:&'static Template, show:bool) {
    let Some(live) = &s.live else {return};
    if s.set_library.pending.is_some() {return;}
    let id=item.destination(&live.snapshot.project);
    if live.snapshot.project.production.sets.contains_key(&id) {
        if !live.snapshot.project.authored_designs.contains_key(&id) {
            s.set_library.notice="A set with that name already exists. Open another studio.".into();
            return;
        }
        select(s,&id,show);
        return;
    }
    let Some(source)=root().map(|dir|dir.join(item.id)) else {
        s.set_library.notice="This build does not include the studio collection.".into();
        return;
    };
    let revision=live.snapshot.revision;
    let project=live.snapshot.project.clone();
    let handle=live.handle.clone();
    let (tx,rx)=mpsc::channel();
    s.set_library.pending=Some((handle.root.clone(),id.clone(),show,rx));
    s.set_library.notice=format!("Adding {}…",item.title);
    std::thread::spawn(move || {
        let result=crate::authored_set::package::Edition::prepare(&handle.root,&source,project,item.id,id)
            .and_then(|candidate|handle.request(RoomCommand::AddLibrarySet{revision,candidate:std::sync::Arc::new(candidate)}));
        let _=tx.send(result.unwrap_or_else(|e|serde_json::json!({"ok":false,"error":format!("{e:#}")})));
    });
}

pub(super) fn prepare(s: &mut Studio, id:&str) {select(s,id,false)}

// The set card prepares a practical live shot without starting a rundown.
// The show button below it resumes the show's own last segment separately.
fn standalone_layout(project: &RoomProject, id: &str) -> SetLayoutPair {
    let fallback = || project.default_set_selection(id);
    if project.mounted_set.as_deref() == Some(id) {
        return fallback();
    }
    let key = id.strip_prefix("edition-").unwrap_or(id);
    let Some(set) = project.production.sets.get(id) else { return fallback() };
    let Some(show) = project.imported_show_entries.get(id)
        .and_then(|name| project.production.shows.get(name))
        .filter(|show| show.set == id && templates().any(|t| t.id == key))
    else { return fallback() };
    let shot = match key {
        "classic" => Some("full-camera"),
        "screen" => Some("walkthrough"),
        "dialogue" => Some("conversation"),
        _ => None,
    };
    if let Some(stem) = shot {
        let pair = SetLayoutPair {
            landscape: format!("{stem}-landscape"),
            vertical: format!("{stem}-vertical"),
        };
        if pair.exists_in(set) { return pair }
    }
    show.segments.first().map(|first| SetLayoutPair {
        landscape: first.landscape.clone(),
        vertical: first.vertical.clone(),
    }).filter(|pair| pair.exists_in(set)).unwrap_or_else(fallback)
}

pub(super) fn select(s: &mut Studio, id: &str, show: bool) {
    let Some(live) = &s.live else { return };
    let p = &live.snapshot.project;
    if !p.production.sets.contains_key(id) {
        if id!=MIX.id {
            s.set_library.notice="This set is unavailable in this studio.".into();
            return;
        }
        if s.set_library.pending.is_some() {return;}
        let result = (|| -> Result<_> {
            let candidate = crate::authored_set::prepare(p, serde_json::from_str(MIX_DESIGN)?)?;
            Ok(live.handle.submit(RoomCommand::ApplyAuthoredDesign {
                revision: live.snapshot.revision,
                candidate: std::sync::Arc::new(candidate),
            })?)
        })();
        match result {
            Ok(reply) => {
                s.set_library.pending = Some((live.handle.root.clone(), id.to_owned(), false, reply));
                s.set_library.notice = "Adding to this studio…".into();
            }
            Err(e) => s.set_library.notice = e.to_string(),
        }
        return;
    }
    let (pair,show_id)=if show {
        let Some((show_id,segment))=p.entry_show_for_set(id) else {
            s.set_library.notice="No matching show is installed.".into();
            return;
        };
        (SetLayoutPair {landscape:segment.landscape.clone(),vertical:segment.vertical.clone()},Some(show_id.to_string()))
    } else {(standalone_layout(p,id),None)};
    let selection = editor::ControllerSelection::new(
        p.active_scene.clone(),id.into(),pair,show_id,
    );
    if s.editor.is_some() {
        editor::close(s);
    }
    if s.editor.is_none() {
        s.set_selection = Some(selection);
        s.slot_picker = None;
        s.set_library.open = false;
        s.send(RoomCommand::Workspace {
            command: WorkspaceCommand::Activate {
                panel: PanelId::Controls,
            },
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shelf_contains_six_pairs_and_three_motion_sets() {
        assert_eq!(templates().count(),9);
        assert_eq!(templates().filter(|item|item.show.is_some()).count(),6);
        assert_eq!(templates().map(|item|item.id).collect::<BTreeSet<_>>().len(),9);
        for item in templates() {
            assert!(producer_production_contract::validate::valid_id(item.id));
            assert!(!matches!(item.id,"attention-is-currency"|"the-mint"|"frequency"|"after-hours"));
        }
    }
    #[test]
    #[ignore = "requires a packaged edition"]
    fn edition_standalone_cards_start_at_the_intended_live_shot() -> Result<()> {
        let path = root().context("Set PRODUCER_DEV_EDITION to the packaged collection")?;
        let dir = tempfile::tempdir()?;
        let mut studio = RoomProject::demo();
        for item in templates() {
            let id = item.destination(&studio);
            let candidate = crate::authored_set::package::Edition::prepare(
                dir.path(), &path.join(item.id), studio.clone(), item.id, id.clone(),
            )?;
            candidate.install(&mut studio)?;
            let pair = standalone_layout(&studio, &id);
            let (_, first) = studio.entry_show_for_set(&id).context("Missing show")?;
            let expected = match item.id {
                "classic" => "full-camera-landscape",
                "screen" => "walkthrough-landscape",
                "dialogue" => "conversation-landscape",
                _ => first.landscape.as_str(),
            };
            assert_eq!(pair.landscape, expected);
            assert!(pair.exists_in(&studio.production.sets[&id]));
        }
        Ok(())
    }
    #[test]
    fn existing_downloads_still_open_privately() {
        let mut p=RoomProject::demo();
        let before=(p.scene.clone(),p.mounted_set.clone());
        let plan=crate::authored_set::prepare(&p,serde_json::from_str(MIX_DESIGN).unwrap()).unwrap();
        assert_eq!(plan.id(),MIX.id);
        plan.install(&mut p).unwrap();
        assert_eq!((&p.scene,&p.mounted_set),(&before.0,&before.1));
        assert!(plan.install(&mut p).is_err());
    }
}

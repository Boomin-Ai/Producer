//! Discover saved sets without starting a second studio or changing the
//! active document. Switch studios only on the explicit "Open in…" action.
use super::*;

type Index = BTreeMap<PathBuf, Vec<String>>;

#[derive(Default)]
pub(super) struct OtherStudios {
    paths: Vec<PathBuf>,
    pending: Option<mpsc::Receiver<Index>>,
    sets: Index,
    pub(super) notice: String,
}

fn saved_sets(root: &std::path::Path) -> Option<Vec<String>> {
    #[derive(Deserialize)]
    struct Summary {
        production: Sets,
    }
    #[derive(Deserialize)]
    struct Sets {
        sets: BTreeMap<String, serde::de::IgnoredAny>,
    }
    let path = root.join("room.json");
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let data: Summary = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    Some(
        data.production
            .sets
            .into_keys()
            .filter(|id| id != "room-scene")
            .collect(),
    )
}

impl OtherStudios {
    pub(super) fn poll(&mut self) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.notice = "Couldn’t read other studios.".into()
            }
            Ok(sets) => self.sets = sets,
        }
        self.pending = None;
        true
    }
}

pub(in crate::rune_studio) fn refresh(s: &mut Studio) {
    let paths: Vec<_> = catalog::destinations(s)
        .into_iter()
        .filter(|d| !s.live.as_ref().is_some_and(|l| l.handle.root == d.path))
        .map(|d| d.path)
        .collect();
    let other = &mut s.set_library.other;
    if paths != other.paths {
        other.sets.clear();
    }
    other.paths = paths.clone();
    other.notice.clear();
    let (tx, rx) = mpsc::channel();
    other.pending = Some(rx);
    std::thread::spawn(move || {
        let _ = tx.send(
            paths
                .into_iter()
                .filter_map(|path| Some((path.clone(), saved_sets(&path)?)))
                .collect(),
        );
    });
}

fn switch(s: &mut Studio, path: &std::path::Path, id: &str) {
    if s.room_transition.is_some() {
        return;
    }
    if s.chat.busy() {
        s.set_library.other.notice = "Wait for the assistant to finish before switching studios.".into();
        return;
    }
    let Some(target) = catalog::destinations(s)
        .into_iter()
        .find(|room| room.path == path)
    else {
        s.set_library.other.notice = "That studio is no longer available.".into();
        return;
    };
    // Revalidate on activation. Never create a fresh room for a stale link.
    if !path.join("room.json").is_file() {
        s.set_library.other.notice = "The studio folder could not be found.".into();
        return;
    }
    target.open(s);
    if let Some(t) = &mut s.room_transition {
        s.set_library.open = false;
        t.preview_set = Some(id.to_owned());
    } else if let Some(reason) = s.switch_notice {
        s.set_library.other.notice = reason.into();
    }
}

pub(in crate::rune_studio) fn preview(s: &mut Studio, id: String) {
    let Some(live) = &s.live else { return };
    let project = &live.snapshot.project;
    if !project.production.sets.contains_key(&id) {
        s.error = "This set is no longer in the selected studio.".into();
        return;
    }
    let pair = project.default_set_selection(&id);
    editor::open_selection(s, id, pair);
}

pub(super) fn matches(label: &str, filter: &str) -> bool {
    label.to_lowercase().contains(filter)
        || label
            .split_whitespace()
            .filter_map(|word| word.chars().next())
            .collect::<String>()
            .to_lowercase()
            == filter
}

pub(super) fn links(s: &Studio, width: f32) -> Option<El> {
    let library = &s.set_library;
    let other = &library.other;
    let query = library.filter.text.trim().to_lowercase();
    let here = &s.live.as_ref()?.snapshot.project.production.sets;
    let mut links = row().gap(8.).flex_wrap().w_full();
    let mut any = false;
    // Intersect cached results with the current account every time, including
    // when sign-out or a workspace change overlaps a background read.
    for (index, room) in catalog::destinations(s).into_iter().enumerate() {
        let Some(ids) = other.sets.get(&room.path) else {
            continue;
        };
        for id in ids {
            if here.contains_key(id) {
                continue;
            }
            let label = crate::model::set_label(id);
            if !matches(&label, &query) && !room.name.to_lowercase().contains(&query) {
                continue;
            }
            let path = room.path.clone();
            let id = id.clone();
            let location = format!("Open in {} ↗", room.name);
            links = links.child(
                col()
                    .key(format!("other-studio-{index}-{id}"))
                    .role("button")
                    .focusable(true)
                    .label(format!("{label} · {location}"))
                    .w(width)
                    .padding(10.)
                    .gap(4.)
                    .radius(7.)
                    .fill(color(PANEL))
                    .hover_fill(color(SURFACE))
                    .child(title(&label, 14., 650., TEXT).help_when_truncated(label))
                    .child(title(&location, 12., 550., MINT).help_when_truncated(location))
                    .on_press(move |s: &mut Studio| switch(s, &path, &id)),
            );
            any = true;
        }
    }
    if !any && other.notice.is_empty() {
        return None;
    }
    let mut section = col()
        .key("other-studios")
        .gap(8.)
        .w_full()
        .child(title("Other studios", 13., 600., MUTED))
        .child(links);
    if !other.notice.is_empty() {
        section = section.child(title(&other.notice, 12., 500., 0xffadb3));
    }
    Some(section)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boomin_account;

    fn click(ui: &mut rune::Runtime<Studio>, key: &str) {
        ui.settle_all();
        let (x, y) = ui.find(key).unwrap_or_else(|| panic!("missing {key}"));
        ui.pointer_move(x, y);
        ui.pointer_down(x, y);
        ui.pointer_up(x, y);
        ui.frame(0.05);
    }

    fn capture(ui: &mut rune::Runtime<Studio>, name: &str) {
        if let Some(dir) = std::env::var_os("PRODUCER_INSPECTOR_TEST_PNG_DIR") {
            let path = PathBuf::from(dir);
            std::fs::create_dir_all(&path).unwrap();
            ui.settle_all();
            crate::rune_studio::test_capture::capture(ui, 980, 640, &path.join(name));
        }
    }

    #[test]
    fn private_edit_and_workspace_sets_are_both_reachable() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let private = root.join("local-cut");
        let (handle, commands, _plan) = crate::engine::initial_room(&private).unwrap();
        let mut snapshot = handle.snapshot();
        snapshot.project.production.title = "Road trip · Private edit".into();
        std::fs::write(
            private.join("room.json"),
            serde_json::to_vec(&snapshot.project).unwrap(),
        )
        .unwrap();
        std::fs::create_dir_all(private.join("Editorial")).unwrap();
        let data =
            json!({"project":{"name":"On the road"},"edit":{"name":"Rough cut","revision":171}});
        std::fs::write(private.join("Editorial/current.json"), data.to_string()).unwrap();
        let old = root.join("older-cut");
        std::fs::create_dir_all(old.join("Editorial")).unwrap();
        std::fs::copy(private.join("room.json"), old.join("room.json")).unwrap();
        std::fs::write(
            old.join("Editorial/current.json"),
            r#"{"edit":{"name":"On the road","revision":44}}"#,
        )
        .unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&old, root.join("shortcut")).unwrap();
        let mut s = Studio::new(root.into());
        s.live = Some(Live {
            handle,
            snapshot,
            performance: StudioPerformance::new(0),
            clip_view: None,
            broadcast_view: Default::default(),
            surfaces: std::array::from_fn(|_| NativeSurface::new()),
            guest_thumbnail: NativeSurface::new(),
            worker: None,
            reviewing: Default::default(),
            previewing: Default::default(),
            guest_view: Default::default(),
            updated: Instant::now(),
        });
        let id = uuid::Uuid::new_v4();
        let owner = boomin_account::room_path(root, "active", id);
        for (dir, set) in [
            (owner.clone(), "attention-is-currency"),
            (
                boomin_account::room_path(root, "other", id),
                "private-elsewhere",
            ),
        ] {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join("room.json"),
                json!({"production":{"sets":{(set):{}, "room-scene":{}}}}).to_string(),
            )
            .unwrap();
        }
        s.settings.account = Some(boomin_account::Account {
            login: serde_json::from_value(
                json!({"brand":"studio","key":"test","production":false,"storage_brand":"active"}),
            )
            .unwrap(),
            name: String::new(),
            email: String::new(),
            method: String::new(),
            two_factor: None,
            brands: vec![],
            avatar: None,
            rooms: vec![serde_json::from_value(
                json!({"id":id,"title":"Main studio","is_default":true}),
            )
            .unwrap()],
        });
        s.set_library.setup(std::sync::Arc::new(|| {}));
        let rooms = catalog::destinations(&s);
        assert_eq!(rooms.len(), 3);
        assert_eq!(rooms[0].path, private);
        let index = rooms.iter().position(|d| d.path == owner).unwrap();
        let mut ui = rune::Runtime::new(
            s,
            |s, _| {
                if s.page == Page::Studios {
                    catalog::studios(s, 980.)
                } else {
                    super::super::view(s, 980., "classic")
                }
            },
            (980., 640.),
            rune::Env::default(),
        );
        rune::render::cpu_boot::attach_text(&mut ui.text.atlas);
        ui.frame(0.);
        assert!(ui.find("manage-studio-0").is_none());
        capture(&mut ui, "private-studios.png");
        click(&mut ui, "room-0");
        assert!(ui.state.page == Page::Studio);
        assert!(ui.state.room_transition.is_none());
        ui.update(|s, _| {
            s.set_library.filter = TextEdit::new("stale");
            super::super::browse(s);
            let other = &mut s.set_library.other;
            other.sets = other
                .pending
                .take()
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .unwrap();
            assert_eq!(other.sets[&owner], ["attention-is-currency"]);
            assert!(s.set_library.filter.text.is_empty());
            s.set_library.filter = TextEdit::new("AIC");
        });
        ui.frame(0.05);
        let key = format!("other-studio-{index}-attention-is-currency");
        assert!(ui.find(&key).is_some());
        capture(&mut ui, "other-studio-set.png");
        ui.update(|s, _| s.settings.account.as_mut().unwrap().rooms.clear());
        ui.frame(0.05);
        assert!(ui.find(&key).is_none());
        ui.update(|s, _| switch(s, &owner, "attention-is-currency"));
        assert!(ui.state.room_transition.is_none());
        assert!(commands.try_recv().is_err());
        ui.update(|s, _| {
            for item in super::super::catalogue::templates() {
                let images = s.set_library.images.as_ref().unwrap();
                s.set_library.edition.insert(item.id, images.load(super::super::catalogue::MIX_PREVIEW));
            }
            super::super::open(s);
        });
        ui.frame(0.05);
        assert!(ui.find("template-classic").is_some());
        assert!(ui.find("select-studio").is_none());
        assert!(ui.find("other-studios").is_none());
        assert!(!ui.state.set_library.local.contains_key(super::super::catalogue::MIX.id));
        ui.update(|s, _| s.set_library.filter = TextEdit::new("The Reveal"));
        ui.frame(0.05);
        assert!(ui.find("template-gallery").is_some());
        assert!(ui.find("template-run-gallery").is_some());
        assert!(ui.find("template-classic").is_none());
        click(&mut ui, "library-installed");
        assert!(ui.find("select-studio").is_some());
        assert!(ui.find("template-classic").is_none());
        click(&mut ui, "library-downloads");
        assert!(ui.find("template-classic").is_none());
        click(&mut ui, "library-published");
        assert!(ui.state.set_library.publisher.text.is_empty());
        assert!(ui.state.set_library.loading.is_none());
        assert!(ui.state.set_library.fetched.is_none());
        for (tab, first) in [
            ("library-flat", "template-classic"),
            ("library-spatial", "template-mercer"),
            ("library-motion", "template-kinetic"),
            ("library-shows", "edition-show-screen"),
        ] {
            click(&mut ui,tab);
            assert!(ui.find(first).is_some(), "missing {first}");
            assert!(ui.find("template-frequency").is_none());
        }
        assert!(commands.try_recv().is_err());
    }
}

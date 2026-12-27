//! Portable native authoring folder. Playback protocol and signed production bundles remain independent.
use super::SavedDesign;
#[cfg(test)]
use super::prepare;
#[path = "package_rekey.rs"]
mod rekey;
use crate::{engine, model::RoomProject};
use anyhow::{ensure, Context, Result};
use producer_production_contract::{
    geometry::Mesh, validate::valid_id, AspectRatio, Asset, AssetKind, Component, Content,
    Document, GraphInput, GraphPass, Node, Paint, Sequence, Set, Show, Source,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

#[derive(Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Dependencies {
    sources: BTreeMap<String, Source>,
    components: BTreeMap<String, Component>,
    assets: BTreeMap<String, Asset>,
    files: BTreeSet<String>,
}

fn checked_file(name: &str) -> Result<&str> {
    let (digest, ext) = name
        .split_once('.')
        .context("Expected a digest-named asset")?;
    ensure!(
        digest.len() == 64
            && digest
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            && matches!(
                ext,
                "png" | "glb" | "vclip" | "mov" | "wav" | "ttf" | "otf" | "bin" | "json"
            ),
        "Invalid asset filename"
    );
    Ok(digest)
}

impl Dependencies {
    fn asset(&mut self, doc: &Document, id: &str, dir: &Path) -> Result<()> {
        let a = doc
            .assets
            .get(id)
            .with_context(|| format!("Unknown asset {id}"))?;
        if self.assets.insert(id.into(), a.clone()).is_some() {
            return Ok(());
        }
        // Both are qualified native system-font descriptors. No font binary is loaded.
        if a.kind == AssetKind::Font && crate::visuals::is_system_font(&a.hash) {
            return Ok(());
        }
        let ext = &match a.kind {
            AssetKind::Image => vec!["png"],
            AssetKind::Video => vec!["mov"],
            AssetKind::Audio => vec!["wav", "mov"],
            AssetKind::Font => vec!["ttf", "otf"],
            AssetKind::Geometry => vec!["glb", "vclip", "bin"],
            AssetKind::Material => vec!["json", "bin"],
        };
        let files = ext
            .iter()
            .map(|ext| format!("{}.{ext}", a.hash))
            .filter(|name| checked_file(name).is_ok() && dir.join(name).is_file())
            .collect::<Vec<_>>();
        ensure!(
            !files.is_empty(),
            "Missing native bytes for asset {id} ({})",
            a.hash
        );
        self.files.extend(files);
        Ok(())
    }

    fn source(&mut self, doc: &Document, id: &str, dir: &Path) -> Result<()> {
        let source = doc
            .sources
            .get(id)
            .with_context(|| format!("Unknown source {id}"))?;
        if self.sources.insert(id.into(), source.clone()).is_some() {
            return Ok(());
        }
        match source {
            Source::Player { asset } => self.asset(doc, asset, dir)?,
            Source::Graphics { scene } => {
                for batch in &scene.batches {
                    self.asset(doc, &batch.geometry, dir)?;
                    self.asset(doc, &batch.material, dir)?;
                }
            }
            Source::Live { .. } => {}
        }
        Ok(())
    }

    fn node(&mut self, doc: &Document, n: &Node, dir: &Path) -> Result<()> {
        if let Some(Paint::Image { asset, .. }) =
            n.style.as_ref().and_then(|style| style.fill.as_ref())
        {
            self.asset(doc, asset, dir)?;
        }
        if let Some(Paint::FrameSheet { asset, vertical, .. }) =
            n.style.as_ref().and_then(|style| style.fill.as_ref())
        {
            self.asset(doc, asset, dir)?;
            if let Some(id) = vertical {
                self.asset(doc, id, dir)?;
            }
        }
        if let Some(AspectRatio::Source { source, .. }) = n
            .placement
            .as_ref()
            .and_then(|p| p.aspect.as_ref())
            .map(|a| &a.ratio)
        {
            self.source(doc, source, dir)?;
        }
        match &n.content {
            Content::Source { source, .. } => self.source(doc, source, dir)?,
            Content::Text { font, .. } => {
                let matching = |asset: &Asset| asset.kind == AssetKind::Font && &asset.hash == font;
                let registered = doc.assets.get_key_value("system-font").filter(|(_, a)| matching(a))
                    .or_else(|| doc.assets.iter().find(|(_, a)| matching(a)));
                if let Some((id, _)) = registered {
                    self.asset(doc, id, dir)?;
                } else {
                    ensure!(crate::visuals::is_system_font(font), "Missing font descriptor");
                }
            }
            Content::Component { definition, .. } => {
                let c = doc
                    .components
                    .get(definition)
                    .context("Missing component")?;
                if self
                    .components
                    .insert(definition.clone(), c.clone())
                    .is_none()
                {
                    self.node(doc, &c.root, dir)?;
                }
            }
            Content::Group => {}
        }
        for child in &n.children {
            self.node(doc, child, dir)?;
        }
        Ok(())
    }

    fn collect(doc: &Document, set: &Set, dir: &Path) -> Result<Self> {
        let mut deps = Self::default();
        for input in set.participant_inputs.values() { deps.source(doc, &input.source, dir)?; }
        for l in set.layouts.values() {
            deps.node(doc, &l.root, dir)?;
        }
        for graph in set.graphs.values() {
            for pass in &graph.passes {
                for input in pass.inputs() {
                    match input {
                        GraphInput::Source { id } => deps.source(doc, id, dir)?,
                        GraphInput::Image { asset } => deps.asset(doc, asset, dir)?,
                        _ => {}
                    }
                }
                if let GraphPass::Geometry { scene, .. } = pass {
                    if let Some(hash) = &scene.environment {
                        deps.files.insert(format!("{hash}.png"));
                    }
                    for object in &scene.objects {
                        let name = match &object.mesh {
                            Mesh::Glb { digest } => format!("{digest}.glb"),
                            Mesh::StreamClip { digest, .. } | Mesh::VertexClip { digest, .. } => format!("{digest}.vclip"),
                            _ => continue,
                        };
                        deps.files.insert(name);
                    }
                }
            }
        }
        for name in &deps.files {
            checked_file(name)?;
        }
        Ok(deps)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Package {
    version: u32,
    id: String,
    #[serde(default, skip_serializing_if="Option::is_none")]
    design: Option<SavedDesign>,
    #[serde(default, skip_serializing_if="BTreeMap::is_empty")]
    shows: BTreeMap<String, Show>,
    #[serde(default, skip_serializing_if="BTreeMap::is_empty")]
    sequences: BTreeMap<String, Sequence>,
    set: Set,
    dependencies: Dependencies,
}

fn show_sequences(doc: &Document, shows: &BTreeMap<String, Show>, dir: &Path, deps: &mut Dependencies) -> Result<BTreeMap<String, Sequence>> {
    let mut pending: Vec<_> = shows.values().flat_map(|s| &s.segments).filter_map(|s| s.sequence.clone()).collect();
    let mut found = BTreeMap::new();
    while let Some(id) = pending.pop() {
        if found.contains_key(&id) { continue; }
        let seq = doc.sequences.get(&id).with_context(|| format!("Missing show sequence {id}"))?;
        for instance in &seq.instances {
            pending.push(instance.sequence.clone());
            for binding in &instance.source_bindings {
                deps.source(doc, &binding.from, dir)?;
                deps.source(doc, &binding.to, dir)?;
            }
        }
        for source in seq.placements.iter().map(|p| &p.source).chain(seq.audio_routes.iter().map(|r| &r.source)) {
            deps.source(doc, source, dir)?;
        }
        found.insert(id, seq.clone());
    }
    Ok(found)
}

fn read_bytes(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .with_context(|| format!("Open {}", path.display()))?;
    ensure!(file.metadata()?.is_file(), "Expected regular file");
    let mut data = Vec::new();
    file.take(limit + 1).read_to_end(&mut data)?;
    ensure!(data.len() as u64 <= limit, "File exceeds native budget");
    Ok(data)
}

fn copy_assets(src: &Path, dst: &Path, files: &BTreeSet<String>) -> Result<()> {
    if files.is_empty() {
        return Ok(());
    }
    ensure!(src.symlink_metadata()?.is_dir(), "Expected asset directory");
    fs::create_dir_all(dst)?;
    ensure!(
        dst.symlink_metadata()?.is_dir(),
        "Expected destination asset directory"
    );
    for name in files {
        let hash = checked_file(name)?;
        let data = read_bytes(&src.join(name), 128 * 1024 * 1024)?;
        ensure!(
            format!("{:x}", Sha256::digest(&data)) == hash,
            "Asset digest mismatch: {name}"
        );
        let target = dst.join(name);
        if target.try_exists()? {
            ensure!(
                read_bytes(&target, 128 * 1024 * 1024)? == data,
                "Existing asset conflicts: {name}"
            );
        } else {
            let mut tmp = tempfile::NamedTempFile::new_in(dst)?;
            tmp.write_all(&data)?;
            tmp.as_file().sync_all()?;
            tmp.persist_noclobber(target)?;
        }
    }
    Ok(())
}

fn load_room(root: &Path) -> Result<RoomProject> {
    Ok(serde_json::from_slice(&fs::read(root.join("room.json"))?)?)
}

fn upgrade_legacy(id: &str, set: &mut Set) {
    if id == crate::aic_layout::SET {
        crate::aic_layout::upgrade_camera_roles(set);
        crate::aic_layout::declare_tiktok_review(id, set);
        super::legacy_controller::declare_questions(set);
    }
}

pub(crate) fn export(root: &Path, id: &str, dst: &Path) -> Result<()> {
    ensure!(!dst.try_exists()?, "Choose an unused export destination");
    let room = load_room(root)?;
    let set = room.production.sets.get(id).context("Missing set")?;
    let design = room.authored_designs.get(id);
    if let Some(design) = design { design.verify(id, set)?; }
    let shows: BTreeMap<_,_> = room.production.shows.iter().filter(|(_, show)| show.set == id)
        .map(|(k,v)| (k.clone(), v.clone())).collect();
    let mut portable_set = set.clone();
    if design.is_some() {
        crate::aic_layout::strip_review_grids(&mut portable_set);
    }
    let mut deps = Dependencies::collect(&room.production, &portable_set, &root.join("assets"))?;
    let sequences = show_sequences(&room.production, &shows, &root.join("assets"), &mut deps)?;
    let parent = dst
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let stage = tempfile::tempdir_in(parent)?;
    copy_assets(
        &root.join("assets"),
        &stage.path().join("assets"),
        &deps.files,
    )?;
    // Saved designs authenticate their compiled bytes. Enrich only legacy compiled AIC exports.
    if design.is_none() { upgrade_legacy(id, &mut portable_set); }
    room.export_camera_framing(id, &mut portable_set);
    let portable_design = design.map(|design| {
        if portable_set.camera_roles == set.camera_roles { Ok((**design).clone()) }
        else { design.with_camera_roles(&portable_set) }
    }).transpose()?;
    let package = Package {
        version: if design.is_some() && shows.is_empty() && set.controller.is_empty() && set.camera_roles.is_empty() && set.tiktok_review.is_none() { 1 } else { 2 },
        id: id.into(),
        design: portable_design,
        shows, sequences,
        set: portable_set,
        dependencies: deps,
    };
    fs::write(
        stage.path().join("set.json"),
        serde_json::to_vec_pretty(&package)?,
    )?;
    // Publish exclusively. A simultaneous export or user-created folder always survives.
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let from = CString::new(stage.path().as_os_str().as_bytes())?;
    let to = CString::new(dst.as_os_str().as_bytes())?;
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

pub(crate) fn import(root: &Path, src: &Path, new_id: Option<&str>) -> Result<()> {
    let _exclusive = crate::ipc::reserve(root)?;
    let mut room = load_room(root)?;
    merge(root, src, new_id, &mut room)?;
    engine::persist(root, &room)
}

// Validate and merge into a private candidate. Live installs and the offline
// CLI share dependency validation, non-clobbering copies, and author checks.
fn merge(root: &Path, src: &Path, new_id: Option<&str>, room: &mut RoomProject) -> Result<()> {
    let mut p: Package = serde_json::from_slice(&read_bytes(&src.join("set.json"), 8 * 1024 * 1024)?)?;
    ensure!(
        matches!(p.version, 1 | 2),
        "Unsupported native set package version {}",
        p.version
    );
    ensure!(p.version == 2 || (p.design.is_some() && p.shows.is_empty() && p.sequences.is_empty()), "Invalid version 1 package");
    if let Some(design) = &p.design { design.verify(&p.id, &p.set)?; }
    let destination_id = new_id.unwrap_or(&p.id).to_owned();
    let id = destination_id.as_str();
    ensure!(
        valid_id(id) && !room.production.sets.contains_key(id),
        "Choose an unused set ID"
    );
    // Validate the dependency closure against an isolated document before adding anything to the room.
    let mut doc = Document::empty("package", "Native set");
    for (k, v) in &p.dependencies.assets {
        doc.assets.insert(k.clone(), v.clone());
    }
    for (k, v) in &p.dependencies.components {
        doc.components.insert(k.clone(), v.clone());
    }
    for (k, v) in &p.dependencies.sources {
        doc.sources.insert(k.clone(), v.clone());
    }
    doc.sets.insert(p.id.clone(), p.set.clone());
    for (name, sequence) in &p.sequences { doc.sequences.insert(name.clone(), sequence.clone()); }
    for (name, show) in &p.shows {
        ensure!(show.set == p.id, "Show references an unrelated set");
        doc.shows.insert(name.clone(), show.clone());
    }
    let input_dir = src.join("assets");
    let mut deps = Dependencies::collect(&doc, &p.set, &input_dir)?;
    ensure!(show_sequences(&doc, &p.shows, &input_dir, &mut deps)? == p.sequences, "Unreferenced show sequences");
    producer_production_contract::validate_document(&doc)?;
    ensure!(
        deps == p.dependencies,
        "Package has unrelated or missing resources"
    );
    macro_rules! merge {
        ($collection:ident) => {
            for (key, value) in &p.dependencies.$collection {
                ensure!(
                    room.production
                        .$collection
                        .get(key)
                        .is_none_or(|old| old == value),
                    "{} identifier '{key}' conflicts with this room",
                    stringify!($collection)
                );
                room.production
                    .$collection
                    .insert(key.clone(), value.clone());
            }
        };
    }
    merge!(assets);
    merge!(components);
    merge!(sources);
    if p.design.is_none() { upgrade_legacy(&p.id, &mut p.set); }
    let renamed = id != p.id;
    if renamed { rekey::rename(&mut p, id)?; }
    for (name, seq) in &p.sequences {
        ensure!(room.production.sequences.get(name).is_none_or(|old| !renamed && old == seq), "Conflicting sequence {name}");
        room.production.sequences.insert(name.clone(), seq.clone());
    }
    if let Some(design) = &p.design {
    let saved = design.renamed(id)?;
    let candidate = super::revision::prepare_for_canvas(room, saved.source.clone(), Some(&p.set))?;
    candidate.install(room)?;
    ensure!(
        room.production.sets.get(id) == Some(&p.set),
        "Playable set differs from its authored source"
    );
    } else {
        room.production.sets.insert(id.into(), p.set.clone());
    }
    for (name, show) in &p.shows {
        ensure!(!room.production.shows.contains_key(name), "Conflicting show {name}");
        room.production.shows.insert(name.clone(), show.clone());
    }
    if p.shows.len() == 1 {
        if let Some(show) = p.shows.keys().next() {
            room.imported_show_entries.insert(id.into(), show.clone());
        }
    }
    room.validate()?;
    crate::render_graph::inspect(&p.set)?;
    copy_assets(&input_dir, &root.join("assets"), &p.dependencies.files)
}

/// A bundled set with its matching show and authored viewpoints. Only the
/// library's local worker can create this candidate. Never deserialize a room
/// from disk on top of an open studio.
#[derive(Debug)]
pub struct Edition {
    pub(crate) id: String,
    before: crate::model::ProductionDocument,
    staged: RoomProject,
}

impl Edition {
    pub(crate) fn prepare(root: &Path, source: &Path, mut staged: RoomProject,
        original: &str, id: String) -> Result<Self> {
        let before = staged.production.clone();
        let mut demo = load_room(&source.join("room"))?;
        let show_id = demo.production.shows.iter()
            .find(|(_, s)| s.set == original).map(|(id, _)| id.clone());
        let set = demo.production.sets.get(original).context("Set missing from bundled studio")?;
        let package = source.join("set");
        if original != id {
            // Only use the scoped destination when replacing the original
            // would overwrite a pre-existing set (for example old Classic).
            ensure!(before.sets.contains_key(original), "Unexpected set alias");
        }
        merge(root, &package, (original != id).then_some(id.as_str()), &mut staged)?;
        let installed = staged.production.sets.get(&id).context("Set missing from package")?;
        ensure!(staged.authored_designs.contains_key(&id) && set.layouts.keys().eq(installed.layouts.keys()),
            "Bundled set does not match its rehearsal");
        if let Some(cameras) = demo.set_cameras.remove(original) {
            staged.set_cameras.insert(id.clone(), cameras);
        }
        if let Some(lights) = demo.stage_looks.remove(original) {
            staged.stage_looks.insert(id.clone(), lights);
        }
        if let Some(show) = show_id {
            let dest = staged.imported_show_entries.get(&id).context("Missing bundled show")?;
            if let Some(cues) = demo.show_cues.remove(&show) {
                staged.show_cues.insert(dest.clone(), cues);
            }
        }
        staged.validate()?;
        Ok(Self { id, before, staged })
    }

    pub(crate) fn install(&self, room: &mut RoomProject) -> Result<()> {
        let id = &self.id;
        ensure!(room.production == self.before && !room.production.sets.contains_key(id),
            "Studio changed while preparing the set. Select it again.");
        let staged = &self.staged;
        room.production = staged.production.clone();
        room.authored_designs.insert(id.clone(), staged.authored_designs[id].clone());
        if let Some(cameras) = staged.set_cameras.get(id) {
            room.set_cameras.insert(id.clone(), cameras.clone());
        }
        if let Some(lights) = staged.stage_looks.get(id) {
            room.stage_looks.insert(id.clone(), lights.clone());
        }
        if let Some(show) = staged.imported_show_entries.get(id) {
            room.imported_show_entries.insert(id.clone(), show.clone());
            if let Some(cues) = staged.show_cues.get(show) {
                room.show_cues.insert(show.clone(), cues.clone());
            }
        }
        room.validate()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Run against a freshly imported studio to exercise real show content without starting devices.
    #[test]
    #[ignore = "requires a local imported show"]
    fn imported_show_rebinds_roles_and_compiles_every_segment() -> Result<()> {
        let root = std::env::var_os("PRODUCER_QUALIFICATION_ROOM").context("Set PRODUCER_QUALIFICATION_ROOM")?;
        let show_id = std::env::var("PRODUCER_QUALIFICATION_SHOW")?;
        let mut room = load_room(Path::new(&root))?;
        let show = room.production.shows.get(&show_id).context("Missing qualification show")?.clone();
        let set = room.production.sets.get_mut(&show.set).context("Missing qualification set")?;
        // Model fresh local device identifiers, independent of hardware or studio settings.
        let mut sources = Vec::new();
        for (index, (id, role)) in set.camera_roles.iter().enumerate() {
            let source = format!("qualification-camera-{index}");
            for layout in set.layouts.values_mut() { role.assign(&mut layout.root, &source); }
            sources.push((id.clone(), source));
        }
        ensure!(sources.len() >= 2, "Select a show with at least two camera roles");
        for (_, source) in &sources {
            room.production.sources.insert(source.clone(), Source::Live { role: producer_production_contract::Role::HostCamera });
        }
        for segment in &show.segments {
            room.enter_segment(&show_id, &segment.id)?;
            let live = room.live_set()?;
            live.compile()?;
            let set = &live.production.sets[&show.set];
            for layout in live.output_layout_pair().ids() {
                let root = &set.layouts[layout].root;
                let mut visible = false;
                for (id, source) in &sources {
                    if let Some(actual) = set.camera_roles[id].source_in(root) {
                        ensure!(actual == source, "Wrong role binding in {layout}");
                        visible = true;
                    }
                }
                ensure!(visible, "Expected a bound camera in {layout}");
            }
        }
        // Exercise the same reviewed edit that the assistant submits for an imported compiled set.
        let set = &room.production.sets[&show.set];
        if let Some(section) = set.controller.sections.iter().find(|section| section.controls.len() >= 2) {
            let field = section.controls.last().unwrap().clone();
            let section_id = section.id.clone();
            let layouts = set.layouts.clone();
            prepare(&room, json!({"op":"editAuthoredSet","id":show.set,"changes":[
                {"op":"moveControl","field":field,"section":section_id,"index":0}
            ]}))?.install(&mut room)?;
            let edited = &room.production.sets[&show.set];
            let section = edited.controller.sections.iter().find(|s| s.id == section_id).unwrap();
            ensure!(section.controls.first() == Some(&field) && edited.layouts == layouts,
                "A reviewed controller move must preserve the imported layout artwork");
        }
        let last = show.segments.last().context("Empty show")?;
        ensure!(room.entry_show_for_set(&show.set).is_some_and(|(id, segment)|
            id == show_id && segment.id == last.id), "Imported show lost its segment");
        Ok(())
    }

    #[test]
    fn edition_preserves_program_and_refuses_duplicate_or_stale_install() -> Result<()> {
        let source = tempfile::tempdir()?;
        let original = source.path().join("room");
        fs::create_dir_all(&original)?;
        let destination = tempfile::tempdir()?;
        let mut author = RoomProject::demo();
        let layer = json!({"id":"camera","landscape":[0,0,1,1],"vertical":[0,0,1,1],
            "content":{"kind":"source","source":"camera","fit":"cover"}});
        let design = json!({"op":"authorSet","id":"edition-test","looks":[{"id":"opening","layers":[layer]}]});
        prepare(&author, design)?.install(&mut author)?;
        engine::persist(&original, &author)?;
        export(&original, "edition-test", &source.path().join("set"))?;
        let mut room = RoomProject::demo();
        engine::persist(destination.path(), &room)?;
        let before = fs::read(destination.path().join("room.json"))?;
        let plan = Edition::prepare(destination.path(), source.path(), room.clone(),
            "edition-test","edition-test".into())?;
        let mut stale = room.clone();
        stale.production.title = "Another edit".into();
        assert!(plan.install(&mut stale).is_err());
        let active = (room.scene.clone(), room.mounted_set.clone());
        plan.install(&mut room)?;
        assert_eq!(room.production.sets["edition-test"], author.production.sets["edition-test"]);
        assert_eq!((room.scene.clone(),room.mounted_set.clone()), active);
        assert!(plan.install(&mut room).is_err());
        // Preparation may stage verified assets, never a room save.
        assert_eq!(fs::read(destination.path().join("room.json"))?, before);
        Ok(())
    }

    #[test]
    #[ignore = "requires a packaged edition"]
    fn edition_all_packages_in_one_private_studio() -> Result<()> {
        let path = std::path::PathBuf::from(std::env::var_os("PRODUCER_DEV_EDITION")
            .context("Point PRODUCER_DEV_EDITION at the bundled Edition directory")?);
        let dest = tempfile::tempdir()?;
        let mut studio = RoomProject::demo();
        for item in ["classic","screen","dialogue","mercer","gallery","kitchen","kinetic","orchard","headline"] {
            let id = if studio.production.sets.contains_key(item) {
                format!("edition-{item}")
            } else {item.into()};
            let plan = Edition::prepare(dest.path(), &path.join(item), studio.clone(), item, id.clone())
                .with_context(|| format!("Add {item}"))?;
            plan.install(&mut studio)?;
            if !matches!(item, "kinetic"|"orchard"|"headline") {
                let (show,_) = studio.entry_show_for_set(&id).context("Missing show")?;
                let mut draft = studio.clone();
                for segment in &studio.production.shows[show].segments {
                    draft.enter_segment(show, &segment.id)?;
                    draft.live_set()?.compile()?;
                }
            }
        }
        studio.validate()
    }

    #[test]
    fn explicit_native_font_round_trips_a_descriptorless_studio() {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let package = source.path().join("line-desk.package");
        let mut room = RoomProject::demo();
        room.production.assets.retain(|_, a| a.kind != AssetKind::Font);
        engine::persist(destination.path(), &room).unwrap();
        let layer = json!({"id":"title","landscape":[0,0,1,1],"vertical":[0,0,1,1],"content":{
            "kind":"text","value":"Line Desk","font":crate::visuals::DEFAULT_SYSTEM_FONT}});
        let design = json!({"op":"authorSet","id":"line-desk","looks":[{"id":"opening","layers":[layer]}]});
        prepare(&room, design).unwrap().install(&mut room).unwrap();
        assert_eq!(room.production.assets.remove("system-font").unwrap().hash, crate::visuals::DEFAULT_SYSTEM_FONT);
        engine::persist(source.path(), &room).unwrap();
        export(source.path(), "line-desk", &package).unwrap();
        import(destination.path(), &package, None).unwrap();
        let reopened = load_room(destination.path()).unwrap();
        assert_eq!(reopened.production.sets["line-desk"], room.production.sets["line-desk"]);
        assert_eq!(reopened.production.assets["system-font"].hash, crate::visuals::DEFAULT_SYSTEM_FONT);
    }

    #[test]
    fn round_trip_image_asset_and_edit_portable_set() {
        let source = tempfile::tempdir().unwrap();
        let output = tempfile::tempdir().unwrap();
        let dest = tempfile::tempdir().unwrap();
        let folder = output.path().join("designed-set");
        let dir = source.path().join("assets");
        fs::create_dir(&dir).unwrap();
        let image = image::RgbaImage::from_pixel(2, 2, image::Rgba([36, 12, 168, 255]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        let bytes = bytes.into_inner();
        let hash = format!("{:x}", Sha256::digest(&bytes));
        let filename = format!("{hash}.png");
        fs::write(dir.join(&filename), &bytes).unwrap();
        let mut room = RoomProject::demo();
        room.production.assets.insert(
            "backdrop".into(),
            Asset {
                hash,
                kind: AssetKind::Image,
                available: None,
            },
        );
        let layer = json!({"id":"ground","content":{"kind":"group"},"style":{"fill":{"kind":"image","asset":"backdrop","fit":"cover"}},"landscape":[0.,0.,1.,1.],"vertical":[0.,0.,1.,1.]});
        let design =
            json!({"op":"authorSet","id":"artwork","looks":[{"id":"opening","layers":[layer]}]});
        prepare(&room, design).unwrap().install(&mut room).unwrap();
        engine::persist(source.path(), &room).unwrap();
        engine::persist(dest.path(), &RoomProject::demo()).unwrap();
        export(source.path(), "artwork", &folder).unwrap();
        assert!(export(source.path(), "artwork", &folder).is_err());
        import(dest.path(), &folder, Some("reopened")).unwrap();
        assert_eq!(
            fs::read(dest.path().join("assets").join(&filename)).unwrap(),
            bytes
        );
        let mut reopened = load_room(dest.path()).unwrap();
        assert_eq!(
            reopened.production.sets["reopened"],
            room.production.sets["artwork"]
        );
        let edit = json!({"op":"editAuthoredSet","id":"reopened","changes":[{"op":"frame","look":"opening","layer":"ground","landscape":[0,0,0.8,1]}]});
        prepare(&reopened, edit)
            .unwrap()
            .install(&mut reopened)
            .unwrap();
        let before = fs::read(dest.path().join("room.json")).unwrap();
        fs::write(folder.join("assets").join(filename), b"corrupt").unwrap();
        assert!(format!(
            "{:#}",
            import(dest.path(), &folder, Some("corrupted")).unwrap_err()
        )
        .contains("digest mismatch"));
        assert_eq!(fs::read(dest.path().join("room.json")).unwrap(), before);
    }
}

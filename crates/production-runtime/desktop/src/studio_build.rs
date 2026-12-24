//! Compile a trusted local authoring bundle into an isolated, editable studio.
//! Only the typed design and bounded assets cross into the runtime. No script or
//! device assignment from the build is ever evaluated by a studio or import.
use crate::{authored_set, model::RoomProject, nle::show_run, visuals::VisualCache};
use anyhow::{ensure, Context, Result};
use producer_production_contract::{
    editorial::{Edit, ShowRun},
    validate::valid_id,
    Asset, AssetKind, Sequence, Show,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, io::Read, path::Path};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Studio {
    format: String,
    title: String,
    id: String,
    design: Value,
    show: Show,
    sequences: BTreeMap<String, Sequence>,
    images: BTreeMap<String, String>,
    #[serde(default)]
    geometry: BTreeMap<String, String>,
    #[serde(default)]
    hd: bool,
}

fn read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    ensure!(path.symlink_metadata()?.is_file(), "Expected regular file");
    let mut buf = Vec::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut buf)?;
    ensure!(buf.len() as u64 <= limit, "Over budget: {}", path.display());
    Ok(buf)
}

fn timeline(room: &RoomProject, id: &str, show: &Show) -> Result<Value> {
    let mut run = ShowRun {
        set: show.set.clone(),
        show: id.to_owned(),
        segments: show
            .segments
            .iter()
            .map(|s| {
                ensure!(
                    room.segment_duration(id, s).is_some(),
                    "Every segment needs a timed sequence"
                );
                show_run::block(room, id, &s.id, 30, None).context("Unavailable segment")
            })
            .collect::<Result<Vec<_>>>()?,
    };
    run.identify();
    let tab = Uuid::new_v4().to_string();
    let edit: Edit = serde_json::from_value(json!({
        "revision":0,"fps":30,"assets":{},"clips":[],"showRun":run,"name":"Show run"
    }))?;
    edit.validate().map_err(anyhow::Error::msg)?;
    Ok(
        json!({"version":"producer.project/2","project":{"id":Uuid::new_v4().to_string(),
        "name":room.production.title,"active":tab,"tabs":[{"id":tab,"closed":false,"view":{}}],
        "quality":"Auto"},"edit":edit,"paths":{}}),
    )
}

pub fn build(src: &Path, destination: &Path) -> Result<()> {
    ensure!(!destination.try_exists()?, "Choose a new studio folder");
    let stage: Studio = serde_json::from_slice(&read(&src.join("studio.json"), 8 << 20)?)?;
    ensure!(
        stage.format == "producer.studio/1"
            && valid_id(&stage.id)
            && stage.images.len() <= 128 && stage.geometry.len() <= 128
            && !stage.show.segments.is_empty()
            && stage.show.set == stage.design["id"].as_str().unwrap_or_default(),
        "Invalid show source"
    );
    let parent = destination
        .parent()
        .context("Choose a studio path")?
        .canonicalize()?;
    let tmp = tempfile::tempdir_in(parent)?;
    let root = tmp.path();
    let mut room = RoomProject::demo();
    let input = src.join("assets");
    ensure!(
        input.symlink_metadata()?.is_dir(),
        "Missing assets directory"
    );
    fs::create_dir(root.join("assets"))?;
    let mut remaining = 256usize << 20;
    for (id, hash) in stage.images {
        ensure!(
            valid_id(&id) && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid image identity"
        );
        let file = format!("{hash}.png");
        let bytes = read(&input.join(&file), 16 << 20)?;
        remaining = remaining
            .checked_sub(bytes.len())
            .context("Image budget exceeded")?;
        ensure!(
            format!("{:x}", Sha256::digest(&bytes)) == hash,
            "Image hash mismatch: {id}"
        );
        ensure!(
            !room.production.assets.contains_key(&id),
            "Existing image ID"
        );
        fs::write(root.join("assets").join(file), bytes)?;
        room.production.assets.insert(
            id,
            Asset {
                hash,
                kind: AssetKind::Image,
                available: None,
            },
        );
    }
    // Only install geometry named by the scene. Treat digests as data, never paths.
    for (id, file) in stage.geometry {
        let (hash, extension) = file.split_once('.').context("Expected geometry filename")?;
        ensure!(valid_id(&id) && !room.production.assets.contains_key(&id) &&
            hash.len()==64 && hash.bytes().all(|b|b.is_ascii_hexdigit()) &&
            matches!(extension, "vclip" | "glb"),"Invalid geometry asset");
        let limit = if extension=="glb" { 8 << 20 } else { 32 << 20 };
        let bytes = read(&input.join(&file), limit.min(remaining as u64))?;
        remaining-=bytes.len();
        ensure!(format!("{:x}", Sha256::digest(&bytes))==hash, "Geometry hash mismatch for {id}");
        fs::write(root.join("assets").join(&file), bytes)?;
        room.production.assets.insert(id, Asset { hash:hash.into(), kind:AssetKind::Geometry, available:None });
    }
    let set = stage.show.set.clone();
    authored_set::prepare(&room, stage.design)?.install(&mut room)?;
    crate::render_graph::inspect(&room.production.sets[&set])?;
    room.production.title = stage.title;
    room.room = stage.id.clone();
    for (name, seq) in stage.sequences {
        ensure!(
            !room.production.sequences.contains_key(&name),
            "Sequence ID collision"
        );
        room.production.sequences.insert(name, seq);
    }
    ensure!(
        !room.production.shows.contains_key(&stage.id),
        "Show ID collision"
    );
    room.production
        .shows
        .insert(stage.id.clone(), stage.show.clone());
    room.imported_show_entries.insert(set, stage.id.clone());
    if !stage.hd {
        room.canvas.landscape.width = 1280;
        room.canvas.landscape.height = 720;
        room.canvas.vertical.width = 720;
        room.canvas.vertical.height = 1280;
    }
    room.canvas.view = crate::model::CanvasView::Both;
    use crate::workspace::{Edge, PanelId, WorkspaceCommand};
    let ws = &mut room.workspace;
    ws.apply(WorkspaceCommand::EditDesk { enabled: true })?;
    for (panel, visible) in [
        (PanelId::Assets, false),
        (PanelId::Inspector, false),
        (PanelId::Sources, false),
        (PanelId::Controls, true),
        (PanelId::Timeline, true),
    ] {
        ws.apply(WorkspaceCommand::Visibility { panel, visible })?;
    }
    ws.apply(WorkspaceCommand::Move {
        panel: PanelId::Controls,
        edge: Edge::Left,
    })?;
    if let Some(dock) = ws.docks.get_mut(&Edge::Left) {
        dock.size = 268.;
    }
    ws.validate()?;
    // Preflight all surfaces, time maps and source bindings before publishing any files.
    let mut cache = VisualCache::new(root);
    for segment in stage.show.segments.iter().rev() {
        room.enter_segment(&stage.id, &segment.id)?;
        let plan = room.compile()?;
        cache
            .prepare(&room, &plan)
            .with_context(|| format!("Preparing {}", segment.id))?;
    }
    let edit = timeline(&room, &stage.id, &stage.show)?;
    fs::create_dir(root.join("Editorial"))?;
    fs::write(
        root.join("Editorial/current.json"),
        serde_json::to_vec_pretty(&edit)?,
    )?;
    fs::write(root.join("room.json"), serde_json::to_vec_pretty(&room)?)?;
    // A racing creator can never be overwritten. Empty destination is ours.
    fs::create_dir(destination)?;
    if let Err(error) = fs::rename(root, destination) {
        let _ = fs::remove_dir(destination);
        return Err(error.into());
    }
    println!(
        "{}",
        json!({"show":stage.id,"segments":stage.show.segments.len(),"room":destination})
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn studio_rejects_existing_destination() {
        let src = tempfile::tempdir().unwrap();
        assert!(build(src.path(), src.path())
            .unwrap_err()
            .to_string()
            .contains("new studio"));
    }
}

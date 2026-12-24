//! Shared, revision-independent picture identity for the player and offline author.
use producer_production_contract::editorial::Edit;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::SystemTime,
};
pub(super) const PREFIX: &str = "motion-hd-v1-";
pub(super) fn location(
    root: &Path,
    edit: &Edit,
    paths: &BTreeMap<String, PathBuf>,
    outputs: [u8; 2],
) -> Option<PathBuf> {
    let mut picture = edit.clone();
    picture.name.clear();
    picture.revision = 0;
    picture.lanes.retain(|_, lane| lane.hidden);
    for lane in picture.lanes.values_mut() {
        *lane = producer_production_contract::editorial::Lane {
            hidden: true,
            ..Default::default()
        };
    }
    let mut used = std::collections::BTreeSet::new();
    for c in &mut picture.clips {
        used.insert(c.asset.clone());
        c.muted = false;
        c.gain_db = 0.;
        c.fade_in = 0;
        c.fade_out = 0;
        c.transform.pan = 0.;
        c.transform.fade_in_curve = Default::default();
        c.transform.fade_out_curve = Default::default();
        c.transform.keys.retain(|k| k.property != "gainDb");
        if let Some(t) = &mut c.transition {
            t.audio_crossfade = false;
        }
    }
    for t in &picture.titles {
        if let Some(m) = &t.style.motion {
            used.extend(m.inputs.iter().cloned());
        }
    }
    picture.assets.retain(|id, _| used.contains(id));
    let mut hash = Sha256::new();
    // Bump the directory namespace for changes to picture semantics. Account
    // for both source relinks and file replacements under an existing id.
    hash.update(outputs);
    for id in used {
        let a = picture.assets.get_mut(&id)?;
        a.words.clear();
        if !a.video {
            continue;
        }
        let meta = paths.get(&id)?.metadata().ok()?;
        if !meta.is_file() || a.hash.len() != 64 {
            return None;
        }
        hash.update(meta.len().to_le_bytes());
        hash.update(
            meta.modified()
                .ok()?
                .duration_since(SystemTime::UNIX_EPOCH)
                .ok()?
                .as_nanos()
                .to_le_bytes(),
        );
    }
    hash.update(serde_json::to_vec(&picture).ok()?);
    Some(root.join(format!("{PREFIX}{:x}", hash.finalize())))
}

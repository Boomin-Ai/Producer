//! Remap document-level IDs on duplicate import. Layout, segment and layer IDs are set-local.
use super::Package;
use anyhow::{ensure, Result};
use producer_production_contract::{Action, Target};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

fn scoped_id(set: &str, original: &str) -> String {
    let readable = format!("{set}-{original}");
    if readable.len() <= 64 {
        return readable;
    }
    let digest = format!("{:x}", Sha256::digest(format!("{set}/{original}").as_bytes()));
    format!("{}-{}", &readable[..31], &digest[..32])
}

pub(super) fn rename(p: &mut Package, new_id: &str) -> Result<()> {
    let old_prefix = format!("sets/{}/", p.id);
    let new_prefix = format!("sets/{new_id}/");
    let rebind = |target: &mut Target| {
        if let Some(suffix) = target.path.strip_prefix(&old_prefix) {
            target.path = format!("{new_prefix}{suffix}");
        }
    };
    for action in p.set.actions.values_mut().flatten() {
        if let Action::SetParameter { target, .. } = action { rebind(target); }
    }
    let sequence_ids: BTreeMap<_,_> = p.sequences.keys()
        .map(|old| (old.clone(), scoped_id(new_id, old))).collect();
    for (old, mut seq) in std::mem::take(&mut p.sequences) {
        for track in &mut seq.tracks { rebind(&mut track.target); }
        for instance in &mut seq.instances {
            instance.sequence = sequence_ids[&instance.sequence].clone();
            for binding in &mut instance.target_bindings {
                rebind(&mut binding.from);
                rebind(&mut binding.to);
            }
        }
        ensure!(p.sequences.insert(sequence_ids[&old].clone(), seq).is_none(), "Duplicate destination sequence ID");
    }
    for (old, mut show) in std::mem::take(&mut p.shows) {
        new_id.clone_into(&mut show.set);
        for segment in &mut show.segments {
            if let Some(seq) = &mut segment.sequence { *seq = sequence_ids[seq].clone(); }
        }
        let show_id = if old == p.id { new_id.to_owned() } else { scoped_id(new_id, &old) };
        ensure!(p.shows.insert(show_id, show).is_none(), "Duplicate destination show ID");
    }
    new_id.clone_into(&mut p.id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use producer_production_contract::{fixture, validate_document};

    #[test]
    fn renamed_show_owns_nested_sequences_and_absolute_targets() {
        let mut doc = fixture::nested_timeline();
        let mut package = Package {
            version: 2, id: "classic".into(), set: doc.sets["classic"].clone(), design: None,
            shows: doc.shows.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
            sequences: doc.sequences.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
            dependencies: Default::default(),
        };
        rename(&mut package, "night-desk").unwrap();
        let show = &package.shows["night-desk-pilot"];
        assert_eq!(show.set, "night-desk");
        assert_eq!(show.segments[0].sequence.as_deref(), Some("night-desk-timeline"));
        let instance = &package.sequences["night-desk-timeline"].instances[1];
        assert_eq!(instance.sequence, "night-desk-motif");
        assert!(instance.target_bindings[0].from.path.starts_with("sets/night-desk/"));
        assert!(instance.target_bindings[0].to.path.starts_with("sets/night-desk/"));
        assert!(package.sequences["night-desk-pulse"].tracks[0].target.path.starts_with("sets/night-desk/"));
        assert_eq!(instance.source_bindings[0].to, "player-b");
        doc.shows.extend(package.shows);
        doc.sequences.extend(package.sequences);
        doc.sets.insert(package.id, package.set);
        validate_document(&doc).unwrap();
    }
}

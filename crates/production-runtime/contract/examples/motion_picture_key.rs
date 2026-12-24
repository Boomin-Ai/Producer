//! Offline authoring companion. Use the editor's exact picture identity for a
//! pair of native renders of an immutable document. Live inputs are excluded.
use producer_production_contract::editorial::Edit;
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    io::Read,
    path::{Path, PathBuf},
};
#[path = "../../desktop/src/nle/hd_identity.rs"]
mod identity;

#[derive(Deserialize)]
struct Document {
    edit: Edit,
    paths: BTreeMap<String, PathBuf>,
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut input = Vec::new();
    std::io::stdin().take(64 << 20).read_to_end(&mut input)?;
    let d: Document = serde_json::from_slice(&input)?;
    d.edit.validate()?;
    if d.edit.show_run.is_some()
        || d.edit.fps != 30
        || d.edit.titles.is_empty()
        || d.edit
            .titles
            .iter()
            .filter_map(|t| t.style.motion.as_ref())
            .any(|m| m.design != "composition" || !m.inputs.is_empty())
    {
        return Err(
            "prepare requires a 30 fps offline native composition without live inputs".into(),
        );
    }
    let key =
        identity::location(Path::new(""), &d.edit, &d.paths, [1, 1]).ok_or("offline sources")?;
    println!("{} {}", key.display(), d.edit.duration());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revision_and_rename_reuse_the_picture_but_size_and_timing_do_not() {
        let mut e = Edit::default();
        let key = |doc: &Edit, outputs| {
            identity::location(Path::new("cache"), doc, &BTreeMap::new(), outputs).unwrap()
        };
        let original = key(&e, [1, 1]);
        e.revision += 1;
        e.name = "new name".into();
        assert_eq!(original, key(&e, [1, 1]));
        assert_ne!(original, key(&e, [1, 0]));
        e.fps += 1;
        assert_ne!(original, key(&e, [1, 1]));
    }
}

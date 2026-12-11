//! Set-owned camera inputs. Paths include the layout root and may recur in several looks.
use crate::{Content, Id, Node, Set};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CameraRole {
    pub label: String,
    pub paths: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub adjustable_zoom: bool,
    /// Linked output-pair zoom in percent, keyed by the vertical layout ID.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub default_zoom_by_layout: BTreeMap<Id, u16>,
    /// Keep this selected live camera visible while the show sequence is playing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub follow_camera: bool,
}

fn at_path<'a>(root: &'a Node, path: &str) -> Option<&'a Node> {
    let mut parts = path.split('/');
    if parts.next()? != root.id { return None; }
    parts.try_fold(root, |node, part| node.children.iter().find(|n| n.id == part))
}

impl CameraRole {
    pub fn default_zoom(&self, vertical: &str) -> u16 {
        self.default_zoom_by_layout.get(vertical).copied().unwrap_or(100)
    }

    pub fn source_in<'a>(&self, root: &'a Node) -> Option<&'a str> {
        self.paths.iter().find_map(|path| match &at_path(root, path)?.content {
            Content::Source { source, .. } => Some(source.as_str()),
            _ => None,
        })
    }

    pub fn assign(&self, root: &mut Node, source: &str) {
        for path in &self.paths {
            let mut parts = path.split('/');
            if parts.next() != Some(&root.id) { continue; }
            if let Some(node) = parts.try_fold(&mut *root, |n, id| n.children.iter_mut().find(|c| c.id == id)) {
                if let Content::Source { source: current, .. } = &mut node.content {
                    source.clone_into(current);
                }
            }
        }
    }
}

impl Set {
    pub fn camera_role_for_path(&self, path: &str) -> Option<(&Id, &CameraRole)> {
        self.camera_roles.iter().find(|(_, role)| role.paths.contains(path))
    }

    pub fn check_camera_roles(&self) -> Result<(), String> {
        if self.camera_roles.len() > 32 { return Err("too many camera roles".into()); }
        let mut used = BTreeSet::new();
        for (id, role) in &self.camera_roles {
            if !crate::validate::valid_id(id) || role.label.trim().is_empty() || role.label.len() > 128
                || role.paths.is_empty() || role.paths.len() > 64 {
                return Err(format!("invalid camera role {id}"));
            }
            for (id, percent) in &role.default_zoom_by_layout {
                if !role.adjustable_zoom || !(100..=300).contains(percent)
                    || !self.layouts.get(id).is_some_and(|layout| layout.orientation == crate::Orientation::Vertical) {
                    return Err(format!("invalid camera zoom default for {id}"));
                }
            }
            for path in &role.paths {
                if !path.split('/').all(crate::validate::valid_id) || !used.insert(path) {
                    return Err(format!("invalid or repeated camera path {path}"));
                }
                let mut found = false;
                for layout in self.layouts.values() {
                    if let Some(node) = at_path(&layout.root, path) {
                        if !matches!(node.content, Content::Source { .. }) {
                            return Err(format!("camera path {path} must target a source"));
                        }
                        found = true;
                    }
                }
                if !found { return Err(format!("missing camera source {path}")); }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_paths_must_be_real_unambiguous_sources() {
        let mut doc = crate::fixture::responsive_layout();
        let set = doc.sets.get_mut("teaching").unwrap();
        let role = CameraRole {
            label: "Presenter".into(), paths: ["root/host".into()].into(),
            adjustable_zoom: true, follow_camera: true, default_zoom_by_layout: Default::default(),
        };
        set.camera_roles.insert("presenter".into(), role.clone());
        assert!(set.check_camera_roles().is_ok());
        let presenter = set.camera_roles.get_mut("presenter").unwrap();
        presenter.default_zoom_by_layout.insert("tall".into(), 180);
        assert!(set.check_camera_roles().is_ok());
        set.camera_roles.get_mut("presenter").unwrap().default_zoom_by_layout.insert("wide".into(), 180);
        assert!(set.check_camera_roles().is_err());
        set.camera_roles.get_mut("presenter").unwrap().default_zoom_by_layout.remove("wide");
        set.camera_roles.insert("other".into(), role);
        assert!(set.check_camera_roles().is_err());
        for path in ["root/missing", "root"] {
            set.camera_roles.get_mut("other").unwrap().paths = [path.into()].into();
            assert!(set.check_camera_roles().is_err());
        }
    }
}

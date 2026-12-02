use super::*;
use producer_production_contract::{Action, Binding, ControlScope, Expr, Layout, Node, Property, Set, Value};

// Authored cue nodes are direct children of the show-cues overlay group.
// Each orientation owns its geometry. A single operator action changes both.
fn layer<'a>(layout: &'a Layout, cue: &str) -> Option<&'a Node> {
    layout.root.children.iter().find(|n| n.id == "show-cues")?
        .children.iter().find(|n| n.id == cue)
}

fn visible(node: &Node) -> Option<bool> {
    match node.bindings.iter().find(|b| b.property == Property::Visibility) {
        None => Some(true),
        Some(Binding { expression: Expr::Literal { value: Value::Bool(value) }, .. }) => Some(*value),
        _ => None,
    }
}

fn cue_state(set: &Set, cue: &str) -> Option<bool> {
    let mut any_visible = false;
    if set.layouts.is_empty() { return None; }
    for layout in set.layouts.values() {
        any_visible |= visible(layer(layout, cue)?)?;
    }
    Some(any_visible)
}

fn set_visible(set: &mut Set, cue: &str, show: bool) -> Option<()> {
    cue_state(set, cue)?;
    for layout in set.layouts.values_mut() {
        let group = layout.root.children.iter_mut().find(|n| n.id == "show-cues")?;
        let node = group.children.iter_mut().find(|n| n.id == cue)?;
        node.bindings.retain(|b| b.property != Property::Visibility);
        node.bindings.push(Binding {
            property: Property::Visibility,
            expression: Expr::Literal { value: Value::Bool(show) },
        });
    }
    Some(())
}

pub(super) fn section(owner: &str, set: &Set, on_output: bool) -> Option<El> {
    let mut list = col().gap(4.).child(title("Show cues", 12., 600., TEXT));
    let mut found = false;
    for control in &set.controls {
        if !matches!(control.scope, ControlScope::EntireSet) { continue; }
        let Some([Action::EmitCue { cue }]) = set.actions.get(&control.action).map(Vec::as_slice) else { continue };
        let Some(shown) = cue_state(set, cue) else { continue };
        let cue_id = cue.clone();
        let set_id = owner.to_owned();
        let take = button(format!("show-cue-{}", control.id), if shown { "Clear" } else { "Show" }, shown, move |s| {
            let Some(live) = &s.live else { return };
            let snap = &live.snapshot;
            if snap.project.mounted_set.as_ref() != Some(&set_id) || !matches!(snap.program_kind.as_str(), "show" | "set") { return; }
            let Some(expected) = snap.project.production.sets.get(&set_id) else { return };
            if cue_state(expected, &cue_id) != Some(shown) { return; }
            let mut draft = expected.clone();
            if set_visible(&mut draft, &cue_id, !shown).is_none() { return; }
            s.send(RoomCommand::SetEditSave {
                id: set_id.clone(), expected: expected.clone(), draft, layout: None,
            });
        }).disabled(!on_output);
        list = list.child(row().items_center().gap(5.)
            .child(title(control.label.clone(), 12., 550., if shown { MINT } else { TEXT }).min_w(0.).grow(1.))
            .child(take));
        found = true;
    }
    found.then_some(list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cue_survives_clear_and_preserves_the_camera_across_layouts() {
        let card = json!({"id":"christmas","content":{"kind":"group"},"children":[
            {"id":"host","content":{"kind":"source","source":"camera","fit":"cover"}}
        ]});
        let root = json!({"id":"stage","content":{"kind":"group"},"children":[
            {"id":"show-cues","content":{"kind":"group"},"children":[card]}
        ]});
        let mut set: Set = serde_json::from_value(json!({"layouts":{
            "portrait":{"orientation":"vertical","width":1080,"height":1920,"root":root},
            "wide":{"orientation":"landscape","width":1920,"height":1080,"root":root}
        }})).unwrap();
        for show in [false, true, false] {
            set_visible(&mut set, "christmas", show).unwrap();
            assert_eq!(cue_state(&set, "christmas"), Some(show));
            for layout in set.layouts.values() {
                assert_eq!(layer(layout, "christmas").unwrap().children[0].id, "host");
            }
        }
    }
}

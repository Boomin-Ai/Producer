//! Export the two legacy AIC question lines as ordinary, editable controller fields.
use producer_production_contract::{
    controller::{FieldBinding, FieldProperty}, Content, ControllerField, ControllerSection,
    FieldInput, Node, Set,
};

pub(super) fn declare_questions(set: &mut Set) {
    if !set.controller.is_empty() { return; }
    let mut fields = Vec::new();
    for (id, label) in [("question-line-1", "First line"), ("question-line-2", "Second line")] {
        let mut bindings = Vec::new();
        let mut default = None;
        for (layout_id, layout) in &set.layouts {
            let Some((path, text)) = question_path(&layout.root, id, "") else { continue; };
            // The existing operator editor takes its two lines from the portrait layout.
            if default.is_none() || layout.orientation == producer_production_contract::Orientation::Vertical {
                default = Some(text.to_owned());
            }
            bindings.push(FieldBinding { path, layouts: vec![layout_id.clone()], property: FieldProperty::Text });
        }
        let Some(default) = default else { return; };
        fields.push((id.to_owned(), ControllerField { label: label.into(), input: FieldInput::Text { default }, bindings }));
    }
    set.controller.sections.push(ControllerSection {
        id: "qa-copy".into(), label: "Q&A question".into(), collapsed: false,
        controls: fields.iter().map(|(id, _)| id.clone()).collect(),
    });
    set.controller.fields.extend(fields);
    producer_production_contract::controller::apply_controller(set, None);
}

fn question_path<'a>(node: &'a Node, line: &str, prefix: &str) -> Option<(String, &'a str)> {
    for child in &node.children {
        let path = if prefix.is_empty() { child.id.clone() } else { format!("{prefix}/{}", child.id) };
        if node.id == "qa-question-card" && child.id == line {
            if let Content::Text { value, .. } = &child.content { return Some((path, value)); }
        }
        if let Some(found) = question_path(child, line, &path) { return Some(found); }
    }
    None
}

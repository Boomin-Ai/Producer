//! Portable operator controls. Presentation order is independent of field identity.
use crate::{Content, Id, Node, Set, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetController {
    #[serde(default)]
    pub fields: BTreeMap<Id, ControllerField>,
    #[serde(default)]
    pub sections: Vec<ControllerSection>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all="camelCase")]
pub struct ControllerSection {
    pub id: Id,
    pub label: String,
    #[serde(default)]
    pub collapsed: bool,
    pub controls: Vec<Id>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ControllerField {
    pub label: String,
    pub input: FieldInput,
    #[serde(default)]
    pub bindings: Vec<FieldBinding>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag="kind", rename_all="camelCase", deny_unknown_fields)]
pub enum FieldInput {
    Text { default: String },
    Slider { min: f64, max: f64, default: f64 },
    /// The zero-based index is the cue and fragment value, independent of copy.
    Choice { options: Vec<String>, default: u8 },
    /// Two normalized values on a single pad. Reference the companion slider
    /// by stable id so each axis remains individually addressable in a graph.
    Position { vertical: Id, default: f64 },
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FieldBinding {
    /// Relative to the layout root. Omit layouts to match across outputs and looks.
    pub path: String,
    #[serde(default)]
    pub layouts: Vec<Id>,
    pub property: FieldProperty,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all="camelCase")]
pub enum FieldProperty { Text, FontSize }

impl FieldInput {
    pub fn default_value(&self) -> Value {
        match self {
            Self::Text { default } => Value::Text(default.clone()),
            Self::Slider { default, .. } | Self::Position { default, .. } => Value::Number(*default),
            Self::Choice { default, .. } => Value::Number(f64::from(*default)),
        }
    }
    pub fn accepts(&self, value: &Value) -> bool {
        match (self, value) {
            (Self::Text { .. }, Value::Text(s)) => s.len() <= crate::STRING_BYTES,
            (Self::Slider { min, max, .. }, Value::Number(n)) =>
                min.is_finite() && max.is_finite() && min < max && (*min..=*max).contains(n),
            (Self::Position { .. }, Value::Number(n)) => (0.0..=1.0).contains(n),
            (Self::Choice { options, .. }, Value::Number(n)) =>
                n.fract() == 0. && (0.0..options.len() as f64).contains(n),
            _ => false,
        }
    }
}

impl SetController {
    pub fn is_empty(&self) -> bool { self.fields.is_empty() && self.sections.is_empty() }

    pub fn check(&self, set: &Set) -> Result<(), String> {
        let label_ok = |label: &str| !label.trim().is_empty() && label.len() <= 128;
        if self.sections.len() > 64 || self.fields.len() > 256 { return Err("controller budget exceeded".into()); }
        let mut sections = BTreeSet::new();
        let mut placed = BTreeSet::new();
        for section in &self.sections {
            if !crate::validate::valid_id(&section.id) || !sections.insert(&section.id) || !label_ok(&section.label) {
                return Err(format!("invalid or duplicate controller section {}", section.id));
            }
            for id in &section.controls {
                if !self.fields.contains_key(id) || !placed.insert(id) { return Err(format!("unknown or repeated controller field {id}")); }
            }
        }
        let mut occupied = BTreeSet::new();
        let mut verticals = BTreeSet::new();
        for (id, field) in &self.fields {
            if !crate::validate::valid_id(id) || !label_ok(&field.label) || !field.input.accepts(&field.input.default_value()) || field.bindings.len() > 64 {
                return Err(format!("invalid controller field {id}"));
            }
            match &field.input {
                FieldInput::Choice { options, .. } => {
                    let mut labels = BTreeSet::new();
                    if !(2..=12).contains(&options.len()) ||
                        options.iter().any(|s| !label_ok(s) || !labels.insert(s.trim())) {
                        return Err(format!("invalid controller options on {id}"));
                    }
                }
                FieldInput::Position { vertical, .. } => {
                    let companion = self.fields.get(vertical).is_some_and(|axis| {
                        matches!(&axis.input, FieldInput::Slider { min, max, .. } if *min == 0. && *max == 1.)
                            && axis.bindings.is_empty()
                    });
                    let paired = self.sections.iter().any(|s|
                        s.controls.contains(id) && s.controls.contains(vertical));
                    if !companion || !paired || !verticals.insert(vertical) {
                        return Err(format!("position {id} needs a unique vertical slider from 0 to 1 in its section"));
                    }
                }
                _ => {}
            }
            for b in &field.bindings {
                if !b.path.split('/').all(crate::validate::valid_id) || b.layouts.iter().any(|name| !set.layouts.contains_key(name)) {
                    return Err(format!("invalid binding path or layout on {id}"));
                }
                let mut found = false;
                for (name, layout) in &set.layouts {
                    if !b.layouts.is_empty() && !b.layouts.contains(name) { continue; }
                    let node = b.path.split('/').try_fold(&layout.root, |n, part| n.children.iter().find(|c| c.id == part));
                    let Some(node) = node else {
                        if !b.layouts.is_empty() { return Err(format!("missing {} in {name}", b.path)); }
                        continue;
                    };
                    found = true;
                    let text = matches!(node.content, Content::Text { .. });
                    let style = node.style.as_ref().and_then(|s| s.text.as_ref());
                    let ok = match (&field.input, b.property) {
                        (FieldInput::Text { .. }, FieldProperty::Text) => text && style.is_none_or(|s| s.field.is_none()),
                        (FieldInput::Slider { min, max, .. }, FieldProperty::FontSize) => text && style.is_some() && *min >= 6. && *max <= 512.,
                        _ => false,
                    };
                    if !ok || !occupied.insert((name, &b.path, b.property)) { return Err(format!("incompatible or duplicate binding on {id} in {name}")); }
                }
                if !found { return Err(format!("no layer matches {} on {id}", b.path)); }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn camera_pad_and_choices_keep_numeric_cue_values() {
        let mut set: Set = serde_json::from_value(json!({
            "layouts": {},
            "controller": {
                "fields": {
                    "left":{"label":"Place","input":{"kind":"position","vertical":"top","default":0.5}},
                    "top":{"label":"Y","input":{"kind":"slider","min":0,"max":1,"default":0.9}},
                    "theme":{"label":"Theme","input":{"kind":"choice","options":["Day","Night"],"default":1}}
                },
                "sections":[{"id":"frame","label":"Frame","controls":["left","top","theme"]}]
            }
        })).unwrap();
        set.controller.check(&set).unwrap();
        let choice = &set.controller.fields["theme"].input;
        assert_eq!(choice.default_value(), Value::Number(1.));
        assert!(choice.accepts(&Value::Number(0.)));
        assert!(!choice.accepts(&Value::Number(0.5)));
        assert!(!choice.accepts(&Value::Number(2.)));
        assert!(!set.controller.fields["left"].input.accepts(&Value::Number(-0.1)));
        let valid = set.controller.clone();
        set.controller.sections[0].controls.remove(1);
        assert!(set.controller.check(&set).is_err());
        set.controller = valid.clone();
        set.controller.fields.get_mut("top").unwrap().input =
            FieldInput::Slider { min: 0., max: 10., default: 0. };
        assert!(set.controller.check(&set).is_err());
        set.controller = valid;
        set.controller.fields.get_mut("theme").unwrap().input =
            FieldInput::Choice { options: vec!["Day".into(), "Day ".into()], default: 0 };
        assert!(set.controller.check(&set).is_err());
    }
}

pub fn apply_controller(set: &mut Set, values: Option<&BTreeMap<Id, Value>>) {
    for (id, field) in &set.controller.fields {
        let default_value = field.input.default_value();
        let value = values.and_then(|v| v.get(id)).filter(|v| field.input.accepts(v)).unwrap_or(&default_value);
        for binding in &field.bindings {
            for (name, layout) in &mut set.layouts {
                if !binding.layouts.is_empty() && !binding.layouts.contains(name) { continue; }
                let node = binding.path.split('/').try_fold(&mut layout.root, |n: &mut Node, part| n.children.iter_mut().find(|c| c.id == part));
                if let Some(node) = node {
                    match (binding.property, value) {
                        (FieldProperty::Text, Value::Text(text)) => if let Content::Text { value, .. } = &mut node.content { value.clone_from(text); },
                        (FieldProperty::FontSize, Value::Number(size)) => if let Some(style) = node.style.as_mut().and_then(|s| s.text.as_mut()) { style.font_size = *size; },
                        _ => {}
                    }
                }
            }
        }
    }
}

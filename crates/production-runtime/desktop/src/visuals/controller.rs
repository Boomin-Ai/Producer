//! Resolve operator fields on the control worker. Each pass gets a prepared
//! vec4, so the frame thread never reads a project or string field map.
use super::{RoomProject, Visuals};
use crate::platform::GraphParams;
use anyhow::Result;
use producer_production_contract::Value;
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct Binding {
    slot: u32,
    fields: [Option<String>; 4],
    pub(super) values: [f32; 4],
}

fn number(project: &RoomProject, id: &str) -> Option<f32> {
    let field = project
        .production
        .sets
        .get(&project.scene)?
        .controller
        .fields
        .get(id)?;
    let Value::Number(default) = field.input.default_value() else {
        return None;
    };
    if !(default as f32).is_finite() {
        return None;
    }
    let Some(value @ Value::Number(value_num)) = project
        .controller_values
        .get(&project.scene)
        .and_then(|m| m.get(id))
    else {
        return Some(default as f32);
    };
    let n = *value_num as f32;
    Some(if n.is_finite() && field.input.accepts(value) {
        n
    } else {
        default as f32
    })
}

impl Binding {
    pub(super) fn new(
        project: &RoomProject,
        slot: u32,
        names: &[Option<String>; 4],
        mut values: [f32; 4],
    ) -> Option<Self> {
        let fields: [Option<String>; 4] = std::array::from_fn(|i| {
            let field = names[i].as_ref()?;
            values[i] = number(project, field)?;
            Some(field.clone())
        });
        fields.iter().any(Option::is_some).then_some(Self {
            slot,
            fields,
            values,
        })
    }

    fn change(&self, project: &RoomProject) -> Option<GraphParams> {
        let values = std::array::from_fn(|i| {
            self.fields[i]
                .as_ref()
                .and_then(|id| number(project, id))
                .unwrap_or(self.values[i])
        });
        (values != self.values).then_some(GraphParams {
            slot: self.slot,
            values,
        })
    }
}

impl Visuals {
    pub(super) fn with_controls(self: &Arc<Self>, project: &RoomProject) -> Result<Arc<Self>> {
        let updates: Vec<_> = self
            .bindings
            .iter()
            .filter_map(|b| b.change(project))
            .collect();
        // Scheduled layouts have independent native descriptor tables. Refresh
        // those too, otherwise a layout cut could revert an operator edit.
        let mut schedule = self.schedule.clone();
        let mut host_shots = self.host_shots.clone();
        let mut changed = !updates.is_empty();
        for other in host_shots
            .iter_mut()
            .chain(schedule.iter_mut().map(|(_, view)| view))
            .flatten()
        {
            let next = other.with_controls(project)?;
            changed |= !Arc::ptr_eq(other, &next);
            *other = next;
        }
        if !changed {
            return Ok(self.clone());
        }

        let mut bindings = self.bindings.clone();
        for change in &updates {
            if let Some(b) = bindings.iter_mut().find(|b| b.slot == change.slot) {
                b.values = change.values;
            }
        }
        Ok(Arc::new(Self {
            text: self.text.with_params(&updates)?,
            shared: self.shared.clone(),
            bindings,
            schedule,
            host_shots,
        }))
    }
}

#[test]
fn controller_uniforms_resolve_per_pass_and_preserve_unbound_values() {
    use serde_json::json;
    let mut p = RoomProject::demo();
    let key = p.scene.clone();
    p.production.sets.get_mut(&key).unwrap().controller = serde_json::from_value(json!({
        "fields": {
            "theme":{"label":"Theme","input":{"kind":"choice","options":["Day","Night"],"default":1}},
            "size":{"label":"Size","input":{"kind":"slider","min":0,"max":1,"default":0.75}}
        }
    })).unwrap();
    let names = [
        Some("theme".into()),
        None,
        Some("size".into()),
        Some("wind".into()),
    ];
    let pass = Binding::new(&p, 5, &names, [0., 7., 0., 6.]).unwrap();
    assert_eq!(pass.values, [1., 7., 0.75, 6.]);
    assert!(pass.change(&p).is_none());
    p.controller_values.insert(
        key.clone(),
        [
            ("theme".into(), Value::Number(0.)),
            ("size".into(), Value::Number(0.25)),
        ]
        .into(),
    );
    let change = pass.change(&p).unwrap();
    assert_eq!(change.slot, 5);
    assert_eq!(change.values, [0., 7., 0.25, 6.]);
    p.controller_values
        .get_mut(&key)
        .unwrap()
        .insert("theme".into(), Value::Number(0.1));
    assert_eq!(pass.change(&p).unwrap().values[0], 1.);
}

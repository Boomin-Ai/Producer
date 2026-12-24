//! Validate a whole operator gesture before changing either output. The named
//! X and Y fields remain ordinary numeric values in cues and saved revisions.
use super::{RoomCommand, RoomProject};
use anyhow::{bail, ensure, Context, Result};
use producer_production_contract::{FieldInput, SetController, Value};

pub(super) fn preview(command: &RoomCommand) -> bool {
    matches!(
        command,
        RoomCommand::ControllerScrub { .. } | RoomCommand::ControllerPosition { preview: true, .. }
    )
}

pub(super) struct Edit(Vec<(String, Value)>);

impl Edit {
    pub(super) fn new(spec: &SetController, command: &RoomCommand) -> Result<Self> {
        let get = |id: &str| {
            spec.fields
                .get(id)
                .context("Controller field no longer exists")
        };
        let changes = match command {
            RoomCommand::ControllerValue { field, value, .. }
            | RoomCommand::ControllerScrub { field, value, .. } => {
                vec![(field.clone(), value.clone())]
            }
            RoomCommand::ControllerPosition { field, x, y, .. } => {
                let FieldInput::Position { vertical, .. } = &get(field)?.input else {
                    bail!("Expected a position control for {field}");
                };
                vec![
                    (field.clone(), Value::Number(*x)),
                    (vertical.clone(), Value::Number(*y)),
                ]
            }
            _ => bail!("Expected a Set control"),
        };
        for (id, value) in &changes {
            ensure!(get(id)?.input.accepts(value), "Invalid value for {id}");
        }
        Ok(Self(changes))
    }

    pub(super) fn compatible(&self, draft: &SetController, program: &SetController) -> bool {
        self.0
            .iter()
            .all(|(id, _)| draft.fields.get(id) == program.fields.get(id))
    }

    pub(super) fn changed(&self, project: &RoomProject, set: &str) -> bool {
        let saved = project.controller_values.get(set);
        self.0
            .iter()
            .any(|(id, value)| saved.and_then(|m| m.get(id)) != Some(value))
    }

    pub(super) fn apply(&self, project: &mut RoomProject, set: &str) {
        project
            .controller_values
            .entry(set.to_owned())
            .or_default()
            .extend(self.0.iter().cloned());
    }
}

#[test]
fn controller_position_admits_both_coordinates_or_neither() {
    let mut project = RoomProject::demo();
    let panel: SetController = serde_json::from_value(serde_json::json!({
        "fields":{
            "place":{"label":"Camera","input":{"kind":"position","vertical":"down","default":1.}},
            "down":{"label":"Top","input":{"kind":"slider","min":0,"max":1,"default":0.}}
        },
        "sections":[{"id":"camera","label":"Camera","controls":["place","down"]}]
    }))
    .unwrap();
    let position = |y| RoomCommand::ControllerPosition {
        set: "sample".into(),
        field: "place".into(),
        x: 0.125,
        y,
        preview: false,
    };
    assert!(Edit::new(&panel, &position(2.)).is_err());
    assert!(Edit::new(&panel, &position(f64::NAN)).is_err());
    let edit = Edit::new(&panel, &position(0.75)).unwrap();
    assert!(edit.changed(&project, "sample"));
    edit.apply(&mut project, "sample");
    assert_eq!(
        project.controller_values["sample"]["place"],
        Value::Number(0.125)
    );
    assert_eq!(
        project.controller_values["sample"]["down"],
        Value::Number(0.75)
    );
    assert!(!edit.changed(&project, "sample"));
    let mut previous = panel.clone();
    previous.fields.remove("down");
    assert!(!edit.compatible(&panel, &previous));
}

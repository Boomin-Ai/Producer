//! Last-pass reachability on the validated ordered render graph. Fragment code
//! is opaque here, so keep all its bindings. A geometry slot can only be read
//! by a material's video or reflection (including diffuse spill). A dormant
//! input is left unbound rather than renumbering the other material slots.
use producer_production_contract::{GraphInput, GraphPass};
use std::collections::HashSet;

pub(super) fn reads(pass: &GraphPass, index: usize) -> bool {
    let GraphPass::Geometry { scene, .. } = pass else {
        return true;
    };
    scene.objects.iter().any(|object| {
        object.input.map(usize::from) == Some(index)
            || object
                .reflection
                .as_ref()
                .is_some_and(|r| usize::from(r.input) == index)
    })
}

pub(super) fn required(passes: &[GraphPass]) -> Vec<bool> {
    let mut live = vec![false; passes.len()];
    let mut dependencies = HashSet::new();
    for (i, pass) in passes.iter().enumerate().rev() {
        let id = match pass {
            GraphPass::Geometry { id, .. }
            | GraphPass::Fragment { id, .. }
            | GraphPass::Composite { id } => id,
        };
        if i + 1 != passes.len() && !dependencies.contains(id.as_str()) {
            continue;
        }
        live[i] = true;
        for (slot, input) in pass.inputs().iter().enumerate() {
            if let GraphInput::Pass { id } = input {
                if reads(pass, slot) {
                    dependencies.insert(id.as_str());
                }
            }
        }
    }
    live
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture(input: Option<u8>, reflection: Option<u8>) -> Vec<GraphPass> {
        serde_json::from_value(json!([
            {"kind":"fragment","id":"source","shader":"return vec4<f32>(1.);"},
            {"kind":"fragment","id":"surface","shader":"return vec4<f32>(1.);",
                "inputs":[{"kind":"pass","id":"source"}]},
            {"kind":"geometry","id":"terrain",
                "inputs":[{"kind":"source","id":"camera"},{"kind":"pass","id":"surface"}],
                "scene":{"objects":[{"id":"pool","mesh":"panel","position":[0,0,0],"scale":[1,1,1],
                    "rotation":[0,0,0],"color":[1,1,1],"roughness":0.5,"metallic":1,
                    "input":input,"reflection":reflection.map(|slot|json!({"input":slot,"strength":0.8}))}],
                    "camera":[],"lightDirection":[1,1,1],"lightColor":[1,1,1],"ambient":[0,0,0]}},
            {"kind":"fragment","id":"composite","shader":"return vec4<f32>(1.);",
                "inputs":[{"kind":"pass","id":"terrain"}]}
        ])).unwrap()
    }

    #[test]
    fn preserves_textured_or_reflected_surfaces_and_all_their_dependencies() {
        for (video, reflection) in [(Some(1), None), (None, Some(1)), (Some(0), Some(1))] {
            assert_eq!(required(&fixture(video, reflection)), [true; 4]);
        }
        assert_eq!(
            required(&fixture(Some(0), None)),
            [false, false, true, true]
        );
        assert_eq!(required(&fixture(None, None)), [false, false, true, true]);
    }

    #[test]
    fn preserves_shared_inputs_consumed_by_a_later_shader() {
        let mut passes = fixture(None, None);
        if let GraphPass::Fragment { inputs, .. } = &mut passes[3] {
            inputs.push(GraphInput::Pass {
                id: "surface".into(),
            });
        }
        assert_eq!(required(&passes), [true; 4]);
        assert!(!reads(&passes[2], 1));
    }
}

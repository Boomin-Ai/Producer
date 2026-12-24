//! The compact stageLook uniform is shared by both outputs of a layout.
//! Its components are key intensity, color mix, reveal amount and card index.
use super::{RoomProject, SetLayoutPair};
use producer_production_contract::{GraphPass, Set};

pub type StageLook = [f32; 4];
pub const STAGE_LOOK_HOME: StageLook = [1., 0., 0., 0.];

pub fn valid_stage_look([key, color, reveal, card]: StageLook) -> bool {
    (0.0..=2.0).contains(&key)
        && (0.0..=1.0).contains(&color)
        && (0.0..=1.0).contains(&reveal)
        && (0.0..=5.0).contains(&card)
        && card.fract() == 0.
}

impl SetLayoutPair {
    pub fn supports_stage_look(&self, set: &Set) -> bool {
        if !self.exists_in(set) {
            return false;
        }
        crate::post_carousel::for_pair(set, self).is_some() || self.ids().into_iter()
            .filter_map(|id| set.graphs.get(set.output_graphs.get(id)?))
            .flat_map(|graph| &graph.passes)
            .any(|pass| matches!(pass, GraphPass::Fragment { shader, .. } if shader.contains("frame.stageLook")))
    }
}

impl RoomProject {
    pub fn stage_look(&self, set: &str, layout: &SetLayoutPair) -> Option<StageLook> {
        if !layout.supports_stage_look(self.production.sets.get(set)?) {
            return None;
        }
        Some(
            self.stage_looks
                .get(set)
                .and_then(|m| m.get(&layout.landscape))
                .copied()
                .unwrap_or(STAGE_LOOK_HOME),
        )
    }

    pub(crate) fn restore_stage_look(
        &mut self,
        set: &str,
        layout: &SetLayoutPair,
        look: Option<StageLook>,
    ) {
        if let Some(look) = look {
            self.stage_looks
                .entry(set.into())
                .or_default()
                .insert(layout.landscape.clone(), look);
        } else if let Some(views) = self.stage_looks.get_mut(set) {
            views.remove(&layout.landscape);
            if views.is_empty() {
                self.stage_looks.remove(set);
            }
        }
    }
}

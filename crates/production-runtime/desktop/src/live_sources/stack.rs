//! Unmounted Studio scenes only. Positions and grades follow input IDs.
//! Index 1 is frontmost, while the compositor and pointer dispatch paint back first.
use super::{Draw, FrameEdits, OutputSize};
use crate::{engine::{monitor_taps::source_slot, Snapshot}, model::RoomProject, platform::Frame};
use anyhow::{ensure, Result};
use std::sync::Arc;

impl Snapshot {
    pub(crate) fn can_stack_sources(&self) -> bool {
        !self.previewing && !self.edit_on_output && self.project.mounted_set.is_none()
            && matches!(self.program_kind.as_str(), "room" | "set")
    }
}

impl RoomProject {
    pub(crate) fn source_stack(&self) -> Vec<String> {
        let mut ids: Vec<_> = self.lanes.iter()
            .filter(|lane| lane.kind == "video" && source_slot(self, &lane.source).is_some())
            .map(|lane| lane.source.clone()).collect();
        // Legacy rooms paint the host over the insert over the screen.
        let saved = self.room_scenes.get(&self.active_scene).map(|s| s.source_order.as_slice()).unwrap_or_default();
        ids.sort_by_key(|id| saved.iter().position(|key| key == id).unwrap_or_else(|| {
            saved.len() + match id.as_str() {
                "camera" => 1, "movie" => 2, "screen" => 3, _ => 0,
            }
        }));
        ids.dedup();
        ids
    }

    pub(crate) fn reorder_sources(&mut self, scene: &str, before: Vec<String>, after: Vec<String>) -> Result<bool> {
        ensure!(self.mounted_set.is_none() && self.active_scene == scene && self.source_stack() == before,
            "The scene or sources changed. Drag again.");
        ensure!(before.len() == after.len() && before.iter().all(|id| after.contains(id)),
            "The new order must contain every video source once");
        if before == after { return Ok(false); }
        self.remember_scene_set();
        let target = self.room_scenes.get_mut(scene).ok_or_else(|| anyhow::anyhow!("Unknown scene"))?;
        target.source_order = after;
        Ok(true)
    }
}

pub(crate) struct Stack {
    rank: [usize; 8],
    cameras: Vec<(usize, [Arc<str>; 2])>,
}

impl Stack {
    pub(crate) fn new(project: &RoomProject) -> Self {
        let mut stack = Self { rank: [0; 8], cameras: Vec::new() };
        if project.mounted_set.is_some() { return stack; }
        for (i, id) in project.source_stack().iter().enumerate() {
            if let Some(slot) = source_slot(project, id) {
                stack.rank[slot] = stack.rank.len().saturating_sub(i);
                if slot >= 4 && project.inputs.get(id).is_some_and(|b| b.kind == "camera") {
                    stack.cameras.push((slot, std::array::from_fn(|out| format!("{out}/studio/{id}").into())));
                }
            }
        }
        stack
    }

    pub(crate) fn compose(&self, output: usize, size: OutputSize, frames: &[Option<Arc<Frame>>; 8],
        active: &[bool; 8], edits: &mut FrameEdits, draws: &mut Vec<Draw>) {
        // A legacy bare layout has only one camera node. Give additional
        // connected cameras stable, independently frameable inset locations.
        for (slot, paths) in &self.cameras {
            let Some(frame) = &frames[*slot] else { continue };
            if !active[*slot] || draws.iter().any(|d| d.kind == 1 && d.source as usize == *slot) { continue; }
            let index = slot - 4;
            let rect = [0.03 + 0.32 * (index % 2) as f32, 0.035 + 0.34 * (index / 2) as f32, 0.29, 0.30];
            let mut d = Draw::solid(rect, [1.; 4]);
            d.kind = 1;
            d.source = *slot as u32;
            d.metrics = [0., rect[2] * size.width as f32, rect[3] * size.height as f32, 0.];
            crate::visuals::fit_source(&mut d, Some(producer_production_contract::Fit::Contain), frame.width, frame.height, size);
            edits.apply(output, size, &paths[output], frame.width as f32 / frame.height.max(1) as f32, &mut d);
            draws.push(d);
        }
        self.sort(output, edits, draws);
    }

    fn sort(&self, output: usize, edits: &mut FrameEdits, draws: &mut [Draw]) {
        // Stable insertion across just the video slots. No allocations, no
        // texture copies and no movement of fills or other paint operations.
        let rank = |d: &Draw| if d.kind == 1 {
            self.rank.get(d.source as usize).copied().unwrap_or(0)
        } else { 0 };
        for i in 1..draws.len() {
            let key = rank(&draws[i]);
            if key == 0 { continue; }
            let mut pos = i;
            for j in (0..i).rev() {
                let prev = rank(&draws[j]);
                if prev == 0 { continue; }
                if prev <= key { break; }
                draws.swap(j, pos);
                pos = j;
            }
        }
        let start = edits.hits.partition_point(|hit| hit.target.output < output);
        edits.hits[start..].sort_by_key(|hit| self.rank.get(hit.source).copied().unwrap_or(0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stack_is_scene_local_persistent_and_fenced() {
        let mut p = RoomProject::demo();
        p.mounted_set = None;
        p.remember_scene_set();
        let scene = p.active_scene.clone();
        let first = p.source_stack();
        assert_eq!(first, ["camera","movie","screen"]);
        let mut next = first.clone();
        next.reverse();
        let other = p.add_scene().unwrap();
        p.select_scene(&other).unwrap();
        assert!(p.reorder_sources(&scene, first.clone(), next.clone()).is_err());
        assert!(p.reorder_sources(&other, first.clone(), vec!["screen".into();3]).is_err());
        p.reorder_sources(&other, first.clone(), next.clone()).unwrap();
        let mut p: RoomProject = serde_json::from_value(serde_json::to_value(p).unwrap()).unwrap();
        assert_eq!(p.source_stack(), next);
        p.select_scene(&scene).unwrap();
        assert_eq!(p.source_stack(), first);
        p.mounted_set = Some("studio".into());
        assert!(p.reorder_sources(&scene, first, next).is_err());
    }

    #[test]
    fn picture_and_hit_order_match_in_both_outputs() {
        let mut p = RoomProject::demo();
        p.mounted_set = None;
        p.remember_scene_set();
        let scene = p.active_scene.clone();
        p.reorder_sources(&scene, p.source_stack(), vec!["screen".into(), "camera".into(), "movie".into()]).unwrap();
        let stack = Stack::new(&p);
        let mut edits = FrameEdits::default();
        for (output, size) in [p.canvas.landscape, p.canvas.vertical].into_iter().enumerate() {
            let mut draws = vec![];
            for slot in [0,1,2] {
                let mut d = Draw::solid([0.,0.,1.,1.],[1.;4]);
                d.kind = 1;
                d.source = slot;
                edits.apply(output, size, &"path".into(), 1., &mut d);
                draws.push(d);
            }
            draws.insert(1, Draw::solid([0.;4],[0.;4]));
            stack.sort(output, &mut edits, &mut draws);
            assert_ne!(draws[1].kind, 1);
            assert_eq!(draws.iter().filter(|d| d.kind == 1).map(|d| d.source).collect::<Vec<_>>(), [2,0,1]);
        }
        assert_eq!(edits.hits.iter().map(|h| h.source).collect::<Vec<_>>(), [2,0,1,2,0,1]);
    }
}

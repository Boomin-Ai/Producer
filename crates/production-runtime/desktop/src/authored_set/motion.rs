//! A station mark is a finite loop of typed editorial compositions. The
//! editable source stays with the authored design. Only validated samples
//! reach the same Metal pass used by confirmed timeline graphics.
use crate::{
    model::RoomProject,
    render_graph::composition::{self, Frame},
};
use anyhow::{ensure, Context, Result};
use producer_production_contract::editorial::{Edit, Title};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Local rehearsal relationship only. A portable Set or a clone never inherits it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Link {
    pub set: String,
    pub project: String,
    pub tab: String,
}

impl Link {
    /// The compiled layout contains no badge data. Keep it and every live
    /// controller assignment intact, updating only the verified source track.
    pub(crate) fn refresh(&self, room: &RoomProject, edit: &Edit) -> Result<Option<RoomProject>> {
        ensure!(room.motion_link.as_ref() == Some(self), "Motion link changed");
        let id = &self.set;
        let saved = room.authored_designs.get(id).context("Missing linked design")?;
        let set = room.production.sets.get(id).context("Missing linked set")?;
        saved.verify(id, set)?;
        let track: Track = serde_json::from_value(saved.source["motionBadge"].clone())?;
        let mut cues: Vec<_> = edit.titles.iter()
            .filter(|t| t.style.motion.as_ref().is_some_and(|m| m.composition.is_some()))
            .cloned().collect();
        cues.sort_by_key(|t| t.start);
        let mut frame = 0;
        for cue in &mut cues {
            cue.start = frame;
            frame = cue.end();
        }
        if track.fps == edit.fps && track.cues == cues {
            return Ok(None);
        }
        let next = Track { fps: edit.fps, cues, ..track };
        next.validate()?;
        let mut source = saved.source.clone();
        source["motionBadge"]["fps"] = next.fps.into();
        source["motionBadge"]["cues"] = serde_json::to_value(next.cues)?;
        let mut room = room.clone();
        room.authored_designs.insert(id.clone(), Arc::new(super::SavedDesign::new(source, set)?));
        Ok(Some(room))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Track {
    fps: u32,
    cues: Vec<Title>,
    #[serde(default, rename = "heroLook")]
    pub(super) hero_look: Option<String>,
    #[serde(skip)]
    pub(crate) hero: bool,
}

impl Track {
    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            (1..=64).contains(&self.cues.len()),
            "Use 1 to 64 Motion badge cues"
        );
        let edit = Edit {
            fps: self.fps,
            titles: self.cues.clone(),
            ..Edit::default()
        };
        edit.validate().map_err(anyhow::Error::msg)?;
        let mut next = 0;
        for t in &self.cues {
            let scene =
                t.style.motion.as_ref().filter(|m| {
                    m.composition.is_some() && m.world.is_none() && m.inputs.is_empty()
                });
            ensure!(
                t.start == next && scene.is_some(),
                "Use adjacent native compositions without external media"
            );
            next = t.end();
        }
        Ok(())
    }

    pub(crate) fn sample(&self, seconds: f64, w: u32, h: u32) -> Option<Frame> {
        let index = (seconds * f64::from(self.fps)).round() as u64 % self.cues.last()?.end();
        let title = self
            .cues
            .get(self.cues.partition_point(|cue| cue.end() <= index))?;
        Frame::sample(title, self.fps, index - title.start, w, h).ok()
    }
}

pub(crate) fn digest(project: &RoomProject) -> Option<&str> {
    let design = project.authored_designs.get(&project.scene)?;
    design
        .source
        .get("motionBadge")
        .or_else(|| design.source.get("motionScene"))
        .or_else(|| design.source.get("resonance"))
        .map(|_| design.source_hash.as_str())
}

use crate::render_graph::resonance::Controls;

/// A rehearsal takes its new set immediately, just like the live Take command.
/// A bare mount only prepares the layout and leaves the previous scene selected.
pub(crate) fn take_rehearsal_set(room: &mut RoomProject, id: String) -> Result<()> {
    room.mount_set(Some(id.clone()), None)?;
    room.scene = id;
    Ok(())
}

pub(crate) fn resonance_values(room:&RoomProject)->Option<&serde_json::Value>{
    room.authored_designs.get(&room.scene)?.source.get("resonance").filter(|v| !v.is_null())
}
pub(crate) fn resonance(room:&RoomProject)->Result<Option<Controls>>{
    resonance_values(room).map(|source|{
        let controls:Controls=serde_json::from_value(source.clone())?;
        controls.validate()?;
        Ok(controls)
    }).transpose()
}
pub(crate) fn adjust_stage(room:&mut RoomProject,key:&str,value:f64)->Result<bool>{
    let current=resonance(room)?.context("Select a Resonance set first")?;
    let next=current.edit(key,value)?;
    if next==current{return Ok(false)}
    let id=&room.scene;
    let design=&room.authored_designs[id];
    let compiled=room.production.sets.get(id).context("Missing set")?;
    design.verify(id,compiled)?;
    let mut src=design.source.clone();
    src["resonance"]=serde_json::to_value(next)?;
    room.authored_designs.insert(id.clone(),Arc::new(super::SavedDesign::new(src,compiled)?));
    Ok(true)
}

pub(crate) fn prepare_scene(project: &RoomProject) -> Result<Option<crate::render_graph::procedural::Scene>> {
    let Some(source) = project.authored_designs.get(&project.scene)
        .and_then(|d| d.source.get("motionScene")).filter(|v| !v.is_null()) else {
        return Ok(None)
    };
    let scene: crate::render_graph::procedural::Scene = serde_json::from_value(source.clone())?;
    scene.validate()?;
    Ok(Some(scene))
}

pub(crate) fn prepare(project: &RoomProject) -> Result<Option<Track>> {
    let Some(design) = project.authored_designs.get(&project.scene) else {
        return Ok(None);
    };
    let Some(value) = design.source.get("motionBadge") else {
        return Ok(None);
    };
    let mut track: Track = serde_json::from_value(value.clone())?;
    track.hero = track
        .hero_look
        .as_ref()
        .is_some_and(|id| project.output_layout_pair().landscape == format!("{id}-landscape"));
    track.validate()?;
    composition::prepare_live()?;
    Ok(Some(track))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn fixture() -> serde_json::Value {
        let t = json!({"id":"rim","kind":"title","text":"Live","start":0,"duration":20,
            "style":{"motion":{"design":"composition","composition":{"seed":43,
                "layers":[{"id":"mark","kind":"disc","size":0.11,"color":"#FFE500",
                "keys":[{"at":0,"property":"x","value":0.2},{"at":15,"property":"x","value":0.6}]}]}}}});
        json!({"op":"authorSet","id":"marks","looks":[{"id":"headline","layers":[
            {"id":"host","landscape":[0.5,0,0.5,1],"vertical":[0.5,0,0.5,1],
             "content":{"kind":"source","source":"camera","fit":"cover"}}]}],
            "motionBadge":{"fps":30,"heroLook":"headline","cues":[t]}})
    }

    #[test]
    fn linked_motion_refreshes_only_the_verified_badge() -> Result<()> {
        let mut room = RoomProject::demo();
        let mut design = fixture();
        design["looks"][0]["layers"][0]["content"]["source"] = json!("screen");
        super::super::prepare(&room, design.clone())?.install(&mut room)?;
        let link = Link { set: "marks".into(), project: "project".into(), tab: "tab".into() };
        let first: Title = serde_json::from_value(design["motionBadge"]["cues"][0].clone())?;
        let mut edit = Edit { fps: 30, titles: vec![first.clone()], ..Edit::default() };
        assert!(link.refresh(&room, &edit).is_err());
        design["id"] = json!("other");
        super::super::prepare(&room, design)?.install(&mut room)?;
        room.motion_link = Some(link.clone());
        room.controller_values.entry("marks".into()).or_default()
            .insert("title".into(), producer_production_contract::Value::Text("Operator copy".into()));
        assert!(link.refresh(&room, &edit)?.is_none());

        let mut second = first.clone();
        second.id = "second".into();
        second.duration = 40;
        edit.titles[0].start = 75;
        edit.titles.push(second);
        let next = link.refresh(&room, &edit)?.unwrap();
        let badge = &next.authored_designs["marks"].source["motionBadge"];
        assert_eq!(badge["heroLook"], "headline");
        assert_eq!(badge["cues"][0]["id"], "second");
        assert_eq!(badge["cues"][1]["start"], 40);
        assert_eq!(next.production.sets, room.production.sets);
        assert_eq!(next.controller_values, room.controller_values);
        assert_eq!(next.authored_designs["other"].source, room.authored_designs["other"].source);
        assert_ne!(next.authored_designs["marks"].source_hash, room.authored_designs["marks"].source_hash);
        let reopened: RoomProject = serde_json::from_slice(&serde_json::to_vec(&next)?)?;
        assert!(link.refresh(&reopened, &edit)?.is_none());
        edit.titles.clear();
        assert!(link.refresh(&reopened, &edit).is_err());
        edit.titles.push(first);
        let restored = link.refresh(&reopened, &edit)?.unwrap();
        assert!(link.refresh(&restored, &edit)?.is_none());
        Ok(())
    }

    #[test]
    fn motion_set_replays_the_same_editorial_curves_after_import() -> Result<()> {
        let mut design = fixture();
        let mut room = RoomProject::demo();
        super::super::prepare(&room, design.clone())?.install(&mut room)?;
        room.motion_link = Some(Link { set: "marks".into(), project: "project".into(), tab: "tab".into() });
        let src = tempfile::tempdir()?;
        let dst = tempfile::tempdir()?;
        let pkg = src.path().join("set");
        crate::engine::persist(src.path(), &room)?;
        crate::engine::persist(dst.path(), &RoomProject::demo())?;
        super::super::package::export(src.path(), "marks", &pkg)?;
        super::super::package::import(dst.path(), &pkg, None)?;
        let reopened: RoomProject =
            serde_json::from_slice(&std::fs::read(dst.path().join("room.json"))?)?;
        assert!(reopened.motion_link.is_none());
        let track: Track = serde_json::from_value(
            reopened.authored_designs["marks"].source["motionBadge"].clone(),
        )?;
        for (w, h) in [(1920, 1080), (1080, 1920)] {
            let first = track.sample(0., w, h).unwrap();
            assert_ne!(
                first.layers[0][1],
                track.sample(0.4, w, h).unwrap().layers[0][1]
            );
            assert_eq!(first.layers, track.sample(20. / 30., w, h).unwrap().layers);
        }
        design["motionBadge"]["cues"][0]["start"] = json!(1);
        assert!(super::super::prepare(&RoomProject::demo(), design).is_err());
        Ok(())
    }
}

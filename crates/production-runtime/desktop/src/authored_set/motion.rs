//! A station mark is a finite loop of typed editorial compositions. The
//! editable source stays with the authored design. Only validated samples
//! reach the same Metal pass used by confirmed timeline graphics.
use crate::{
    model::RoomProject,
    render_graph::composition::{self, Frame},
};
use anyhow::{ensure, Context, Result};
use producer_production_contract::{
    editorial::{Edit, Title},
    geometry::GeometryScene,
    GraphClock, GraphPass,
};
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
    /// Apply the confirmed timeline revision to a copy. A bad edit must never
    /// publish just one orientation, or replace the operator's live sources.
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
        let mut geometry = None;
        let mut frame = 0;
        for cue in &mut cues {
            if !track.timed {
                cue.start = frame;
                frame = cue.end();
            }
            let motion = cue.style.motion.as_mut().context("Missing linked composition")?;
            if let Some(scene) = motion.world.take() {
                ensure!(track.geometry_cue.as_ref() == Some(&cue.id) && geometry.is_none(),
                    "The linked stage needs its original geometry cue. Restore that cue or create a new stage.");
                // Input indices refer to live slots. Never copy asset IDs, paths,
                // or device identifiers from the editorial project into a set.
                geometry = Some((scene, motion.inputs.len()));
                motion.inputs.clear();
            }
        }
        ensure!(track.geometry_cue.is_none() || geometry.is_some(),
            "The linked geometry cue was removed. Undo the removal or create a new stage.");
        let duration = track.duration.map(|_| edit.duration());
        let changed = track.fps != edit.fps || track.cues != cues || duration != track.duration;
        let next = Track { fps: edit.fps, cues, duration, ..track };
        if changed {
            next.validate()?;
        }
        let mut source = saved.source.clone();
        let mut room = room.clone();
        if let Some((scene, inputs)) = geometry {
            let look = next.full_look.as_deref().context("Missing linked stage look")?;
            let material = source["looks"].as_array()
                .and_then(|looks| looks.iter().find(|l| l["id"] == look))
                .and_then(|l| l["material"].as_str()).context("Missing linked display")?.to_owned();
            let display = &mut source["materials"][&material];
            let roles: Vec<String> = serde_json::from_value(display["sources"].clone())?;
            ensure!(inputs == roles.len(),
                "Geometry now has {inputs} video inputs. Restore the {} linked slots or create a new stage.", roles.len());
            super::materials::validate_display(&scene, &roles)?;
            if serde_json::from_value::<GeometryScene>(display["scene"].clone())? != scene {
                display["scene"] = serde_json::to_value(&scene)?;
                let compiled = room.production.sets.get_mut(id).context("Missing linked set")?;
                for suffix in ["landscape", "vertical"] {
                    let layout = format!("{look}-{suffix}");
                    let key = compiled.output_graphs.get(&layout)
                        .with_context(|| format!("Missing linked layout {layout}"))?;
                    let graph = compiled.graphs.get_mut(key).context("Missing linked graph")?;
                    ensure!(graph.clock == GraphClock::Timeline, "The linked stage needs the timeline clock");
                    let Some(GraphPass::Geometry { inputs: slots, scene: current, .. }) =
                        graph.passes.first_mut() else { anyhow::bail!("Missing geometry in {layout}") };
                    ensure!(slots.len() == inputs, "The live video slots changed in {layout}");
                    // Both layouts may share a compiled graph. Keep its existing
                    // inputs and downstream passes, replacing only the scene.
                    current.clone_from(&scene);
                }
            } else if !changed {
                return Ok(None);
            }
        } else if !changed {
            return Ok(None);
        }
        source["motionBadge"]["fps"] = next.fps.into();
        source["motionBadge"]["cues"] = serde_json::to_value(next.cues)?;
        if let Some(frames) = duration {
            source["motionBadge"]["duration"] = frames.into();
        }
        let saved = super::SavedDesign::new(source, &room.production.sets[id])?;
        room.authored_designs.insert(id.clone(), Arc::new(saved));
        Ok(Some(room))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Track {
    fps: u32,
    /// Retain original start frames and gaps in the source edit.
    #[serde(default)]
    timed: bool,
    /// Explicit sequence length keeps trailing silence and media-only gaps.
    #[serde(default)]
    duration: Option<u64>,
    /// The stripped cue retains the stage's timing, never its media bindings.
    #[serde(default, rename = "geometryCue")]
    geometry_cue: Option<String>,
    cues: Vec<Title>,
    #[serde(default, rename = "heroLook")]
    pub(super) hero_look: Option<String>,
    /// Full canvas is opt-in for a single look, e.g. a source-free opener.
    #[serde(default, rename = "fullLook")]
    pub(super) full_look: Option<String>,
    #[serde(skip)]
    viewport: Viewport,
}

#[derive(Default, PartialEq, Debug)]
enum Viewport {
    #[default]
    Mark,
    Hero,
    Full,
}

impl Track {
    fn select_viewport(&mut self, landscape: &str) {
        self.viewport = match landscape.strip_suffix("-landscape") {
            Some(id) if self.full_look.as_deref() == Some(id) => Viewport::Full,
            Some(id) if self.hero_look.as_deref() == Some(id) => Viewport::Hero,
            _ => Viewport::Mark,
        };
    }

    // Scale both dimensions identically. The existing Program encoder samples
    // the pass on the target texture, without a second timeline or readback.
    pub(crate) fn divisor(&self) -> u32 {
        match self.viewport {
            Viewport::Full => 1,
            Viewport::Hero => 2,
            Viewport::Mark => 6,
        }
    }

    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            self.full_look.is_none() || self.full_look != self.hero_look,
            "Use different Motion looks for full canvas and hero"
        );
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
        if let Some(id) = &self.geometry_cue {
            ensure!(self.timed && self.full_look.is_some() && self.cues.iter().any(|cue| &cue.id == id),
                "The geometry stage needs a timed cue and full-canvas look");
        }
        if let Some(frames) = self.duration {
            ensure!(self.timed && frames >= edit.duration() && frames <= 86_400 * u64::from(self.fps),
                "Use a timeline duration that contains every cue and is at most 24 hours");
        }
        let layered = self.duration.is_some() || self.geometry_cue.is_some();
        let mut next = 0;
        let mut previous = 0;
        for t in &self.cues {
            ensure!(t.style.motion.as_ref().is_some_and(|m|
                m.composition.is_some() && m.world.is_none() && m.inputs.is_empty()),
                "Use native compositions without external media on the badge track");
            if layered {
                ensure!(t.start >= previous, "Sort linked cues by start frame");
                // The active count can only increase at a start boundary.
                let count: usize = self.active(t.start)
                    .filter_map(|cue| cue.style.motion.as_ref()?.composition.as_ref())
                    .map(|c| c.layers.len()).sum();
                ensure!(count <= 16, "More than 16 Motion layers at frame {}", t.start);
            } else {
                ensure!(t.start == next || self.timed && t.start > next,
                    "Use non-overlapping compositions. Enable timed to keep gaps.");
            }
            previous = t.start;
            next = t.end();
        }
        Ok(())
    }

    pub(super) fn validate_stage(&self, design: &super::Design) -> Result<()> {
        if self.geometry_cue.is_none() { return Ok(()); }
        use super::materials::{Material, Primitive};
        let material = design.looks.iter().find(|l| Some(&l.id) == self.full_look.as_ref())
            .and_then(|l| l.material.as_ref()).context("Missing linked stage material")?;
        ensure!(matches!(design.materials.get(material),
            Some(Material::Native(Primitive::DimensionalDisplay { clock: GraphClock::Timeline, .. }))),
            "Use a dimensionalDisplay driven by the timeline for the geometry cue");
        ensure!(design.looks.iter().filter(|l| l.material.as_ref() == Some(material)).count() == 1,
            "Reserve the linked display material for its paired stage layouts");
        Ok(())
    }

    fn index(&self, seconds: f64) -> Option<u64> {
        let frames = self.duration.or_else(|| self.cues.iter().map(Title::end).max())?;
        ((seconds * f64::from(self.fps)).round() as u64).checked_rem(frames)
    }

    fn active(&self, frame: u64) -> impl Iterator<Item = &Title> {
        self.cues.iter().take_while(move |cue| cue.start <= frame)
            .filter(move |cue| frame < cue.end())
    }

    /// A depth pass plays only during its parent cue. Trim, seek, loop and
    /// reverse seeks all sample the same local frame as the 2D composition.
    pub(crate) fn geometry_seconds(&self, seconds: f64) -> Option<f64> {
        let Some(id) = &self.geometry_cue else { return Some(seconds) };
        if self.viewport != Viewport::Full { return Some(seconds); }
        let frame = self.index(seconds)?;
        let cue = self.active(frame).find(|cue| &cue.id == id)?;
        let offset = cue.style.motion.as_ref()?.offset;
        Some((i128::from(frame - cue.start) + i128::from(offset)).max(0) as f64 / f64::from(self.fps))
    }

    pub(crate) fn sample(&self, seconds: f64, w: u32, h: u32) -> Option<Frame> {
        let index = self.index(seconds)?;
        let mut cues = self.active(index);
        let sample = |cue: &Title| Frame::sample(cue, self.fps, index - cue.start, w, h).ok();
        let mut frame = sample(cues.next()?)?;
        for cue in cues {
            frame.overlay(&sample(cue)?).ok()?;
        }
        Some(frame)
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
    track.select_viewport(project.output_layouts()[0].0);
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
    fn scene_graph_survives_title_set_show_switch_and_reopen() -> Result<()> {
        let key = json!({"seconds":0,"eye":[0,0,3],"target":[0,0,0],"fov":55});
        let mut end = key.clone();
        end["seconds"] = json!(2);
        let scene = json!({
            "camera":[key,end], "lightColor":[1,1,1], "ambient":[0.1,0.2,0.3],
            "lightDirection":[0,0,1],
            "objects":[{"id":"orb","mesh":"sphere","scale":[1,1,1],"rotation":[0,0,0],
                "position":[0,0,0],"color":[0.2,0.5,1],"metallic":0.8,"roughness":0.1}],
            "graph":{"version":1,"duration":2,"looping":true,
                "nodes":[{"id":"beat","op":"sine","cycles":2},
                    {"id":"reverse","op":"invert","a":"beat"}],
                "bindings":[{"signal":"beat","target":"orb","property":"rotateX","from":0,"to":42},
                    {"signal":"reverse","property":"lightBlue","from":0,"to":3}]}
        });
        let mut value = fixture();
        let mut title = value["motionBadge"]["cues"][0].clone();
        title["style"]["motion"]["world"] = scene.clone();
        let edit = Edit {titles:vec![serde_json::from_value(title)?], ..Edit::default()};
        edit.validate().map_err(anyhow::Error::msg)?;
        let authored = edit.titles[0].style.motion.as_ref().unwrap().world.as_ref().unwrap();
        let mut invalid = scene.clone();
        invalid["graph"]["nodes"][1]["a"] = json!("reverse");
        let bad: producer_production_contract::geometry::GeometryScene = serde_json::from_value(invalid)?;
        assert!(!bad.valid(0));
        value["materials"] = json!({"stage":{"kind":"dimensionalDisplay","sources":[],"scene":scene}});
        value["looks"].as_array_mut().unwrap().push(json!({"id":"stage","material":"stage","layers":[]}));
        let mut room = RoomProject::demo();
        super::super::prepare(&room, value)?.install(&mut room)?;
        let show = room.production.shows.get_mut("native-show").unwrap();
        show.set = "marks".into();
        let mut shot = show.segments[0].clone();
        shot.landscape = "headline-landscape".into();
        shot.vertical = "headline-vertical".into();
        show.segments[0] = shot.clone();
        shot.id = "return".into();
        shot.landscape = "stage-landscape".into();
        shot.vertical = "stage-vertical".into();
        show.segments.push(shot);
        for segment in ["return","teaching","return"] {
            room.enter_segment("native-show", segment)?;
            room = serde_json::from_slice(&serde_json::to_vec(&room)?)?;
            room.compile()?;
            let set = &room.production.sets["marks"];
            for layout in room.output_layout_pair().ids() {
                let graph = &set.graphs[&set.output_graphs[layout]];
                if segment == "teaching" {
                    assert!(layout.starts_with("headline-") && graph.is_composite());
                    continue;
                }
                assert!(layout.starts_with("stage-"));
                let producer_production_contract::GraphPass::Geometry {scene,..} = &graph.passes[0]
                    else { panic!("Missing geometry pass") };
                assert_eq!(authored, scene);
            }
        }
        // The layout picker uses smaller private targets than either output.
        let dir = tempfile::tempdir()?;
        for (layout, size) in [("stage-landscape", (288, 162)), ("stage-vertical", (162, 288))] {
            let image = crate::posters::layout_thumbnail(dir.path(), room.clone(), "marks", layout, 288)?;
            assert_eq!(image.dimensions(), size);
            assert!(image.pixels().any(|p| p[2] > 50));
        }
        Ok(())
    }

    #[test]
    fn linked_geometry_updates_a_running_show_and_preserves_both_camera_slots() -> Result<()> {
        let scene = json!({
            "camera":[{"seconds":0,"eye":[0,0,3],"target":[0,0,0],"fov":55},
                {"seconds":2,"eye":[0,0,4],"target":[0,0,0],"fov":45}],
            "lightColor":[1,1,1],"ambient":[0.1,0.2,0.3],"lightDirection":[0,0,1],
            "objects":[{"id":"orb","mesh":"sphere","scale":[1,1,1],"rotation":[0,0,0],
                "position":[0,0,0],"color":[0.2,0.5,1],"metallic":0.8,"roughness":0.1,
                "reflection":{"input":0,"strength":0.8}}]
        });
        let mut design = fixture();
        design["looks"].as_array_mut().unwrap()
            .push(json!({"id":"stage","material":"display","layers":[]}));
        let badge = &mut design["motionBadge"];
        badge["timed"] = json!(true);
        badge["duration"] = json!(30);
        badge["geometryCue"] = json!("rim");
        badge["fullLook"] = json!("stage");
        badge["cues"][0]["start"] = json!(10);
        badge["cues"][0]["style"]["motion"]["offset"] = json!(6);
        let mut title = badge["cues"][0].clone();
        title["style"]["motion"]["world"] = scene.clone();
        title["style"]["motion"]["inputs"] = json!(["editorial-take"]);
        let original = Edit { titles: vec![serde_json::from_value(title)?], ..Edit::default() };
        design["materials"] = json!({"display":{"kind":"dimensionalDisplay",
            "sources":["camera"],"clock":"live","scene":scene}});
        let mut room = RoomProject::demo();
        assert!(super::super::prepare(&room, design.clone()).is_err());
        design["materials"]["display"]["clock"] = json!("timeline");
        super::super::prepare(&room, design)?.install(&mut room)?;
        let show = room.production.shows.get_mut("native-show").unwrap();
        show.set = "marks".into();
        show.segments[0].landscape = "stage-landscape".into();
        show.segments[0].vertical = "stage-vertical".into();
        room.enter_segment("native-show", "teaching")?;
        let link = Link { set: "marks".into(), project: "project".into(), tab: "tab".into() };
        room.motion_link = Some(link.clone());
        assert!(link.refresh(&room, &original)?.is_none());

        let mut edit = original.clone();
        let motion = edit.titles[0].style.motion.as_mut().unwrap();
        let world = motion.world.as_mut().unwrap();
        world.objects[0].roughness = 0.73;
        let mut keys = world.camera.clone();
        keys[1].fov = 72.;
        world.portrait_camera = Some(keys);
        let expected = world.clone();
        let updated = link.refresh(&room, &edit)?.unwrap();
        // A geometry-only edit must publish even if the stripped badge didn't change.
        let reopened: RoomProject = serde_json::from_slice(&serde_json::to_vec(&updated)?)?;
        reopened.compile()?;
        assert!(link.refresh(&reopened, &edit)?.is_none());
        assert!(!serde_json::to_string(&reopened.authored_designs["marks"])?.contains("editorial-take"));
        assert_eq!(reopened.controller_values, room.controller_values);
        let set = &reopened.production.sets["marks"];
        for layout in reopened.output_layout_pair().ids() {
            assert!(layout.starts_with("stage-"));
            let graph = &set.graphs[&set.output_graphs[layout]];
            let GraphPass::Geometry { scene, inputs, .. } = &graph.passes[0] else { panic!() };
            assert_eq!(scene, &expected);
            assert!(matches!(&inputs[0], producer_production_contract::GraphInput::Source { id } if id == "camera"));
        }
        let restored = link.refresh(&reopened, &original)?.unwrap();
        assert_eq!(restored.production.sets, room.production.sets);
        edit.titles[0].style.motion.as_mut().unwrap().inputs.clear();
        assert!(link.refresh(&restored, &edit).is_err());
        edit.titles.clear();
        assert!(link.refresh(&restored, &edit).is_err());
        assert!(link.refresh(&restored, &original)?.is_none());
        Ok(())
    }

    #[test]
    fn timed_geometry_keeps_offsets_gaps_and_overlapping_layer_clocks() -> Result<()> {
        let mut badge = fixture()["motionBadge"].clone();
        badge["timed"] = json!(true);
        badge["duration"] = json!(60);
        badge["geometryCue"] = json!("rim");
        badge["fullLook"] = json!("stage");
        badge["cues"][0]["start"] = json!(10);
        badge["cues"][0]["style"]["motion"]["offset"] = json!(6);
        let mut overlay = badge["cues"][0].clone();
        overlay["id"] = json!("over");
        overlay["start"] = json!(15);
        overlay["style"]["motion"]["offset"] = json!(-2);
        overlay["style"]["motion"]["composition"]["seed"] = json!(4294967295u32);
        badge["cues"].as_array_mut().unwrap().push(overlay.clone());
        let mut track: Track = serde_json::from_value(badge.clone())?;
        track.validate()?;
        track.select_viewport("stage-landscape");
        for (frame, local) in [(9,None), (10,Some(6)), (29,Some(25)), (30,None), (59,None),
                               (60,None), (70,Some(6)), (11,Some(7))] {
            assert_eq!(track.geometry_seconds(frame as f64 / 30.), local.map(|x| x as f64 / 30.));
        }
        for (w,h) in [(160,90), (90,160)] {
            let frame = track.sample(20./30., w, h).unwrap();
            assert_eq!(frame.count, 2);
            assert_eq!(frame.seconds, 16./30.);
            assert_eq!(frame.layers[1][23], 3./30.);
            assert_eq!(frame.layers[1][15], 131071.);
            assert_eq!(frame.layers[1][18], 131070.);
            assert_eq!(track.sample(30./30., w, h).unwrap().count, 1);
            assert!(track.sample(35./30., w, h).is_none());
            frame.pixels(w, h)?;
        }
        for i in 2..17 {
            overlay["id"] = json!(format!("cue-{i}"));
            badge["cues"].as_array_mut().unwrap().push(overlay.clone());
        }
        assert!(serde_json::from_value::<Track>(badge)?.validate().is_err());
        Ok(())
    }

    #[test]
    fn timed_badges_preserve_leading_and_internal_gaps_on_seek() -> Result<()> {
        let mut v = fixture()["motionBadge"].clone();
        v["cues"][0]["start"] = json!(10);
        let mut b = v["cues"][0].clone();
        b["id"] = json!("second");
        b["start"] = json!(45);
        v["cues"].as_array_mut().unwrap().push(b);
        assert!(serde_json::from_value::<Track>(v.clone())?.validate().is_err());
        v["timed"] = json!(true);
        let track: Track = serde_json::from_value(v.clone())?;
        track.validate()?;
        for frame in [45, 10, 29, 64, 75] {
            assert!(track.sample(frame as f64 / 30., 720, 1280).is_some());
        }
        for frame in [65, 44, 30, 9, 0] {
            assert!(track.sample(frame as f64 / 30., 1280, 720).is_none());
        }
        v["cues"][1]["start"] = json!(29);
        assert!(serde_json::from_value::<Track>(v)?.validate().is_err());
        Ok(())
    }

    #[test]
    fn motion_uses_the_full_canvas_only_on_its_named_look() -> Result<()> {
        let mut design = fixture();
        let mut track: Track = serde_json::from_value(design["motionBadge"].clone())?;
        track.select_viewport("headline-landscape");
        assert_eq!(track.divisor(), 2);
        track.select_viewport("intro-landscape");
        assert_eq!(track.divisor(), 6);
        design["motionBadge"]["fullLook"] = json!("intro");
        assert!(super::super::prepare(&RoomProject::demo(), design.clone()).is_err());
        design["motionBadge"]["fullLook"] = json!("headline");
        assert!(super::super::prepare(&RoomProject::demo(), design.clone()).is_err());
        design["motionBadge"].as_object_mut().unwrap().remove("heroLook");
        super::super::prepare(&RoomProject::demo(), design.clone())?;
        let mut track: Track = serde_json::from_value(design["motionBadge"].clone())?;
        track.select_viewport("headline-landscape");
        assert_eq!(track.divisor(), 1);
        track.select_viewport("host-landscape");
        assert_eq!(track.divisor(), 6);
        Ok(())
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

pub(crate) fn restore_stage(room: &mut RoomProject, next: Controls) -> Result<()> {
    next.validate()?;
    if resonance(room)? == Some(next) { return Ok(()) }
    let id = &room.scene;
    let design = room.authored_designs.get(id).context("Missing scheduled stage")?;
    let compiled = room.production.sets.get(id).context("Missing set")?;
    design.verify(id, compiled)?;
    let mut src = design.source.clone();
    src["resonance"] = serde_json::to_value(next)?;
    room.authored_designs.insert(id.clone(), Arc::new(super::SavedDesign::new(src, compiled)?));
    Ok(())
}

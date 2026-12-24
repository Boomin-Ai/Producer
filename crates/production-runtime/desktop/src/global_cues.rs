use producer_production_contract::{Action, Binding, ControlScope, Expr, Layout, Node, Property, Set, Value};
use std::collections::BTreeMap;

pub type Visibility = BTreeMap<String, bool>;
pub type BySet = BTreeMap<String, Visibility>;

pub fn declares(set: &Set, id: &str) -> bool {
    set.controls.iter().any(|control| matches!(control.scope, ControlScope::EntireSet)
        && matches!(set.actions.get(&control.action).map(Vec::as_slice), Some([Action::EmitCue { cue }]) if cue == id))
}

// Authored cue nodes are direct children of the show-cues overlay group.
// Each orientation owns its geometry. A single operator action changes both.
pub(crate) fn layer<'a>(layout: &'a Layout, cue: &str) -> Option<&'a Node> {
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

pub(crate) fn default_visibility(set: &Set, cue: &str) -> Option<bool> {
    let mut any_visible = false;
    if set.layouts.is_empty() { return None; }
    for layout in set.layouts.values() {
        any_visible |= visible(layer(layout, cue)?)?;
    }
    Some(any_visible)
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::{authored_set, engine, model::{RoomProject, SetLayoutPair}, platform};
    use anyhow::{ensure, Context, Result};
    use serde_json::json;
    use std::{fs, path::Path, sync::atomic::Ordering, time::{Duration, Instant}};

    #[test]
    fn global_cue_authoring_survives_scoped_edits_and_legacy_imports() -> Result<()> {
        let mut room = RoomProject::demo();
        let cue = json!({"id":"badge","label":"Badge","layers":[{"id":"text",
            "landscape":[0.2,0.3,0.5,0.1],"vertical":[0.1,0.1,0.8,0.2],
            "content":{"kind":"text","value":"On air"}}]});
        let design = json!({"op":"authorSet","id":"cue-test","looks":[{"id":"one","layers":[]},
            {"id":"two","layers":[]}],"globalCues":[cue]});
        authored_set::prepare(&room,design)?.install(&mut room)?;
        for legacy in [false,true] {
            if legacy { room.authored_designs.remove("cue-test"); }
            let mut edited = cue.clone();
            edited["label"] = json!("Guest badge");
            let change = json!({"op":"editAuthoredSet","id":"cue-test","changes":[{"op":"globalCue","value":edited}]});
            authored_set::prepare(&room,change)?.install(&mut room)?;
            let set=&room.production.sets["cue-test"];
            assert!(declares(set,"badge"));
            assert_eq!(default_visibility(set,"badge"),Some(false));
            assert_eq!(set.controls.len(),1);
            assert_eq!(set.controls[0].label,"Guest badge");
            for layout in set.layouts.values() {
                assert_eq!(layer(layout,"badge").unwrap().children[0].id,"text");
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a local imported show"]
    fn imported_global_cue_compiles_every_target() -> Result<()> {
        let path = std::env::var("PRODUCER_QUALIFICATION_ROOM")?;
        let mut room:RoomProject=serde_json::from_slice(&fs::read(Path::new(&path).join("room.json"))?)?;
        let (id,show)=room.production.shows.iter().find(|(_,s)| declares(&room.production.sets[&s.set],"show-schedule"))
            .map(|(id,s)|(id.clone(),s.clone())).context("Missing schedule cue")?;
        for segment in &show.segments {
            room.enter_segment(&id,&segment.id)?;
            let live = room.live_set()?;
            let plan = live.compile()?;
            for layout in live.output_layout_pair().ids() {
                let prefix=format!("sets/{}/layouts/{layout}/",show.set);
                ensure!(plan.nodes.iter().any(|n| n.path.starts_with(&prefix)
                    && n.path.ends_with("/show-cues/show-schedule")), "Missing prepared cue in {layout}");
            }
        }
        eprintln!("Verified {} imported segment pairs",show.segments.len());
        Ok(())
    }

    #[test]
    fn authored_global_cue_first_frame_and_clear_on_both_outputs() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut room = RoomProject::demo();
        let full = |id: &str, color: &str| json!({"id":id,"content":{"kind":"group"},
            "landscape":[0,0,1,1],"vertical":[0,0,1,1],"style":{"fill":{"kind":"solid","ink":{"color":color,"opacity":1}}}});
        let mut looks = ["one","two"].map(|id| json!({"id":id,"layers":[full("back","#000000")]}));
        // Custom materials sample only the original look layers.
        looks[1]["material"] = json!("surface");
        let design = json!({"op":"authorSet","id":"cue-test","looks":looks,
            "materials":{"surface":"return textureSampleLevel(input0,linear_sampler,uv,0.);"},
            "globalCues":[{"id":"banner","label":"Guest announcement","layers":[full("paper","#FFFFFF")]}]});
        authored_set::prepare(&room, design)?.install(&mut room)?;
        let pair = |name: &str| SetLayoutPair { landscape:format!("{name}-landscape"), vertical:format!("{name}-vertical") };
        engine::persist(root.path(), &room)?;
        let handle = engine::start(root.path().into(), false)?;
        struct Worker(std::sync::Arc<engine::Handle>);
        impl Drop for Worker { fn drop(&mut self) { self.0.closed.store(true, Ordering::Release); } }
        let _worker = Worker(handle.clone());
        let take = |look: &str| -> Result<()> {
            let reply = handle.request(engine::RoomCommand::SetMount {id:Some("cue-test".into()),layout:Some(pair(look))})?;
            ensure!(reply["ok"] == true, "{reply}"); Ok(())
        };
        take("one").with_context(|| format!("Starting cue test: {:?}", handle.snapshot().error))?;
        let visible = |show: bool| -> Result<()> {
            let reply = handle.request(engine::RoomCommand::GlobalCue {set:"cue-test".into(),cue:"banner".into(),visible:show})?;
            ensure!(reply["ok"] == true, "{reply}"); Ok(())
        };
        let wait_picture = |white: bool, after: f64| -> Result<f64> {
            let media = handle.media.lock().unwrap().clone().context("Missing native outputs")?;
            let deadline = Instant::now() + Duration::from_secs(3);
            let mut times = [None; 2];
            let mut pixels = Vec::new();
            loop {
                for (i,t) in times.iter_mut().enumerate() {
                    if t.is_some() { continue; }
                    let frame = media.frames[3+i].lock().unwrap().clone();
                    if let Some(f) = frame.filter(|f| f.at >= after) {
                        ensure!(f.write_stage_packet(&mut pixels), "Cannot read program pixels");
                        let y = pixels[4+(f.height/2)*f.width+f.width/2];
                        if (white && y > 190) || (!white && y < 65) { *t = Some(f.at); }
                    }
                }
                if let [Some(a),Some(b)] = times {return Ok(a.max(b)-after);}
                ensure!(Instant::now()<deadline,"Both program outputs must show white={white}");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        wait_picture(false, platform::host_time())?;
        let file = root.path().join("room.json");
        let before = fs::read(&file)?;
        let revision = handle.snapshot().program_revision;
        let start = platform::host_time();
        visible(true)?;
        let first = wait_picture(true,start)?;
        eprintln!("First global cue on both program outputs: {:.1} ms",first*1000.);
        assert_eq!(handle.snapshot().program_revision, revision);
        assert_eq!(fs::read(&file)?,before);
        visible(false)?;
        wait_picture(false, platform::host_time())?;
        take("two")?;
        wait_picture(false, platform::host_time())?;
        visible(true)?;
        wait_picture(true, platform::host_time())?;
        let start = platform::host_time();
        visible(false)?;
        let clear = wait_picture(false,start)?;
        eprintln!("Global cue clear on both program outputs: {:.1} ms",clear*1000.);
        // Seek just before and exactly onto each boundary, then run through
        // both on the real Program path. Inspect both canvases independently.
        use engine::RoomCommand;
        let send = |command| -> Result<()> {
            let reply = handle.request(command)?;
            ensure!(reply["ok"] == true, "{reply}");
            Ok(())
        };
        send(RoomCommand::CreateShow {set:"cue-test".into(), layout:pair("one")})?;
        let show = handle.snapshot().project.entry_show_for_set("cue-test").context("Created show missing")?.0.to_owned();
        let seek = |ms| send(RoomCommand::SeekShow {show:show.clone(),segment:"main".into(),ms});
        for (ms,on) in [(0,false),(1000,true),(2000,false)] {
            seek(ms)?;
            visible(on)?;
            send(RoomCommand::SetCue { show:show.clone(), segment:"main".into(),ms,remove:false,from:None })?;
        }
        for (ms,expected) in [(999,false),(1000,true),(1999,true),(2000,false),(0,false)] {
            seek(ms)?;
            wait_picture(expected,platform::host_time()).with_context(||format!("Seek at {ms} ms"))?;
        }
        send(RoomCommand::ShowPlayback {show,segment:"main".into(),playing:true})?;
        let start = platform::host_time();
        let on = wait_picture(true,start)?;
        let off = wait_picture(false,start+on)?;
        eprintln!("Both Program canvases visible at {:.1} ms, clear at {:.1} ms",on*1000.,(on+off)*1000.);
        Ok(())
    }

    #[test]
    #[ignore = "requires a local show package"]
    fn imported_global_cue_draws_all_segments() -> Result<()> {
        let path = std::env::var("PRODUCER_QUALIFICATION_ROOM")?;
        let root = Path::new(&path);
        let mut room:RoomProject=serde_json::from_slice(&fs::read(root.join("room.json"))?)?;
        let (id,show)=room.production.shows.iter().find(|(_,s)| declares(&room.production.sets[&s.set],"show-schedule"))
            .map(|(id,s)|(id.clone(),s.clone())).context("Missing schedule cue")?;
        let mut cache=crate::visuals::VisualCache::new(root);
        for segment in &show.segments {
            room.enter_segment(&id,&segment.id)?;
            let program=room.live_set()?;
            let plan=program.compile()?;
            let visuals=cache.prepare(&program,&plan)?;
            for (output,(_,size)) in program.output_layouts().into_iter().enumerate() {
                let count=|shown| {
                    let mut draws=Vec::new();
                    let visibility=Visibility::from([("show-schedule".into(),shown)]);
                    visuals.draw_transition(&plan,&[],output,size,&std::array::from_fn(|_|None),[false;8],
                        0.,0.,0.,false,&mut draws,None,None,0.5,[100;3],None,Some(&visibility),None,None,None);
                    draws.len()
                };
                ensure!(count(true)>count(false),"Cue missing in {}, output {output}",segment.id);
            }
        }
        eprintln!("Verified {} imported segment pairs",show.segments.len());
        Ok(())
    }
}

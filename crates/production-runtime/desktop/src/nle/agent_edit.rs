//! Local, explicitly opted-in Dev mailbox. No program/output actions.
use super::*;
use anyhow::ensure;
use producer_production_core::timeline_graph::{samples, TimelineGraph};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, os::unix::fs::DirBuilderExt};
use uuid::Uuid;

/// Score recipes remain in the local catalog. Report only their identities
/// and the active note events at this source time, never file paths.
fn inspect_graph(graph: &TimelineGraph, s: &Session) -> Value {
    let mut data = graph.inspect(s.position);
    let fps = s.edit.fps;
    for node in data["nodes"].as_array_mut().unwrap() {
        let Some(part) = node
            .get("asset")
            .and_then(Value::as_str)
            .and_then(|id| s.music.scores.get(id))
        else {
            continue;
        };
        let mut attacks = vec![];
        let mut sustaining = vec![];
        if let Some(frame) = node["active"]["sourceFrame"].as_u64() {
            let begin = samples(frame, fps);
            let end = samples(frame + 1, fps);
            for (i, n) in part.notes.iter().enumerate() {
                let start = part.sample(n.beat) as u64;
                if (begin..end).contains(&start) {
                    attacks.push(json!({"index":i,"key":n.key,"offsetSamples":start-begin}));
                } else if start < begin && part.sample(n.beat + n.length) as u64 > begin {
                    sustaining.push(i);
                }
            }
        }
        node["score"] = json!({"instrument":part.instrument,"bpm":part.bpm,
            "notes":part.notes.len(),"attacks":attacks,"sustaining":sustaining});
    }
    data
}

pub(super) struct Inbox {
    path: PathBuf,
    next: Instant,
    session: Uuid,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    expected: Value,
    operations: Vec<Op>,
    #[serde(default)]
    preview: bool,
}

impl Inbox {
    pub(super) fn open(root: &Path) -> Option<Self> {
        let room = std::env::var_os("PRODUCER_AGENT_ROOM")?;
        if !root.is_absolute()
            || Path::new(&room) != root
            || std::env::var_os("PRODUCER_NATIVE_ROOM_HOME")? != room
        {
            return None;
        }
        let session = Uuid::new_v4();
        let path = root.join(format!(".agent-{session}"));
        fs::DirBuilder::new().mode(0o700).create(&path).ok()?;
        fs::write(
            root.join(format!(".connect-{session}")),
            session.to_string(),
        )
        .ok()?;
        fs::rename(
            root.join(format!(".connect-{session}")),
            root.join(".agent-session"),
        )
        .ok()?;
        Some(Self {
            path,
            session,
            next: Instant::now(),
        })
    }

    pub(super) fn poll(&mut self, s: &mut Session, busy: bool) -> bool {
        if Instant::now() < self.next {
            return false;
        }
        self.next = Instant::now() + Duration::from_millis(150);
        let incoming = self.path.join("request");
        let claim = self.path.join("processing");
        if fs::rename(&incoming, &claim).is_err() {
            return false;
        }
        let outcome = (|| -> Result<Value> {
            let info = fs::symlink_metadata(&claim)?;
            ensure!(
                info.is_file() && info.len() <= 1024 * 1024,
                "Invalid request"
            );
            let raw = fs::read(&claim)?;
            let expected = json!({"session": self.session,"project":s.project_id(),"tab":s.timeline_id(),
                "revision":s.edit.revision,"digest":format!("{:x}",Sha256::digest(serde_json::to_vec(&*s.edit)?))});
            if raw == b"inspect" {
                let graph = TimelineGraph::compile(&s.edit, None);
                return Ok(
                    json!({"expected":expected,"edit":&*s.edit,"graph":inspect_graph(&graph,s)}),
                );
            }
            let request: Request = serde_json::from_slice(&raw)?;
            ensure!(
                request.expected == expected,
                "Stale timeline. Inspect again."
            );
            ensure!(
                s.timeline
                    && !busy
                    && !s.playing
                    && !s.read_only
                    && !s.capture.running
                    && s.review.is_none()
                    && s.adjustment.is_none()
                    && !s.voice.active()
                    && s.rendering.is_none()
                    && s.dialog.is_none()
                    && !s.source_preview()
                    && s.intent.is_none()
                    && !s.failed_save,
                "Pause the private timeline and finish other edits first."
            );
            let next = s
                .edit
                .apply(s.edit.revision, &request.operations)
                .map_err(anyhow::Error::msg)?;
            if request.preview {
                let next = Arc::new(next);
                let base = TimelineGraph::compile(&s.edit, None);
                let graph = TimelineGraph::compile(&next, Some(&base));
                return Ok(
                    json!({"applied":false,"expected":expected,"edit":next,"graph":inspect_graph(&graph,s)}),
                );
            }
            s.commit_edit(Ok(next));
            Ok(json!({"applied":true,"revision":s.edit.revision}))
        })();
        let response = outcome.unwrap_or_else(|e| json!({"error":e.to_string()}));
        let tmp = self.path.join(format!(".reply-{}", Uuid::new_v4()));
        if let Ok(data) = serde_json::to_vec(&response) {
            if fs::write(&tmp, data)
                .and_then(|_| fs::rename(&tmp, self.path.join("reply")))
                .is_err()
            {
                s.status = "Agent response failed. Inspect before retrying.".into();
            }
        }
        let _ = fs::remove_file(claim);
        true
    }
}

#[cfg(test)]
#[test]
fn agent_transactions_are_atomic_stale_checked_and_undoable() {
    let root = tempfile::tempdir().unwrap();
    let mut inbox = Inbox {
        path: root.path().to_owned(),
        next: Instant::now(),
        session: Uuid::new_v4(),
    };
    let mut studio = Session::default();
    studio.timeline = true;
    let name = studio.edit.name.clone();
    let mut exchange = |s: &mut Session, request: &str| -> Value {
        fs::write(root.path().join("request"), request).unwrap();
        inbox.next = Instant::now();
        assert!(inbox.poll(s, false));
        serde_json::from_slice(&fs::read(root.path().join("reply")).unwrap()).unwrap()
    };
    let expected = exchange(&mut studio, "inspect")["expected"].clone();
    let rename = json!({"op":"rename","name":"Live proof"});
    let bad = json!({"expected": expected,"operations":[rename,{"op":"delete","id":"missing"}]})
        .to_string();
    assert!(exchange(&mut studio, &bad)["error"].is_string());
    assert_eq!(studio.edit.name, name);
    let dry = json!({"expected":expected,"operations":[rename],"preview":true}).to_string();
    let result = exchange(&mut studio, &dry);
    assert_eq!(result["applied"], false);
    assert_eq!(result["edit"]["name"], rename["name"]);
    assert_eq!(studio.edit.name, name);
    let ok =
        json!({"expected":expected,"operations":[rename,{"op":"rename","name":"Second change"}]})
            .to_string();
    assert_eq!(exchange(&mut studio, &ok)["applied"], true);
    assert!(exchange(&mut studio, &ok)["error"].is_string());
    assert_eq!(studio.edit.name, "Second change");
    studio.undo();
    assert_eq!(studio.edit.name, name);
    Arc::make_mut(&mut studio.edit).show_run=Some(serde_json::from_value(json!({
        "set":"demo", "show":"test", "segments":[{"segment":"host","duration":900},{"segment":"guest","duration":900}]})).unwrap());
    studio.position = 900;
    let state = exchange(&mut studio, "inspect");
    assert_eq!(state["graph"]["shot"]["segment"], "guest");
    let mut req = json!({"expected":state["expected"],"preview":true,"operations":[
        {"op":"property","target":state["graph"]["shot"]["target"],"change":{"property":"order","value":0}}]});
    let dry = exchange(&mut studio, &req.to_string());
    assert_eq!(dry["graph"]["shot"]["segment"], "host");
    assert_eq!(
        exchange(&mut studio, "inspect")["graph"]["shot"]["segment"],
        "guest"
    );
    req["preview"] = json!(false);
    assert_eq!(exchange(&mut studio, &req.to_string())["applied"], true);
    assert_eq!(
        exchange(&mut studio, "inspect")["graph"]["shot"]["segment"],
        "host"
    );
    studio.undo();
    assert_eq!(
        exchange(&mut studio, "inspect")["graph"]["shot"]["segment"],
        "guest"
    );
}

#[cfg(test)]
#[test]
fn timeline_graph_five_blocks_score_motion_and_undo() -> anyhow::Result<()> {
    use crate::music::Part;
    use producer_production_contract::editorial::{
        Clip, Composition, MotionLayer, MotionScene, Title,
    };
    let mut s = Session::default();
    let mut edit = Edit::default();
    // All five blocks were written by the previous build without occurrence IDs.
    let blocks: Vec<_> = ["opening", "qa", "guest", "review", "rant"]
        .map(|segment| json!({"segment":segment,"duration":900,"cues":{"0":0,"30":1000}}))
        .into();
    edit.show_run = Some(serde_json::from_value(
        json!({"set":"aic","show":"exchange","segments":blocks}),
    )?);
    edit.assets.insert(
        "drums".into(),
        Asset {
            id: "drums".into(),
            name: "Beat".into(),
            audio: true,
            hash: "a".repeat(64),
            frames: 120,
            ..Default::default()
        },
    );
    edit.clips.push(Clip {
        id: "beat".into(),
        asset: "drums".into(),
        lane: -1,
        start: 900,
        duration: 120,
        ..Default::default()
    });
    s.music
        .scores
        .insert("drums".into(), Arc::new(Part::starter("kick", 120.)));
    let mut title = Title {
        id: "graphic".into(),
        text: "Opening".into(),
        kind: "title".into(),
        start: 930,
        duration: 90,
        ..Default::default()
    };
    title.style.motion = Some(MotionScene {
        design: "composition".into(),
        composition: Some(Composition {
            seed: 42,
            layers: vec![MotionLayer {
                id: "ring".into(),
                kind: "ring".into(),
                ..Default::default()
            }],
        }),
        ..Default::default()
    });
    edit.titles.push(title);
    edit.validate().map_err(anyhow::Error::msg)?;
    s.edit = Arc::new(edit);
    s.position = 900;
    let old = s.edit.clone();
    let base = TimelineGraph::compile(&old, None);
    for at in 0..4500 {
        let shot = base.shot(at).unwrap();
        assert_eq!(shot.index as u64, at / 900);
        assert_eq!(shot.ticks, (at % 900) * 1600);
        assert_eq!(base.frame_from_seconds((at * 1600) as f64 / 48000.), at);
    }
    assert!(base.shot(4500).is_none());
    let info = inspect_graph(&base, &s);
    assert_eq!(info["sample"], 1_440_000);
    assert_eq!(info["shot"]["target"]["id"], "block-2");
    assert_eq!(info["nodes"][5]["score"]["attacks"][0]["offsetSamples"], 0);
    assert!(!base.covered(929));
    assert!(base.covered(930));
    let ops: Vec<Op> = serde_json::from_value(json!([
        {"op":"property","target":{"kind":"occurrence","id":"block-3"},"change":{"property":"order","value":1}},
        {"op":"property","target":{"kind":"occurrence","id":"block-3"},"change":{"property":"duration","value":450}},
        {"op":"property","target":{"kind":"occurrence","id":"block-3"},"change":{"property":"cue","value":{"from":30,"to":15}}},
        {"op":"property","target":{"kind":"clip","id":"beat"},"change":{"property":"start","value":915}},
        {"op":"property","target":{"kind":"title","id":"graphic"},"change":{"property":"start","value":915}},
        {"op":"property","target":{"kind":"layer","id":{"title":"graphic","layer":"ring"}},"change":{"property":"key","value":{"property":"blur","at":0,"value":0.3}}}
    ]))?;
    let mut bad = ops.clone();
    bad.push(serde_json::from_value(json!({"op":"property","target":{"kind":"occurrence","id":"block-3"},"change":{"property":"cue","value":{"from":15,"to":450}}}))?);
    s.apply(bad);
    assert!(Arc::ptr_eq(&s.edit, &old));
    assert!(s.history.is_empty());
    s.apply(ops);
    assert_eq!(s.history.len(), 1, "{}", s.status);
    let next = TimelineGraph::compile(&s.edit, Some(&base));
    assert_eq!(next.duration(), 4050);
    assert_eq!(next.shot(900).unwrap().segment, "guest");
    assert_eq!(next.shot(914).unwrap().cue_ms, Some(0));
    assert_eq!(next.shot(915).unwrap().cue_ms, Some(1000));
    assert_eq!(next.shot(1350).unwrap().segment, "qa");
    let report = next.inspect(915);
    assert_eq!(report["shot"]["target"]["id"], "block-3");
    assert_eq!(report["nodes"][5]["active"]["sourceSample"], 0);
    assert_eq!(report["nodes"][6]["active"]["local"], 0);
    assert!(report["reusedTimingFragments"].as_u64().unwrap() >= 4);
    assert_eq!(
        s.edit.titles[0]
            .style
            .motion
            .as_ref()
            .unwrap()
            .composition
            .as_ref()
            .unwrap()
            .layers[0]
            .keys[0]
            .value,
        0.3
    );
    assert_eq!(base.shot(900).unwrap().segment, "qa");
    let persisted = Edit::parse(&serde_json::to_vec(&*s.edit)?).map_err(anyhow::Error::msg)?;
    assert_eq!(persisted.show_run, s.edit.show_run);
    s.undo();
    assert_eq!(s.edit.show_run, old.show_run);
    assert_eq!(s.edit.titles, old.titles);
    assert_eq!(s.edit.clips, old.clips);
    s.redo();
    assert_eq!(s.edit.show_run, persisted.show_run);
    assert_eq!(s.edit.duration(), 4050);
    Ok(())
}

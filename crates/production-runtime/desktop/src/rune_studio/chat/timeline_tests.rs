//! Deterministic tool calls through the actual host review, commit and undo
//! paths. These fixtures make no model calls and never route media to Program.
use super::*;
use assistant::timeline::Snapshot as Timeline;
use producer_production_contract::editorial::{Asset, Edit};

fn inspect(studio: &Studio) -> Timeline {
    Timeline {
        edit: studio.nle.edit.clone(),
        selected: studio.nle.selected.clone(),
        playhead: studio.nle.position,
    }
}

fn accept(studio: &mut Studio, state: &Timeline, operations: Value) -> Result<()> {
    let transaction = json!({"expected":state.edit.revision,"operations":operations});
    let draft = state
        .submit(&transaction.to_string())?
        .timeline
        .context("No proposal")?;
    let expected = draft.draft.clone();
    assert!(draft.changes.iter().any(|s| s.contains("caption")));
    studio.chat.proposal = Some(Proposal::Timeline(draft));
    apply(studio);
    assert_eq!(studio.nle.edit, state.edit);
    assert!(studio.chat.review(&mut studio.nle));
    assert!(studio.nle.private());
    assert_eq!(studio.nle.reviewed(), Some(expected.as_ref()));
    assert_eq!(studio.nle.edit, state.edit);
    apply(studio);
    assert!(studio.chat.proposal.is_none());
    assert!(studio.nle.reviewed().is_none());
    assert_eq!(studio.nle.edit, expected);
    Ok(())
}

fn caption_and_revise(studio: &mut Studio) -> Result<()> {
    let source = inspect(studio);
    let catalog = source.inspect(json!({}))?;
    let id = &catalog["assets"][0]["id"];
    let words = source.inspect(json!({"asset":id,"query":"Welcome"}))?;
    let first = &words["words"][0];
    let start = first["start"].as_u64().context("No first word")?;
    let end = words["words"][1]["end"]
        .as_u64()
        .context("No second word")?;
    assert_eq!((start, end), (15, 45));
    accept(
        studio,
        &source,
        json!([
            {"op":"insert","id":"intro","asset":id,"lane":1,"sourceIn":start,"start":6,"duration":end-start},
            {"op":"title","value":{"kind":"caption","id":"quote","text":first["text"],"start":6,
                "duration":first["end"].as_u64().unwrap()-start}},
            {"op":"title","value":{"kind":"title","id":"brand","text":"Studio Sessions","start":6,"duration":30,
                "x":0.5,"y":0.2,"size":0.08,"color":"#ffffff","background":false}}
        ]),
    )?;
    studio.nle.selected = Some("intro".into());
    let cut = inspect(studio);
    let view = cut.inspect(json!({}))?;
    assert_eq!(view["titleCount"], 2);
    assert_eq!(view["titles"][0]["text"], "Welcome");
    assert_eq!(view["titles"][1]["kind"], "title");
    let evidence = cut.inspect(json!({"clip":view["selectedId"],"query":"producer"}))?;
    let word = &evidence["words"][0];
    let at = word["timelineStart"]
        .as_u64()
        .context("Missing timeline projection")?;
    let stop = word["timelineEnd"]
        .as_u64()
        .context("Missing timeline end")?;
    assert_eq!((at, stop), (21, 36));
    let mut caption = view["titles"][0].clone();
    caption["text"] = word["text"].clone();
    caption["start"] = at.into();
    caption["duration"] = (stop - at).into();
    accept(
        studio,
        &cut,
        json!([
            {"op":"split","id":"intro","at":at,"right":"answer"},
            {"op":"grade","id":"answer","value":{"exposure":0.5}},
            {"op":"title","value":caption},
            {"op":"deleteTitle","id":"brand"}
        ]),
    )?;
    assert_eq!(studio.nle.edit.titles.len(), 1);
    assert_eq!(studio.nle.edit.titles[0].text, "Producer");
    assert_eq!(studio.nle.edit.titles[0].start, 21);
    assert_eq!(studio.nle.edit.clips[1].source_in, 30);
    assert_eq!(studio.nle.edit.clips[1].grade.exposure, 0.5);

    for expected in [&cut.edit, &source.edit] {
        let old_revision = studio.nle.edit.revision;
        studio.nle.undo();
        assert_eq!(studio.nle.edit.revision, old_revision + 1);
        let expected = Edit {
            revision: old_revision + 1,
            ..expected.as_ref().clone()
        };
        assert_eq!(studio.nle.edit.as_ref(), &expected);
    }
    Ok(())
}

#[test]
fn assistant_timeline_transcript_caption_revision_and_undo() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut studio = Studio::new(dir.path().to_owned());
    let asset = Asset {
        id: "interview".into(),
        name: "Interview.mp4".into(),
        hash: "e".repeat(64),
        frames: 60,
        video: true,
        audio: true,
        width: 320,
        height: 180,
        words: serde_json::from_value(json!([
            {"text":"Welcome","start":15,"end":30},
            {"text":"Producer","start":30,"end":45}
        ]))?,
    };
    Arc::make_mut(&mut studio.nle.edit)
        .assets
        .insert(asset.id.clone(), asset);
    caption_and_revise(&mut studio)
}

#[test]
#[ignore = "requires packaged FFmpeg in LIVE_TEST_FFMPEG"]
fn assistant_timeline_import_video_and_timed_subtitles() -> Result<()> {
    let ffmpeg = std::env::var_os("LIVE_TEST_FFMPEG").context("Set LIVE_TEST_FFMPEG")?;
    let root = tempfile::tempdir()?;
    let path = root.path().join("Interview.mp4");
    anyhow::ensure!(std::process::Command::new(ffmpeg)
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=320x180:r=30",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=48000:cl=stereo",
            "-t",
            "2",
            "-c:v",
            "libx264",
            "-c:a",
            "aac"
        ])
        .arg(&path)
        .status()?
        .success());
    std::fs::write(
        path.with_extension("srt"),
        "1\n00:00:00,500 --> 00:00:01,000\nWelcome\n\n2\n00:00:01,000 --> 00:00:01,500\nProducer\n",
    )?;
    let mut studio = Studio::new(root.path().to_owned());
    studio.nle.attach(root.path());
    studio.nle.import_path(path);
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        studio.nle.pump_import();
        if studio.nle.edit.assets.values().any(|a| a.words.len() == 2) {
            break;
        }
        anyhow::ensure!(
            Instant::now() < until,
            "Import did not deliver timed words: {}",
            studio.nle.status
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    caption_and_revise(&mut studio)?;
    // Wait for the async autosave before the temporary directory is removed.
    loop {
        let saved = std::fs::read(root.path().join("Editorial/current.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
        if saved
            .as_ref()
            .is_some_and(|s| s["edit"]["revision"] == studio.nle.edit.revision)
        {
            break;
        }
        anyhow::ensure!(Instant::now() < until, "Final undo was not saved");
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

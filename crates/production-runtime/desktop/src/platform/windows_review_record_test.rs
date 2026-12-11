//! Exercise the Windows review player through the two on-program recording tracks.
use super::*;
use producer_native_media::{
    boundary::{BLOCK_FRAMES, BLOCK_SAMPLES},
    recording::{RecordingHeader, RecordingTrack},
};
use std::{path::Path, thread, time::{Duration, Instant}};

fn decode(take: &Path, track: u32, args: &[&str]) -> Vec<u8> {
    let mut parts: Vec<_> = std::fs::read_dir(take).unwrap()
        .map(|item| item.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "mp4")
            && path.file_name().unwrap().to_string_lossy().starts_with(&format!("track-{track:02}-")))
        .collect();
    parts.sort();
    assert!(!parts.is_empty(), "program track {track} produced no fragments");
    let mut bytes = Vec::new();
    for part in parts {
        let decoded = ffmpeg().args(["-loglevel", "error", "-nostdin", "-i"])
            .arg(&part).args(args).arg("pipe:1").output().unwrap();
        assert!(decoded.status.success(), "decode {}: {}", part.display(), String::from_utf8_lossy(&decoded.stderr));
        bytes.extend(decoded.stdout);
    }
    bytes
}

fn assert_av(take: &Path, track: u32, width: usize, height: usize) {
    let video = decode(take, track, &["-an", "-pix_fmt", "rgb24", "-f", "rawvideo"]);
    let frames: Vec<_> = video.chunks_exact(width * height * 3).collect();
    assert!(frames.len() >= 38, "program track {track} has just {} frames", frames.len());
    let rgb = |frame: &[u8], x: usize, y: usize| -> [u8; 3] {
        let n = (y * width + x) * 3;
        [frame[n], frame[n+1], frame[n+2]]
    };
    let blue = |pixel: [u8;3]| pixel[2] > 160 && pixel[0] < 70;
    let red = |pixel: [u8;3]| pixel[0] > 160 && pixel[2] < 80;
    // The test's selected video is red, the surrounding set is blue.
    for frame in &frames[3..15] {
        assert!(red(rgb(frame, width/2, height/2)), "missing review video on track {track}");
        assert!(blue(rgb(frame, width/12, height/12)), "review video replaced the set on track {track}");
    }
    for frame in frames.iter().rev().take(8) {
        assert!(blue(rgb(frame, width/2, height/2)), "review video survived close on track {track}");
    }
    let audio = decode(take, track, &["-vn", "-ar", "48000", "-ac", "2", "-f", "f32le"]);
    let stereo: Vec<_> = audio.chunks_exact(8).map(|pair| [
        f32::from_le_bytes(pair[..4].try_into().unwrap()),
        f32::from_le_bytes(pair[4..].try_into().unwrap()),
    ]).collect();
    assert!(stereo.len() >= 68_000);
    for channel in 0..2 {
        let rms = |buffer: &[[f32; 2]]| {
            (buffer.iter().map(|p| f64::from(p[channel]).powi(2)).sum::<f64>() / buffer.len() as f64).sqrt()
        };
        assert!(rms(&stereo[10_000..25_000]) > 0.012, "review audio absent from channel {channel}, track {track}");
        assert!(rms(&stereo[stereo.len()-8000..]) < 0.004, "review audio survived close on track {track}");
    }
}

#[test]
#[ignore = "requires the packaged Windows RTC encoder beside the test binary"]
fn selected_review_records_both_program_outputs_with_sound_and_closes() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("local-review.mp4");
    let status = ffmpeg().args(["-loglevel", "error", "-nostdin", "-f", "lavfi", "-i",
        "color=red:size=64x96:rate=30", "-f", "lavfi", "-i",
        "sine=frequency=440:sample_rate=48000", "-t", "6", "-c:v", "mpeg4", "-c:a", "aac"])
        .arg(&file).status().unwrap();
    assert!(status.success());

    let mut room = NativeRoom::new().unwrap();
    let adapter = room.device_registry_id();
    // In rehearsal mode a D3D12 error fails the frame instead of silently using software.
    room.set_rehearsal_timing(adapter != 0);
    if adapter == 0 {
        println!("Windows recording backend: software compositor (no D3D12 adapter)");
    } else {
        println!("Windows recording backend: D3D12 adapter {adapter:#018x}");
    }
    let (handle, _commands, _plan) = crate::engine::initial_room(root.path()).unwrap();
    let sizes = [(128u32,72u32),(72,128)];
    let header = RecordingHeader {
        version: 1, room: "synthetic-review".into(), host_origin_ns: 0,
        asset_refs: Default::default(),
        tracks: sizes.iter().enumerate().map(|(i, &(width,height))| RecordingTrack {
            id: i as u32, source: ["program-landscape","program-vertical"][i].into(),
            incarnation: 1, width, height, audio: true,
        }).collect(),
    };
    let take = root.path().join("take");
    let session = room.shared.recorder.start(take.clone(), header.clone()).unwrap();
    let encoder = prepare_record_encoder(&room.shared, session, &header).unwrap();
    room.attach_encoder(0, encoder).unwrap();
    let mut project = crate::model::RoomProject::demo();
    let set_id = project.scene.clone();
    let layouts = project.output_layout_pair().ids().map(str::to_owned);
    let set = project.production.sets.get_mut(&set_id).unwrap();
    let mut placements = std::collections::BTreeMap::new();
    for id in &layouts {
        let layout = &set.layouts[id];
        let (w,h) = (f64::from(layout.width), f64::from(layout.height));
        let grid = producer_production_contract::Rect { x:0.,y:0.,width:w,height:h };
        let player = Some(producer_production_contract::Rect { x:w*0.2, y:h*0.1, width:w*0.6, height:h*0.8 });
        placements.insert(id.clone(), producer_production_contract::capability::ReviewPlacement { grid, player });
    }
    set.tiktok_review = Some(producer_production_contract::capability::TikTokReview {
        version: 1, layouts: placements, actions: producer_production_contract::capability::ReviewAction::all(),
    });
    let bank = TextCache::with_graphs(&[], &[]).unwrap();
    let frames = Default::default();
    for (i, &(w,h)) in sizes.iter().enumerate() {
        let bg = Draw::solid([0.,0.,1.,1.], [0.,0.,1.,1.]);
        assert!(room.target.render(i,w,h,&[bg],&frames,&bank,host_time(),1));
    }
    let token = handle.review.begin(&set_id, &layouts, "tile-one").unwrap();
    handle.review.open(token, Arc::new(file));
    let deadline = Instant::now() + Duration::from_secs(12);
    while handle.review.frame(host_time()).is_none() {
        assert!(Instant::now() < deadline, "review decoder did not deliver a first picture");
        thread::sleep(Duration::from_millis(10));
    }
    let start = Instant::now();
    let silent_mic = [0.; BLOCK_SAMPLES];
    for block in 0..180 {
        if block == 95 {
            assert!(handle.review.begin(&set_id, &layouts, "tile-one").is_none(), "clicking again must stop this post");
        }
        let now = host_time();
        if block % 3 == 0 {
            let post = handle.review.frame(now);
            for (i, &(w,h)) in sizes.iter().enumerate() {
                let bg = Draw::solid([0.,0.,1.,1.], [0.,0.,1.,1.]);
                let rect = crate::review_playback::placement(&project, &layouts[i]).unwrap();
                let overlay = post.as_deref().map(|frame| (frame,rect));
                assert!(room.target.render_with_review(i,w,h,&[bg],&frames,&bank,None,now,1,overlay));
            }
        }
        let mut mixed = silent_mic;
        handle.review.mix(now, &mut mixed);
        room.audio(&mixed, &silent_mic, now);
        let due = start + Duration::from_millis((block+1) * BLOCK_FRAMES as u64 / 48);
        thread::sleep(due.saturating_duration_since(Instant::now()));
    }
    room.stop_record();
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let progress = room.shared.recorder.snapshot();
        assert!(progress.error.is_none(), "recording error: {:?}", progress.error);
        if progress.phase == "saved" { break; }
        assert!(Instant::now() < deadline, "recording did not finish, phase {}", progress.phase);
        thread::sleep(Duration::from_millis(25));
    }
    for (i, &(w,h)) in sizes.iter().enumerate() { assert_av(&take, i as u32, w as usize, h as usize); }
}

#[test]
#[ignore = "isolated Apple Silicon hardware media qualification"]
fn release_media_qualification_records_and_exports() {
    use crate::{clips, engine::{self, RoomCommand}};
    use std::{path::PathBuf, process::Command, sync::atomic::Ordering, thread, time::{Duration, Instant}};

    let root = crate::workspace_root();
    assert!(root.join("isolated-broadcast-test").is_file());
    let handle = engine::start(root.clone(), false).unwrap();
    let ready = Instant::now() + Duration::from_secs(20);
    while handle.snapshot().output_frames.contains(&0) {
        assert!(Instant::now() < ready, "{:?}", handle.snapshot().error);
        thread::sleep(Duration::from_millis(50));
    }
    let send = |cmd| handle.request(cmd).unwrap();
    let success = |cmd| {
        let result = send(cmd);
        assert_eq!(result["ok"], true, "{result}");
        result
    };

    let settings = clips::Settings { seconds: 3, output: clips::Output::Both, ..Default::default() };
    success(RoomCommand::ClipsConfigure { settings: settings.clone() });
    success(RoomCommand::ClipsEnable { enabled: true });
    let change_during_capture = clips::Settings { seconds: 4, ..settings };
    let change = send(RoomCommand::ClipsConfigure { settings: change_during_capture });
    assert_eq!(change["ok"], false, "{change}");
    success(RoomCommand::Record { enabled: true });

    let clip_deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let status = success(RoomCommand::ClipsStatus);
        if status["clips"]["ready"] == true {
            break;
        }
        assert!(Instant::now() < clip_deadline, "{status}");
        thread::sleep(Duration::from_millis(150));
    }
    success(RoomCommand::ClipsSave);
    let export_deadline = Instant::now() + Duration::from_secs(25);
    let mut saved;
    loop {
        saved = success(RoomCommand::ClipsStatus);
        if saved["clips"]["saving"] == false {
            break;
        }
        assert!(Instant::now() < export_deadline, "{saved}");
        thread::sleep(Duration::from_millis(150));
    }
    let entry = &saved["clips"]["recent"][0];
    assert!(entry["error"].is_null(), "{saved}");
    let files = entry["files"].as_array().expect("Saved clip should have files");
    assert_eq!(files.len(), 2, "{saved}");
    let ffmpeg = PathBuf::from(std::env::var_os("LIVE_TEST_FFMPEG").unwrap());
    for file in files {
        assert!(Command::new(&ffmpeg)
            .args(["-nostdin", "-v", "error", "-xerror", "-i", file["path"].as_str().unwrap(),
                "-map", "0:v:0", "-map", "0:a:0", "-f", "null", "-"])
            .status().unwrap().success());
    }
    success(RoomCommand::ClipsEnable { enabled: false });

    let take = handle.snapshot().record_path.unwrap();
    let deadline = Instant::now() + Duration::from_secs(23);
    loop {
        if [0, 1].into_iter().all(|track| take.join(format!("track-{track:02}-00000003.json")).is_file()) {
            break;
        }
        assert!(Instant::now() < deadline, "Recording fragments missing from {}", take.display());
        thread::sleep(Duration::from_millis(200));
    }
    success(RoomCommand::Record { enabled: false });
    success(RoomCommand::Quit);
    let deadline = Instant::now() + Duration::from_secs(12);
    while !handle.done.load(Ordering::Acquire) {
        assert!(Instant::now() < deadline, "Studio teardown timed out");
        thread::sleep(Duration::from_millis(30));
    }
    std::fs::write(root.join("fixture-path"), take.as_os_str().as_encoded_bytes()).unwrap();
}

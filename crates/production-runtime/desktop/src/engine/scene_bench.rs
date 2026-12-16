//! Optional local A/B rehearsal. Only an isolated copy gets the scene takes.
use super::*;

#[test]
#[ignore = "Requires Metal and a local three-input panel rehearsal fixture"]
fn paired_scene_mix_pacing() -> Result<()> {
    let Some(path) = std::env::var_os("PRODUCER_MIX_FIXTURE") else {
        return Ok(());
    };
    let path = PathBuf::from(path);
    let temp = tempfile::tempdir()?;
    let room: RoomProject = serde_json::from_slice(&fs::read(path.join("room.json"))?)?;
    anyhow::ensure!(
        room.inputs.is_empty()
            && std::env::var_os("PRODUCER_NO_AUTO_CAPTURE").is_some()
            && std::env::var_os("PRODUCER_DEV_PANEL_DEMO").is_some()
    );
    persist(temp.path(), &room)?;
    std::os::unix::fs::symlink(path.join("Inputs"), temp.path().join("Inputs"))?;
    let handle = start(temp.path().to_owned(), false)?;
    struct Stop(Arc<Handle>);
    impl Drop for Stop {
        fn drop(&mut self) {
            self.0.closed.store(true, Ordering::Release);
            let until = Instant::now() + Duration::from_secs(4);
            while !self.0.done.load(Ordering::Acquire) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
    let _stop = Stop(handle.clone());
    std::thread::sleep(Duration::from_secs(3));
    let media = handle
        .media
        .lock()
        .unwrap()
        .clone()
        .context("no metal output")?;
    let count = || [3, 4].map(|slot| media.counts[slot].load(Ordering::Relaxed));
    let mut from = room.active_scene.clone();
    for target in [
        "driver", "garage", "split", "studio", "route", "driver", "studio", "split",
    ] {
        let before = handle.snapshot();
        let was = media.frame(3).context("no picture")?;
        let mut last = was.at;
        let old = was.generation;
        assert_eq!((was.width, was.height), (1920, 1080));
        drop(was);
        let sent = platform::host_time();
        let reply = handle.submit(RoomCommand::SceneTake {
            from,
            id: target.into(),
            mix_ms: 1000,
        })?;
        let mut start = None;
        let mut gap = 0_f64;
        let mut first = [0; 2];
        loop {
            let now = platform::host_time();
            anyhow::ensure!(now - sent < 6., "take timed out");
            if let Some(frame) = media.frame(3) {
                gap = gap.max(frame.at - last);
                last = frame.at;
                if frame.generation != old && start.is_none() {
                    start = Some(now);
                    first = count();
                }
            }
            if start.is_some_and(|at| now - at >= 1.) {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let elapsed = platform::host_time() - start.unwrap();
        let end = count();
        let result = reply.recv_timeout(Duration::from_secs(2))?;
        anyhow::ensure!(result["ok"] == true, "scene take failed");
        std::thread::sleep(Duration::from_millis(300));
        let after = handle.snapshot();
        println!(
            "MIX {target} first_ms={:.1} fps={:.2}/{:.2} max_gap_ms={:.1} refused={} skipped={}",
            1000. * (start.unwrap() - sent),
            (end[0] - first[0]) as f64 / elapsed,
            (end[1] - first[1]) as f64 / elapsed,
            1000. * gap,
            after.refused_frames - before.refused_frames,
            after.skipped_render_deadlines - before.skipped_render_deadlines
        );
        from = target.into();
    }
    Ok(())
}

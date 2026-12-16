//! A verified, paired editorial take. It temporarily owns final picture and
//! Program audio while capture, show clocks and original recording stay live.
use super::*;
use crate::take_control::Key;

#[derive(Clone)]
pub struct Request {
    key: Key,
    prepared: Option<Arc<Mutex<Option<Box<Playback>>>>>,
    generation: Option<(Arc<AtomicU64>, u64)>,
}

impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EditOutput")
            .field("key", &self.key)
            .finish()
    }
}

impl Handle {
    // Called off the studio and real-time threads. Decoders must be ready
    // before this operation can even enter the Program control queue.
    pub(crate) fn show_edit(
        &self,
        paths: [PathBuf; 2],
        start: f64,
        revision: u64,
        epoch: u64,
        generation: (Arc<AtomicU64>, u64),
    ) -> Result<()> {
        let playback = Playback::prepare(paths, start)?;
        anyhow::ensure!(
            !self.closed.load(Ordering::Acquire)
                && generation.0.load(Ordering::Acquire) == generation.1,
            "Timeline take canceled"
        );
        self.edit_output(Some(playback), revision, epoch, Some(generation))
    }

    pub(crate) fn return_from_edit(&self, revision: u64) -> Result<()> {
        self.edit_output(None, revision, self.journal.permission_epoch(), None)
    }

    fn edit_output(
        &self,
        prepared: Option<Playback>,
        revision: u64,
        epoch: u64,
        generation: Option<(Arc<AtomicU64>, u64)>,
    ) -> Result<()> {
        let request = Request {
            key: Key {
                operation_id: format!("edit-{}", uuid::Uuid::new_v4()),
                expected_program_revision: revision,
                permission_epoch: epoch,
            },
            prepared: prepared.map(|p| Arc::new(Mutex::new(Some(Box::new(p))))),
            generation,
        };
        let reply = self.submit(RoomCommand::EditOutput(request))?.recv()?;
        anyhow::ensure!(
            reply["ok"] == true,
            "{}",
            reply["error"]
                .as_str()
                .unwrap_or("Check Program before trying again")
        );
        Ok(())
    }
}

impl Request {
    pub(super) fn run(
        &self,
        handle: &Handle,
        renderer: &Renderer,
        state: &mut Snapshot,
    ) -> Result<()> {
        let current = state.program_revision;
        let receipt = handle.journal.execute(
            &self.key,
            current,
            || {
                // The operator may cancel or change the edit while decoding
                // or waiting in the Program queue. Only one side may win.
                if let Some((guard, expected)) = &self.generation {
                    anyhow::ensure!(
                        !handle.closed.load(Ordering::Acquire)
                            && guard
                                .compare_exchange(
                                    *expected,
                                    expected.wrapping_add(1),
                                    Ordering::AcqRel,
                                    Ordering::Acquire
                                )
                                .is_ok(),
                        "Timeline take canceled"
                    );
                }
                self.prepared
                    .as_ref()
                    .map(|slot| slot.lock().unwrap().take().context("Edit already taken"))
                    .transpose()
            },
            |playback, next| {
                let show = playback.is_some();
                renderer.request(RenderOp::EditOutput {
                    playback,
                    next,
                    deadline: Instant::now() + Duration::from_secs(1),
                })?;
                state.program_revision = next;
                state.edit_on_output = show;
                if let Err(err) = completed_pair(handle, next) {
                    if show {
                        let recovery = next.checked_add(1).context("Program revision exhausted")?;
                        renderer.request(RenderOp::EditOutput {
                            playback: None,
                            next: recovery,
                            deadline: Instant::now() + Duration::from_secs(1),
                        })?;
                        state.program_revision = recovery;
                        state.edit_on_output = false;
                    }
                    return Err(err);
                }
                Ok(())
            },
        )?;
        anyhow::ensure!(
            receipt.status == "applied",
            "{}",
            receipt.detail.unwrap_or(receipt.status)
        );
        Ok(())
    }
}

const RATE: i64 = 48_000;
const BLOCK: i64 = BLOCK_FRAMES as i64;
const VIDEO: i64 = RATE / 30;
const LEAD_BLOCKS: i64 = 12;

pub(super) struct Playback {
    readers: [MovieWorker; 2],
    pictures: [Arc<Frame>; 2],
    source_start: f64,
    span: i64,
    origin: i64,
    queued: i64,
    pending: Option<i64>,
    shown: i64,
    revision: u64,
}

impl Playback {
    fn prepare([landscape, portrait]: [PathBuf; 2], start: f64) -> Result<Self> {
        anyhow::ensure!(
            start.is_finite() && start >= 0.,
            "Choose a valid edit start"
        );
        anyhow::ensure!(
            platform::MovieAudio::open(&landscape).is_some(),
            "Edit needs a Program audio track"
        );
        let (a, wide) = MovieWorker::start(landscape)?;
        let (b, tall) = MovieWorker::start(portrait)?;
        anyhow::ensure!(
            (wide - tall).abs() < 1. / 30. && start < wide.min(tall),
            "Check the edit duration in both orientations"
        );
        let readers = [a, b];
        let mut first = Vec::new();
        for reader in &readers {
            anyhow::ensure!(reader.request(start, 1), "Cannot queue edit preview");
            let until = Instant::now() + Duration::from_secs(2);
            loop {
                if let Some(p) = reader.latest().filter(|f| f.at == start) {
                    first.push(p.frame);
                    break;
                }
                anyhow::ensure!(
                    Instant::now() < until,
                    "Could not prepare the selected frame in both orientations"
                );
                std::thread::sleep(Duration::from_millis(4));
            }
        }
        anyhow::ensure!(
            first[0].width > first[0].height && first[1].width < first[1].height,
            "Expected landscape and portrait exports"
        );
        let mut result = Self {
            readers,
            pictures: [first.remove(0), first.remove(0)],
            source_start: start,
            span: ((wide.min(tall) - start) * RATE as f64).round() as i64,
            origin: 0,
            queued: 0,
            pending: None,
            shown: 0,
            revision: 0,
        };
        // The first picture can arrive before the AAC reader has opened.
        // Check delivery, including intentionally silent blocks, off the live thread.
        let (primed, receipts) = mpsc::sync_channel(LEAD_BLOCKS as usize);
        result.preroll(0, Some(&primed));
        drop(primed);
        anyhow::ensure!(result.queued >= (BLOCK * LEAD_BLOCKS).min(result.span), "Cannot queue edit audio");
        let until = Instant::now() + Duration::from_secs(2);
        for _ in 0..result.queued / BLOCK {
            let ready = receipts.recv_timeout(until.saturating_duration_since(Instant::now()))
                .context("Timed out preparing edit audio")?;
            anyhow::ensure!(ready, "Failed to prepare edit audio");
        }
        Ok(result)
    }

    pub(super) fn start(&mut self, revision: u64, elapsed: f64) {
        self.revision = revision;
        self.origin = ((elapsed * RATE as f64 / BLOCK as f64).ceil() as i64) * BLOCK;
    }

    fn preroll(&mut self, at: i64, primed: Option<&SyncSender<bool>>) {
        if self.queued < at {
            self.queued = at;
        }
        while self.queued < (at + BLOCK * LEAD_BLOCKS).min(self.span) {
            if !self.readers[0].request_audio(
                self.source_start + self.queued as f64 / RATE as f64,
                1,
                self.queued,
                primed.cloned(),
            ) {
                break;
            }
            self.queued += BLOCK;
        }
    }

    // Work is bounded to two async frame requests and twelve audio blocks.
    // Retain the last matched pair if one decoder misses a presentation.
    pub(super) fn tick(&mut self, revision: u64, elapsed: f64, cursor: i64) -> bool {
        let elapsed = (elapsed * RATE as f64) as i64 - self.origin;
        if self.revision != revision || cursor - self.origin >= self.span {
            return false;
        }
        self.preroll((cursor - self.origin).max(0), None);
        if let Some(at) = self.pending {
            let target = self.source_start + at as f64 / RATE as f64;
            if let [Some(a), Some(b)] = self
                .readers
                .each_ref()
                .map(|r| r.latest().filter(|f| f.at == target))
            {
                self.pictures = [a.frame, b.frame];
                self.shown = at;
                self.pending = None;
            } else if elapsed - at > RATE / 2 {
                return false;
            }
        }
        let request = (elapsed.max(0) + VIDEO / 3) / VIDEO * VIDEO;
        if self.pending.is_none() && request > self.shown && request < self.span {
            let at = self.source_start + request as f64 / RATE as f64;
            if self.readers.iter().all(|reader| reader.request(at, 1)) {
                self.pending = Some(request);
            }
        }
        true
    }

    pub(super) fn audio(&self, cursor: i64, out: &mut [f32; BLOCK_SAMPLES]) {
        let local = cursor - self.origin;
        if (0..self.span).contains(&local) {
            out.fill(0.);
            let _ = self.readers[0].audio.mix(movie_fence(1), local, out, 1.);
        }
    }

    pub(super) fn picture(
        &self,
        i: usize,
        size: OutputSize,
        frames: &mut [Option<Arc<Frame>>; 8],
        draws: &mut Vec<platform::Draw>,
    ) {
        let slot = 2 + i;
        frames[slot] = Some(self.pictures[i].clone());
        let mut image = platform::Draw::solid([0., 0., 1., 1.], [1.; 4]);
        image.metrics = [0., size.width as f32, size.height as f32, 0.];
        image.kind = 1;
        image.source = slot as u32;
        image.reserved = 1;
        draws.clear();
        draws.push(image);
    }
}

#[cfg(test)]
fn fixture(root: &tempfile::TempDir) -> Result<[PathBuf; 2]> {
    let tool = std::env::var_os("LIVE_TEST_FFMPEG").context("Set LIVE_TEST_FFMPEG")?;
    let files = ["wide.mp4", "tall.mp4"].map(|file| root.path().join(file));
    for (file, size) in files.iter().zip(["320x180", "180x320"]) {
        let status = std::process::Command::new(&tool)
            .args(["-nostdin", "-loglevel", "error", "-f", "lavfi", "-i"])
            .arg(format!("testsrc2=s={size}:r=30"))
            .args([
                "-f",
                "lavfi",
                "-i",
                "sine=f=660:r=48000",
                "-t",
                "3",
                "-c:v",
                "libx264",
                "-c:a",
                "aac",
                "-ac",
                "2",
            ])
            .arg(file)
            .status()?;
        anyhow::ensure!(status.success(), "Synthetic fixture failed");
    }
    Ok(files)
}

#[cfg(test)]
#[test]
#[ignore = "requires AVFoundation and packaged ffmpeg via LIVE_TEST_FFMPEG"]
fn edit_take_decodes_a_pair_and_a_single_stereo_mix() -> Result<()> {
    let root = tempfile::tempdir()?;
    let files = fixture(&root)?;
    let mut player = Playback::prepare(files, 0.5)?;
    player.start(19, 0.);
    let mut pcm = [1_f32; BLOCK_SAMPLES];
    // The mixer can pull immediately, before a second video frame or tick.
    player.audio(0, &mut pcm);
    assert!(pcm.iter().all(|x| x.abs() < 0.5));
    assert!(pcm.iter().any(|x| x.abs() > 0.001));
    let mut pictures = std::array::from_fn(|_| None);
    let mut draws = Vec::new();
    for (i, (width, height)) in [(320, 180), (180, 320)].into_iter().enumerate() {
        player.picture(i, OutputSize { width, height }, &mut pictures, &mut draws);
        assert_eq!(draws.len(), 1);
        assert_eq!(draws[0].source, 2 + i as u32);
        let picture = pictures[i + 2].as_ref().unwrap();
        assert_eq!(
            (picture.width, picture.height),
            (width as usize, height as usize)
        );
    }
    let until = Instant::now() + Duration::from_secs(2);
    while player.shown == 0 {
        assert!(player.tick(19, 0.05, 0));
        anyhow::ensure!(Instant::now() < until, "No second pair");
        std::thread::sleep(Duration::from_millis(5));
    }
    player.audio(BLOCK, &mut pcm);
    assert!(pcm.iter().all(|x| x.abs() < 0.5));
    assert!(pcm.iter().any(|x| x.abs() > 0.001));
    assert!(!player.tick(20, 0.1, 0));
    assert!(!player.tick(19, 3., 3 * RATE));
    Ok(())
}

#[cfg(test)]
#[test]
#[ignore = "requires Metal and bundled ffmpeg via LIVE_TEST_FFMPEG"]
fn edit_take_presents_both_sides_and_preserves_the_studio() -> Result<()> {
    let root = tempfile::tempdir()?;
    let files = fixture(&root)?;
    let handle = start(root.path().to_owned(), false)?;
    struct Stop(Arc<Handle>);
    impl Drop for Stop {
        fn drop(&mut self) {
            self.0.closed.store(true, Ordering::Release);
            let until = Instant::now() + Duration::from_secs(4);
            while !self.0.done.load(Ordering::Acquire) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
    let _stop = Stop(handle.clone());
    let before = handle.snapshot();
    let rev = before.program_revision;
    let ready = Instant::now() + Duration::from_secs(5);
    while handle.media.lock().unwrap().is_none() {
        anyhow::ensure!(
            Instant::now() < ready,
            "Program startup failed: {:?}",
            handle.snapshot().error
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    completed_pair(&handle, rev)?;
    let show = |files, start, rev| {
        handle.show_edit(
            files,
            start,
            rev,
            handle.journal.permission_epoch(),
            (Arc::default(), 0),
        )
    };
    assert!(show([files[0].clone(), files[0].clone()], 0., rev).is_err());
    assert!(show(files.clone(), 0., rev + 1).is_err());
    assert_eq!(handle.snapshot().program_revision, rev);
    show(files.clone(), 0.25, rev)?;
    assert!(handle.snapshot().edit_on_output);
    assert!(handle.return_from_edit(rev).is_err());
    let until = Instant::now() + Duration::from_secs(2);
    while handle.snapshot().video_draw_slot_masks != [4, 8] {
        anyhow::ensure!(
            Instant::now() < until,
            "Both edit surfaces were not observed"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    handle.return_from_edit(rev + 1)?;
    assert!(!handle.snapshot().edit_on_output);
    show(files, 2.5, rev + 2)?;
    let until = Instant::now() + Duration::from_secs(3);
    while handle.snapshot().edit_on_output {
        anyhow::ensure!(
            Instant::now() < until,
            "Playback did not return to the studio"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let after = handle.snapshot();
    assert_eq!(after.project.scene, before.project.scene);
    assert_eq!(after.project.mounted_set, before.project.mounted_set);
    assert_eq!(after.program_kind, before.program_kind);
    Ok(())
}

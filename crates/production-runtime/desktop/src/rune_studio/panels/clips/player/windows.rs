//! Inline Clips preview. Decode away from Rune and keep only two video
//! frames ahead. The preview owns a private speaker, never a Program input.
use super::{NativeSurface, Selection, Trim};
use crate::{audio_io::Speaker, platform::Movie};
use producer_native_media::boundary::BLOCK_SAMPLES;
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{
            AtomicBool, AtomicI64, AtomicU64,
            Ordering::{Acquire, Release},
        },
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};

type Outcome = Result<(), &'static str>;
#[derive(Default)]
struct Clock {
    stop: AtomicBool,
    paused: AtomicBool,
    position: AtomicI64,
    seq: AtomicU64,
    #[cfg(test)]
    audible: AtomicBool,
}

pub(in crate::rune_studio::panels::clips) struct Player {
    pub(super) key: Selection,
    pub(super) path: PathBuf,
    pub(in crate::rune_studio::panels::clips) surface: NativeSurface,
    pub(in crate::rune_studio::panels::clips) paused: bool,
    pub(in crate::rune_studio::panels::clips) position: i64,
    seq: u64,
    clock: Arc<Clock>,
    result: mpsc::Receiver<Outcome>,
    last_update: Instant,
}

impl Drop for Player {
    fn drop(&mut self) {
        self.clock.stop.store(true, Release);
    }
}

impl Player {
    pub(super) fn open(key: Selection, path: PathBuf, trim: Trim) -> Option<Self> {
        if !path.is_absolute() || !path.is_file() || trim.tail <= trim.head {
            return None;
        }
        let surface = NativeSurface::new();
        let clock = Arc::new(Clock {
            position: AtomicI64::new(trim.head),
            ..Default::default()
        });
        let (tx, result) = mpsc::sync_channel(1);
        let (file, target, control) = (path.clone(), surface.clone(), clock.clone());
        thread::Builder::new()
            .name("Clip preview".into())
            .spawn(move || {
                let _ = tx.send(play(&file, trim, &target, &control));
            })
            .ok()?;
        Some(Self {
            key,
            path,
            surface,
            paused: false,
            position: trim.head,
            seq: 0,
            clock,
            result,
            last_update: Instant::now(),
        })
    }
    pub(super) fn pause(&mut self) {
        self.paused = !self.paused;
        self.clock.paused.store(self.paused, Release);
        self.last_update = Instant::now();
    }
    pub(super) fn tick(&mut self) -> Result<bool, &'static str> {
        match self.result.try_recv() {
            Ok(Ok(())) => return Err(""),
            Ok(Err(e)) => return Err(e),
            Err(mpsc::TryRecvError::Disconnected) => return Err("Clip preview stopped"),
            Err(mpsc::TryRecvError::Empty) => {}
        }
        if self.paused {
            return Ok(false);
        }
        self.position = self.clock.position.load(Acquire);
        let seq = self.clock.seq.load(Acquire);
        if seq != self.seq {
            self.seq = seq;
            self.last_update = Instant::now();
            Ok(true)
        } else if self.last_update.elapsed() >= Duration::from_secs(8) {
            Err("Playback stalled · Try again")
        } else {
            Ok(false)
        }
    }
}

fn play(path: &Path, trim: Trim, surface: &NativeSurface, clock: &Clock) -> Outcome {
    let mut movie = Movie::open(path).map_err(|_| "Couldn’t open clip")?;
    let mut track = movie.audio();
    let end = trim.tail.min((movie.duration * 1000.).ceil() as i64);
    if end <= trim.head {
        return Err("Invalid clip range");
    }
    let samples = ((end - trim.head) * 48) as usize;
    let mut speaker = if track.is_some() {
        Some(Speaker::open().map_err(|_| "Clip speaker unavailable")?)
    } else {
        None
    };
    let (tx, video) = mpsc::sync_channel(2);
    // The reader and its decoder process exit when this preview drops the receiver.
    thread::Builder::new()
        .name("Clip video".into())
        .spawn(move || {
            for index in 0..samples.div_ceil(1600) {
                let at = trim.head as f64 / 1000. + index as f64 / 30.;
                let Some(frame) = movie.frame(at, 1) else {
                    break;
                };
                if tx.send(frame).is_err() {
                    break;
                }
            }
        })
        .map_err(|_| "Clip decoder unavailable")?;
    let mut next = 0;
    let mut sent = 0usize;
    let mut pcm = [0.; BLOCK_SAMPLES];
    let mut silent_elapsed = Duration::ZERO;
    let mut last = Instant::now();
    let mut played = 0;
    let mut eof = false;
    while !clock.stop.load(Acquire) {
        if clock.paused.load(Acquire) {
            thread::sleep(Duration::from_millis(8));
            last = Instant::now();
            continue;
        }
        if played >= samples {
            break;
        }
        if played >= next * 1600 && next * 1600 < samples {
            let frame = match video.recv_timeout(Duration::from_millis(20)) {
                Ok(frame) => frame,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) if next > 0 && samples - next * 1600 <= 1600 => break,
                Err(_) => return Err("Couldn’t decode clip video"),
            };
            next += 1;
            if !crate::rune_studio::monitor::publish(surface, &frame, next as u64) {
                return Err("Video preview unavailable");
            }
            clock.seq.store(next as u64, Release);
            if next == 1 {
                last = Instant::now();
            }
        }
        if let (Some(output), Some(audio)) = (&mut speaker, &mut track) {
            let queued = output.queued().map_err(|_| "Clip speaker disconnected")?;
            played = sent.saturating_sub(queued);
            if sent < samples && queued < BLOCK_SAMPLES {
                if !eof
                    && audio.read(trim.head as f64 / 1000. + sent as f64 / 48000., 1, &mut pcm) == 0
                {
                    if sent == 0 && samples >= BLOCK_SAMPLES / 2 {
                        return Err("Couldn’t decode clip audio");
                    }
                    pcm.fill(0.);
                    eof = true;
                }
                for pair in pcm.chunks_exact(2).take(samples - sent) {
                    if !output.submit([pair[0], pair[1]]) {
                        return Err("Clip speaker buffer full");
                    }
                    #[cfg(test)]
                    if pair[0].abs() > 0.001 {
                        clock.audible.store(true, Release);
                    }
                    sent += 1;
                }
            }
        } else {
            let now = Instant::now();
            silent_elapsed += now.duration_since(last);
            last = now;
            played = (silent_elapsed.as_secs_f64() * 48000.) as usize;
        }
        clock
            .position
            .store(trim.head + (played.min(samples) / 48) as i64, Release);
        thread::sleep(Duration::from_millis(2));
    }
    Ok(())
}

#[cfg(test)]
#[test]
#[ignore = "Requires FFmpeg and a Windows stereo speaker"]
fn windows_inline_clips_play_pause_trim_and_close() {
    let dir = tempfile::tempdir().unwrap();
    for sound in [true, false] {
        let path = dir.path().join(format!("clip {sound}.mp4"));
        let mut cmd = crate::platform::ffmpeg();
        cmd.args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=640x360:r=30:d=2",
        ]);
        if sound {
            cmd.args([
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=740:sample_rate=48000:duration=2",
                "-af",
                "volume=0.2",
                "-c:a",
                "aac",
            ]);
        }
        assert!(cmd
            .args(["-c:v", "libx264", "-preset", "ultrafast"])
            .arg(&path)
            .status()
            .unwrap()
            .success());
        let trim = Trim {
            head: 350,
            tail: 1550,
            cursor: -1,
        };
        let mut preview = Player::open((1, 0), path, trim).unwrap();
        let clock = preview.clock.clone();
        let start = Instant::now();
        let mut paused = false;
        loop {
            assert!(start.elapsed() < Duration::from_secs(8));
            match preview.tick() {
                Err("") => break,
                Err(e) => panic!("{e}"),
                Ok(_) => {}
            }
            assert!((350..=1550).contains(&preview.position));
            if !paused && preview.position >= 600 {
                assert!(preview.surface.latest().is_some());
                preview.pause();
                let at = preview.position;
                thread::sleep(Duration::from_millis(150));
                assert_eq!(preview.tick(), Ok(false));
                assert_eq!(preview.position, at);
                preview.pause();
                paused = true;
            }
            thread::sleep(Duration::from_millis(4));
        }
        assert!(paused);
        assert_eq!(clock.seq.load(Acquire), 36);
        assert_eq!(clock.audible.load(Acquire), sound);
        drop(preview);
        assert!(clock.stop.load(Acquire));
    }
}

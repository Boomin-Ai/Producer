//! Private, short-lived still readers. They share the indexed sources and
//! GPU cache with normal playback, but never its clock, generation or surfaces.
use super::*;

pub(crate) struct Inspection {
    player: Box<Player>,
    edit: Arc<Edit>,
    paths: Arc<Paths>,
    view: CanvasView,
    surfaces: [NativeSurface; 2],
    frame: Option<u64>,
    mounted: [bool; 2],
}

impl Session {
    pub(crate) fn can_inspect(&self) -> bool {
        (self.private() || self.aux_timeline.is_some())
            && !self.playing
            && self.shuttle_clock.is_none()
            && self.review.is_none()
            && !self.source_preview()
            && self.adjustment.is_none()
    }

    pub(crate) fn inspection(&self, edit: Arc<Edit>) -> Inspection {
        let mut player = Box::<Player>::default();
        player.direct = self.player.direct.clone();
        player.original = self.player.original;
        player.cache_root = self.player.cache_root.clone();
        player.quality = self.player.quality;
        player.exact_scrub = self.player.exact_scrub;
        player.proxies = self.player.proxies.clone();
        player.proxies_hd = self.player.proxies_hd.clone();
        let surfaces = std::array::from_fn(|_| NativeSurface::new());
        if let Some(wake) = &self.monitor_waker {
            let batch = Arc::new(PictureWake::new(wake.clone()));
            let signal = batch.waker();
            for surface in &surfaces {
                surface.set_waker(signal.clone());
            }
            player.display = Some(batch);
        }
        Inspection {
            player,
            edit,
            paths: self.paths.clone(),
            view: self.view,
            surfaces,
            frame: None,
            mounted: [false; 2],
        }
    }
}

impl Inspection {
    pub(crate) fn at(&self) -> Option<u64> {
        self.frame
    }

    pub(crate) fn show(&mut self, at: u64) -> bool {
        if self.frame == Some(at) || at >= self.edit.duration() {
            return false;
        }
        self.frame = Some(at);
        self.player
            .skim(&self.edit, at, self.view, &self.surfaces, &self.paths);
        true
    }

    // The first picture replaces the held viewer or a thumbnail. After that
    // the surface can repaint in place without rebuilding the dock layout.
    pub(crate) fn first_picture(&mut self) -> bool {
        let mut changed = false;
        for i in 0..2 {
            if !self.mounted[i] && enabled(self.view, i) && self.surfaces[i].latest().is_some() {
                self.mounted[i] = true;
                changed = true;
            }
        }
        changed
    }

    pub(crate) fn surface(&self, i: usize) -> Option<&NativeSurface> {
        let surface = self.surfaces.get(i)?;
        surface.latest().is_some().then_some(surface)
    }
}

// A single, replaceable request. One active sound may finish, but 100 pointer
// moves never create a queue of 100 sounds or 100 concurrent decoder threads.
pub(crate) struct ScrubAudio {
    active: Arc<std::sync::atomic::AtomicBool>,
    pending: Arc<Mutex<Option<(u64, Instant)>>>,
    wake: mpsc::SyncSender<()>,
    last: Option<u64>,
}

impl ScrubAudio {
    pub(crate) fn request(&mut self, frame: u64) {
        if self.last == Some(frame) {
            return;
        }
        self.last = Some(frame);
        *self.pending.lock().unwrap() = Some((frame, Instant::now()));
        let _ = self.wake.try_send(());
    }
}

impl Drop for ScrubAudio {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
    }
}

impl Session {
    pub(crate) fn scrub_audio(&self) -> Option<ScrubAudio> {
        #[cfg(not(target_os = "macos"))]
        return None;

        #[cfg(target_os = "macos")]
        {
            let edit = self.edit.clone();
            let original = self.paths.clone();
            let indexed = self.player.monitor_audio.clone();
            let (wake, rx) = mpsc::sync_channel(1);
            let audio = ScrubAudio {
                active: Arc::new(std::sync::atomic::AtomicBool::new(true)),
                pending: Arc::default(),
                wake,
                last: None,
            };
            let pending = audio.pending.clone();
            let alive = audio.active.clone();
            thread::Builder::new()
                .name("timeline-scrub-audio".into())
                .spawn(move || {
                    let mut paths = original;
                    for (id, path) in indexed {
                        if paths.contains_key(&id) && path.is_file() {
                            Arc::make_mut(&mut paths).insert(id, path);
                        }
                    }
                    while rx.recv().is_ok() && alive.load(Ordering::Acquire) {
                        let Some((frame, requested)) = pending.lock().unwrap().take() else {
                            continue;
                        };
                        // Discard stale requests, especially on disconnected media.
                        let active = || {
                            alive.load(Ordering::Acquire)
                                && requested.elapsed() < Duration::from_millis(350)
                        };
                        if active()
                            && edit.clips.iter().any(|clip| {
                                let c = edit.linked_audio(clip);
                                edit.audible(clip) && c.start <= frame && frame < c.end()
                            })
                        {
                            let _ = listen::audition(&edit, &paths, frame, &active);
                        }
                    }
                })
                .ok()?;
            Some(audio)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrub_audio_coalesces_repeated_frames_and_cancels_on_release() {
        let (wake, rx) = mpsc::sync_channel(1);
        let mut audio = ScrubAudio {
            active: Arc::new(std::sync::atomic::AtomicBool::new(true)),
            pending: Arc::default(),
            wake,
            last: None,
        };
        let active = audio.active.clone();
        for frame in 0..100 {
            audio.request(frame);
        }
        assert!(rx.try_recv().is_ok());
        assert!(rx.try_recv().is_err());
        assert_eq!(audio.pending.lock().unwrap().take().unwrap().0, 99);
        audio.request(99);
        assert!(rx.try_recv().is_err());
        drop(audio);
        assert!(!active.load(Ordering::Acquire));
    }
}

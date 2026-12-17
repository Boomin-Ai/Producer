//! Only private previews can substitute an offline source. Delivery and
//! project storage always see the original document.
use super::*;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Quality {
    #[default]
    Auto,
    Hd,
    Compact,
}

// Run on the still worker, including on first open before the media
// index has arrived. Resolve only visible layers (both sides of a cut).
pub(super) fn resolve_hold((edit, paths): &mut Document, at: u64, root: &Path) -> u64 {
    if !root.is_absolute() {
        return 0;
    }
    let mut tier = None;
    for c in edit.clips.iter().filter(|c| {
        edit.visible(c) && c.picture_start() <= at && at < c.end() + render::tail(edit, c)
    }) {
        let (Some(asset), Some(path)) = (edit.assets.get(&c.asset), paths.get(&c.asset)) else {
            continue;
        };
        if !absent(path)
            || asset.hash.len() != 64
            || !asset.hash.bytes().all(|x| x.is_ascii_hexdigit())
        {
            continue;
        }
        let dir = root.join(format!("{}-{}", asset.hash, edit.fps));
        for (hd, height) in [(true, 1080), (false, 540)] {
            if let Some(copy) = analysis::proxy_cache::cached_video(path, &dir, asset, edit.fps, hd)
            {
                Arc::make_mut(paths).insert(c.asset.clone(), copy);
                tier = Some(tier.unwrap_or(height).min(height));
                break;
            }
        }
    }
    tier.unwrap_or(0)
}

fn absent(path: &Path) -> bool {
    path.symlink_metadata()
        .is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound)
}

// Windows resolves only the visible layers, on the still worker. Recheck at
// every request so an HD copy completed mid-gesture wins on the next frame.
// The edit and source paths owned by the session never change.
#[cfg(windows)]
pub(super) fn resolve_scrub(job: &mut Adjustment, root: &Path) -> u64 {
    let (edit, paths) = &mut job.doc;
    let mut tier = 0;
    for c in edit.clips.iter().filter(|c| {
        edit.visible(c) && c.picture_start() <= job.at && job.at < c.end() + render::tail(edit, c)
    }) {
        let (Some(asset), Some(source)) = (edit.assets.get(&c.asset), paths.get(&c.asset)) else {
            continue;
        };
        if !root.is_absolute()
            || asset.hash.len() != 64
            || !asset.hash.bytes().all(|x| x.is_ascii_hexdigit())
            || job.intra.contains(&c.asset)
        {
            continue;
        }
        let dir = root.join(format!("{}-{}", asset.hash, edit.fps));
        let cached = |hd| analysis::proxy_cache::cached_video(source, &dir, asset, edit.fps, hd);
        let choices: &[bool] = match job.scrub {
            None if !absent(source) => continue,
            Some(Quality::Compact) if !absent(source) => &[false],
            Some(Quality::Hd) if !absent(source) => &[true],
            _ => &[true, false],
        };
        for &hd in choices {
            let Some(path) = cached(hd) else { continue };
            if matches!(
                path.file_name().and_then(|v| v.to_str()),
                Some(analysis::proxy_cache::INTRA_FILE | analysis::proxy_cache::HD_FILE)
            ) {
                Arc::make_mut(&mut job.intra).insert(c.asset.clone());
            }
            Arc::make_mut(paths).insert(c.asset.clone(), path);
            let height = if hd { 1080 } else { 540 };
            tier = if tier == 0 { height } else { tier.min(height) };
            break;
        }
    }
    if job.scrub == Some(Quality::Auto) {
        job.full = tier != 540;
    }
    tier
}

impl Session {
    pub(crate) fn held_quality(&self) -> Option<&'static str> {
        match self.player.stats.held_proxy.load(Ordering::Relaxed) {
            1080 => Some("1080p proxy"),
            540 => Some("540p proxy"),
            _ => None,
        }
    }

    pub(crate) fn preview_quality(&self) -> &'static str {
        if self.player.original {
            return "Original";
        }
        match self.player.quality {
            Quality::Auto => "Auto",
            Quality::Hd => "1080p",
            Quality::Compact => "540p",
        }
    }

    pub(crate) fn set_preview_quality(&mut self, quality: &str) {
        if self.preview_quality() == quality || !self.player.select_quality(quality) {
            return;
        }
        let playing = self.playing;
        self.refresh();
        self.playing = playing;
    }

    pub(crate) fn fast_scrub(&self) -> bool {
        !self.player.exact_scrub
    }

    pub(crate) fn set_fast_scrub(&mut self, enabled: bool) {
        if self.fast_scrub() != enabled {
            self.player.exact_scrub = !enabled;
            if self.player.skimming() {
                self.refresh();
            }
            self.player.stats.telemetry.reset_scrub();
        }
    }

    pub(crate) fn preview_meter(&self) -> ([f32; 2], [f32; 2]) {
        let (levels, peaks) = self.player.meter.read();
        (if self.playing { levels } else { [-60.; 2] }, peaks)
    }

    pub(crate) fn reset_preview_meter(&self) {
        self.player.meter.reset();
    }

    pub(in crate::nle) fn preview_resyncs(&self) -> u64 {
        self.player.meter.reanchors() as u64
    }

    pub(crate) fn preview_detail(&self) -> String {
        let player = &self.player;
        let active = self.current();
        let at = self.position.min(active.duration().saturating_sub(1));
        let asset = active
            .clips
            .iter()
            .filter(|c| c.start <= at && at < c.end() && active.visible(c))
            .max_by_key(|c| c.lane)
            .and_then(|clip| active.assets.get(&clip.asset));
        let file = asset.and_then(|a| player.video.as_ref()?.get(&a.id));
        let route = player.stats.telemetry.path(self.monitor_mode(), self.view);
        let tier = match (asset, file, route) {
            _ if player.active_hd.as_ref().is_some_and(|hd| hd.hardware()) => if cfg!(windows) {"Prepared · Media Foundation"} else {"Prepared · VideoToolbox"},
            _ if player.active_hd.is_some() => "Prepared HD",
            (_, _, Some(path)) if path != "Decoder" => path,
            (Some(a), Some(p), _) if player.proxies_hd.get(&a.id) == Some(p) => "1080p proxy",
            (Some(a), Some(p), _) if player.proxies.get(&a.id) == Some(p) => "540p proxy",
            (Some(_), _, _) => self.held_quality().unwrap_or("Original"),
            _ => "Canvas",
        };
        let full = if cfg!(windows) && player.skimming() {
            player.full_motion && self.held_quality() != Some("540p proxy")
        } else {
            player.video.is_none() || player.full_motion
        };
        let (w, h) = render::size(matches!(self.view, CanvasView::Vertical), full);
        let source = asset
            .map(|a| format!("{}×{} ", a.width, a.height))
            .unwrap_or_default();
        let mode = self.monitor_mode().name();
        let indexing = if !player.original && player.direct.pending() { " · Indexing media" } else { "" };
        format!("{mode} · {source}{tier} → {w}×{h}{indexing}")
    }
}

impl Player {
    pub(in crate::nle) fn select_quality(&mut self, quality: &str) -> bool {
        self.quality = match quality {
            "Original" | "Auto" => Quality::Auto,
            "1080p" => Quality::Hd,
            "540p" => Quality::Compact,
            _ => return false,
        };
        self.original = quality == "Original";
        if self.quality != Quality::Hd {
            self.hd = Default::default();
        }
        true
    }

    // Capture a single path snapshot per transport generation. A derivative
    // arriving mid-play must never change time mapping or decoder identity.
    pub(super) fn motion_paths(
        &mut self,
        original: &Arc<Paths>,
        _view: CanvasView,
        skim: bool,
    ) -> Arc<Paths> {
        let exact = self.original || (skim && self.exact_scrub);
        // Prefer uninterrupted playback for Auto. Even a single graded
        // 1080p output can exceed the frame budget on the reference Air.
        self.full_motion = exact || self.quality == Quality::Hd || (self.quality==Quality::Auto && self.use_direct);
        let mut video = original.clone();
        let mut intra = Intra::new();

        for (id, source) in original.iter() {
            let hd = || self.proxies_hd.get(id).filter(|p| p.is_file());
            let compact = || self.proxies.get(id).filter(|p| p.is_file());
            let candidate = match (exact, self.quality) {
                (true, _) => None,
                (_, Quality::Hd) => hd(),
                (_, Quality::Auto) => compact().or_else(hd),
                (_, Quality::Compact) => compact(),
            }
            .or_else(|| {
                if (self.proxies_hd.contains_key(id) || self.proxies.contains_key(id))
                    && absent(source)
                {
                    hd().or_else(compact)
                } else {
                    None
                }
            });
            if let Some(path) = candidate {
                if original.get(id) != Some(path)
                    && matches!(
                        path.file_name().and_then(|name| name.to_str()),
                        Some(analysis::proxy_cache::INTRA_FILE | analysis::proxy_cache::HD_FILE)
                    )
                {
                    intra.insert(id.clone());
                }
                Arc::make_mut(&mut video).insert(id.clone(), path.clone());
            }
        }
        self.intra = Arc::new(intra);
        self.video = Some(video.clone());
        video
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quality_snapshot_never_upscales_a_compact_proxy_for_hd_or_exact_scrub() {
        let temp = tempfile::tempdir().unwrap();
        let file = |name: &str| {
            let path = temp.path().join(name);
            std::fs::write(&path, []).unwrap();
            path
        };
        let source = file("source");
        let hd = file("large");
        let low = file("compact");
        let originals = Arc::new(Paths::from([("id".into(), source.clone())]));
        let mut p = Player::default();
        p.proxies.insert("id".into(), low.clone());
        let request = |p: &mut Player, quality: &str| {
            assert!(p.select_quality(quality));
            p.motion_paths(&originals, CanvasView::Both, true)["id"].clone()
        };
        assert_eq!(request(&mut p, "Auto"), low);
        assert!(!p.full_motion);
        assert_eq!(request(&mut p, "1080p"), source);
        assert!(p.full_motion);
        p.proxies_hd.insert("id".into(), hd.clone());
        assert_eq!(request(&mut p, "1080p"), hd);
        assert_eq!(request(&mut p, "Original"), source);
        assert_eq!(request(&mut p, "540p"), low);
        p.exact_scrub = true;
        assert_eq!(request(&mut p, "540p"), source);
        assert_eq!(
            p.motion_paths(&originals, CanvasView::Both, false)["id"],
            low
        );
        assert_eq!(originals["id"], source);
        assert!(!p.select_quality("360p"));
        std::fs::remove_file(&source).unwrap();
        assert_eq!(request(&mut p, "Original"), hd);
        assert_eq!(request(&mut p, "540p"), hd);
        std::fs::remove_file(&hd).unwrap();
        assert_eq!(request(&mut p, "1080p"), low);
        std::fs::write(&source, []).unwrap();
        assert_eq!(request(&mut p, "Original"), source);
        assert_eq!(originals["id"], source);
    }
}

#[cfg(test)]
mod held_tests {
    use super::*;
    use anyhow::{ensure, Context};
    use producer_production_contract::editorial::Clip;

    #[test]
    fn offline_hold_prefers_complete_hd_then_compact_and_rechecks_original() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let file = root.join("missing.mp4");
        let hash = "3".repeat(64);
        let cache = root.join(format!("{hash}-30"));
        std::fs::create_dir(&cache)?;
        let mut edit = Edit::default();
        edit.fps = 30;
        edit.assets.insert(
            "a".into(),
            Asset {
                video: true,
                width: 3840,
                height: 2160,
                hash,
                frames: 60,
                ..Default::default()
            },
        );
        edit.clips.push(Clip {
            asset: "a".into(),
            lane: 1,
            start: 10,
            duration: 30,
            ..Default::default()
        });
        let doc = (
            Arc::new(edit),
            Arc::new(Paths::from([("a".into(), file.clone())])),
        );
        let hd = cache.join(analysis::proxy_cache::HD_FILE);
        let compact = cache.join(analysis::proxy_cache::INTRA_FILE);
        let mp4 = b"\0\0\0\x08ftyp\0\0\0\x09mdatX\0\0\0\x09moovX";
        std::fs::write(&hd, mp4)?;
        std::fs::write(&compact, mp4)?;
        let resolve = |at| {
            let mut snap = doc.clone();
            (resolve_hold(&mut snap, at, root), snap.1["a"].clone())
        };
        assert_eq!(resolve(9), (0, file.clone()));
        assert_eq!(resolve(40), (0, file.clone()));
        assert_eq!(resolve(10), (1080, hd.clone()));
        std::fs::write(&hd, b"partial")?;
        assert_eq!(resolve(11), (540, compact.clone()));
        std::fs::write(&file, b"back")?;
        assert_eq!(resolve(11), (0, file.clone()));
        std::fs::remove_file(&file)?;
        std::fs::remove_file(&compact)?;
        assert_eq!(resolve(11), (0, file.clone()));
        assert_eq!(doc.1["a"], file);
        Ok(())
    }

    #[test]
    #[ignore = "requires disconnected camera media, a populated HD cache and bundled ffmpeg"]
    fn private_offline_pause_both_views() -> Result<()> {
        let root = PathBuf::from(std::env::var("PRODUCER_MONITOR_FIXTURE")?);
        let (edit, paths) = storage::load(&root)?.context("missing studio")?;
        let mut player = Player::default();
        player.cache_root = root.join("Editorial/Cache");
        let surfaces = [NativeSurface::new(), NativeSurface::new()];
        let doc = (Arc::new(edit), Arc::new(paths));
        let mut times: Vec<u64> = doc
            .0
            .clips
            .iter()
            .filter(|c| doc.0.visible(c))
            .map(|c| c.start + c.duration / 2)
            .collect();
        if let Ok(at) = std::env::var("PRODUCER_PAUSE_FRAME") {
            times.insert(0, at.parse()?);
        }
        ensure!(!times.is_empty());
        for at in times {
            let mut held = doc.clone();
            ensure!(resolve_hold(&mut held, at, &player.cache_root) == 1080);
            let prev = surfaces.each_ref().map(|s| s.latest().map(|f| f.id));
            player.start(
                doc.0.clone(),
                doc.1.clone(),
                at,
                false,
                CanvasView::Both,
                surfaces.clone(),
            );
            let start = Instant::now();
            loop {
                if let Some((_, _, err)) = player.poll() {
                    ensure!(err.is_none(), "frame {at}: {err:?}");
                    break;
                }
                ensure!(start.elapsed() < Duration::from_secs(15), "pause timeout");
                thread::sleep(Duration::from_millis(10));
            }
            ensure!(player.stats.held_proxy.load(Ordering::Relaxed) == 1080);
            for (i, surface) in surfaces.iter().enumerate() {
                let frame = surface.latest().context("cleared surface")?;
                ensure!(Some(frame.id) != prev[i]);
                let (w, h) = render::size(i == 1, true);
                ensure!(frame.size == [w as u32, h as u32]);
                let data = render::command(&held.0, &held.1, at, 1, Target::FullPicture(i == 1))?
                    .output()?;
                ensure!(data.status.success() && data.stdout.len() == w * h * 3 / 2);
                ensure!(
                    data.stdout[..w * h].iter().any(|&y| y > 60),
                    "black frame {at}"
                );
            }
            let out = player.cache_root.join("never-rendered.mp4");
            ensure!(render::command(&doc.0, &doc.1, at, 1, Target::Movie(false, &out)).is_err());
            eprintln!("frame {at} HD both views, delivery blocked");
        }
        Ok(())
    }
}

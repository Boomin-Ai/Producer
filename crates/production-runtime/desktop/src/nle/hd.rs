//! Explicit, private HD renders for expensive timelines. A render belongs
//! to one immutable document identity, local path snapshot and orientation.
//! It cannot enter export, the studio output graph, or the audio mixer.
use super::*;
use anyhow::{ensure, Context};
use std::{fs, process::Command, sync::atomic::AtomicBool};

#[path="hd_store.rs"]
mod store;
#[cfg(windows)]
#[path="windows_ranges.rs"]
pub(super) mod ranges;

const MIB: u64 = 1024 * 1024;
const BUDGET: u64 = 384 * MIB;
const RESERVE: u64 = 2048 * MIB;
const PREFIX: &str = "private-motion-";
const FILES: [&str; 2] = ["wide.mp4", "tall.mp4"];

#[derive(Clone)]
struct Scope {
    doc: Document,
    view: CanvasView,
    epoch: u64,
    timeline: String,
    project: String,
}
impl Scope {
    fn matches(&self, edit: &Arc<Edit>, paths: &Arc<Paths>, view: CanvasView) -> bool {
        self.view == view && Arc::ptr_eq(&self.doc.0, edit) && Arc::ptr_eq(&self.doc.1, paths)
    }

    fn capture(session: &Session) -> Self {
        Self {
            doc: (session.edit.clone(), session.paths.clone()),
            view: session.view,
            epoch: session.epoch.load(Ordering::Acquire),
            project: session.project_id().to_owned(),
            timeline: session.timeline_id().to_owned(),
        }
    }

    fn current(&self, session: &Session) -> bool {
        session.preview_quality() == "1080p"
            && self.epoch == session.epoch.load(Ordering::Acquire)
            && self.timeline == session.timeline_id()
            && self.project == session.project_id()
            && self.view == session.view
            && Arc::ptr_eq(&self.doc.1, &session.paths)
            && (Arc::ptr_eq(&self.doc.0, &session.edit) || same_picture(&self.doc.0, &session.edit))
    }
}

// Audio always uses the new edit. A gain, fade, mute, solo, pan, or name
// change shouldn't throw away an expensive HD render. Compare the complete
// clip after removing only known audio fields, so new fields default to
// invalidating the cache. Never use revision alone to identify an edit.
fn same_picture(a: &Edit, b: &Edit) -> bool {
    if a.fps != b.fps
        || a.assets != b.assets
        || a.titles != b.titles
        || a.clips.len() != b.clips.len()
    {
        return false;
    }
    a.clips.iter().zip(&b.clips).all(|(old, next)| {
        if a.visible(old) != b.visible(next) {
            return false;
        }
        if old == next {
            return true;
        }
        let mut old = old.clone();
        old.muted = next.muted;
        old.gain_db = next.gain_db;
        old.fade_in = next.fade_in;
        old.fade_out = next.fade_out;
        if let (Some(a), Some(b)) = (&mut old.transition, &next.transition) {
            a.audio_crossfade = b.audio_crossfade;
        }
        old.transform.pan = next.transform.pan;
        if old.transform.keys != next.transform.keys {
            let picture_keys =
                |k: &&producer_production_contract::editorial::Keyframe| k.property != "gainDb";
            if !old.transform.keys.iter().filter(picture_keys).eq(next
                .transform
                .keys
                .iter()
                .filter(picture_keys))
            {
                return false;
            }
            old.transform.keys.clone_from(&next.transform.keys);
        }
        old == *next
    })
}

#[derive(Clone)]
pub(super) struct Prepared {
    scope: Scope,
    readers: Arc<[intra::Decoder;2]>,
    dir: Arc<tempfile::TempDir>,
    bytes: u64,
    location: Option<PathBuf>,
    #[cfg(debug_assertions)] reused:bool,
}

impl Prepared {
    fn path(&self, i: usize) -> PathBuf {
        self.dir.path().join(FILES[i])
    }

    pub(super) fn hardware(&self) -> bool {
        (0..2).filter(|&i|enabled(self.scope.view,i)).all(|i|self.readers[i].available())
    }
    pub(super) fn decoder(&self,i:usize) -> Option<&intra::Decoder> {
        let d=&self.readers[i];
        d.open(&self.path(i),i==1,&self.scope.doc.0).then_some(d)
    }

    // Following a drag we can keep both all-I files open for a bounded
    // interval. Interleave the two streams at the same rate as reader::frame
    // does for unprepared media. Isolated probes retain the single-view path.
    pub(super) fn scrub_command(&self, view: CanvasView, start: u64, frames: u64) -> Command {
        if view != CanvasView::Both {
            return self
                .command(usize::from(view == CanvasView::Vertical), start, frames)
                .cmd;
        }
        let fps = self.scope.doc.0.fps;
        let seconds = |n| format!("{:.9}", n as f64 / f64::from(fps));
        let mut cmd = Command::new(ffmpeg());
        cmd.args([
            "-nostdin",
            "-v",
            "error",
            "-copyts",
            "-start_at_zero",
            "-filter_complex_threads",
            "2",
        ]);
        for i in 0..2 {
            cmd.args(["-protocol_whitelist", "file,pipe", "-threads", "2", "-ss"])
                .arg(seconds(start))
                .arg("-t")
                .arg(seconds(frames + 3))
                .arg("-i")
                .arg(self.path(i));
        }
        let filter = format!("fps={fps},trim=start_pts={start},setpts=PTS-STARTPTS,format=nv12");
        cmd.arg("-filter_complex")
            .arg(format!("[0:V:0]{filter}[wide];[1:V:0]{filter}[tall]"))
            .args([
                "-map", "[wide]", "-map", "[tall]", "-an", "-sn", "-dn", "-threads", "1", "-t",
            ])
            .arg(seconds(frames))
            .args(["-f", "rawvideo", "-pix_fmt", "nv12", "pipe:1"]);
        cmd
    }

    pub(super) fn command(&self, i: usize, start: u64, frames: u64) -> render::Graph {
        let fps = self.scope.doc.0.fps;
        let mut cmd = Command::new(ffmpeg());
        // Every sample is a keyframe at the sequence's exact frame rate.
        cmd.args([
            "-nostdin",
            "-v",
            "error",
            "-protocol_whitelist",
            "file,pipe",
            "-copyts",
            "-start_at_zero",
            "-filter_threads",
            "2",
            "-threads",
            "2",
            "-ss",
        ])
        .arg(format!("{:.9}", start as f64 / f64::from(fps)))
        .arg("-i")
        .arg(self.path(i))
        .args(["-map", "0:V:0", "-an", "-sn", "-dn", "-vf"])
        .arg(format!(
            "fps={fps},trim=start_pts={start},setpts=PTS-STARTPTS"
        ))
        .arg("-frames:v")
        .arg(frames.to_string())
        .args([
            "-threads", "2", "-f", "rawvideo", "-pix_fmt", "nv12", "pipe:1",
        ]);
        render::Graph::private(cmd)
    }
}

struct Pending {
    // Delay a cold render until idle, but try to restore a completed pair
    // before the first still on a newly opened tab.
    resolving: Arc<AtomicBool>,
    started: Instant,
    scope: Scope,
    canceled: Arc<AtomicBool>,
    result: mpsc::Receiver<Result<Option<Prepared>>>,
}
impl Drop for Pending {
    fn drop(&mut self) {
        self.canceled.store(true, Ordering::Release);
    }
}

#[derive(Default)]
pub(super) struct Cache {
    #[cfg(windows)]
    pub(super) window:ranges::Window,
    // Build at most once for an idle, short Motion edit. Respect Clear HD
    // and explicit cancellations until a different picture is requested.
    warm: Option<(std::sync::Weak<Edit>, CanvasView)>,
    pending: Option<Pending>,
    ready: Option<Arc<Prepared>>,
}
impl Cache {
    pub(super) fn find(
        &self,
        edit: &Arc<Edit>,
        paths: &Arc<Paths>,
        view: CanvasView,
    ) -> Option<Arc<Prepared>> {
        let ready = self.ready.as_ref()?;
        if !ready.scope.matches(edit, paths, view)
            || (0..2)
                .filter(|&i| enabled(view, i))
                .any(|i| !ready.path(i).symlink_metadata().is_ok_and(|m| m.is_file()))
        {
            return None;
        }
        Some(ready.clone())
    }
}

// Count abandoned temporary folders against the same bound, never deleting
// any cache owned by another process. A failed render drops its staging dir.
fn available(root: &Path) -> Result<u64> {
    let mut limit = BUDGET;
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() || !entry.file_name().to_string_lossy().starts_with(PREFIX)
        {
            continue;
        }
        for file in fs::read_dir(entry.path())? {
            let file = file?;
            if file.file_type()?.is_file() {
                limit = limit.saturating_sub(file.metadata()?.len());
            }
        }
    }
    let free = analysis::proxy_cache::free(root).context("Could not check free space")?;
    Ok(limit.min(free.saturating_sub(RESERVE)))
}

#[cfg(any(test,debug_assertions))]
fn build(studio: &Path, scope: Scope, active: impl Fn() -> bool) -> Result<Prepared> {
    build_or_restore(studio, scope, active, None, false)?.context("HD render unavailable")
}

fn build_or_restore(studio: &Path, scope: Scope, active: impl Fn() -> bool, lookup: Option<&AtomicBool>, restore_only: bool) -> Result<Option<Prepared>> {
    let (edit, paths) = &scope.doc;
    let frames = edit.duration();
    ensure!(active(), "HD preview canceled");
    ensure!(frames > 0, "Add a clip before preparing HD");
    edit.validate().map_err(anyhow::Error::msg)?;
    ensure!(
        studio.is_absolute() && studio.symlink_metadata()?.is_dir(),
        "Invalid studio"
    );
    let mut root = studio.to_path_buf();
    for segment in ["Editorial", "Cache"] {
        root.push(segment);
        if !root.try_exists()? {
            fs::create_dir(&root)?;
        }
        ensure!(
            root.symlink_metadata()?.is_dir(),
            "Invalid preview directory"
        );
    }
    let mut options = fs::File::options();
    options.read(true).write(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let lock = options.open(root.join("private-motion.lock"))?;
    lock.try_lock().context("Another HD preview is rendering")?;
    let location=store::location(&root,&scope);
    let dir = tempfile::Builder::new().prefix(PREFIX).tempdir_in(&root)?;
    if let Some(path)=&location {
        if store::restore(path,dir.path(),scope.view){
            return finish(scope,dir,location,true).map(Some)
        }
    }
    // A source index can serve this edit immediately. A miss here must
    // never start a second, whole-timeline encode in the background.
    if restore_only { return Ok(None); }
    if let Some(resolving) = lookup {
        resolving.store(false, Ordering::Release);
        // Avoid expensive composition on every keystroke. Don't hold the
        // room lock while waiting for a cold edit to settle.
        lock.unlock()?;
        for _ in 0..18 {
            ensure!(active(), "HD preview canceled");
            thread::sleep(Duration::from_millis(50));
        }
        lock.try_lock().context("Another HD preview is rendering")?;
        if let Some(path) = &location {
            if store::restore(path, dir.path(), scope.view) {
                return finish(scope, dir, location, true).map(Some);
            }
        }
    }
    let limit = available(&root)?;
    let views = if matches!(scope.view, CanvasView::Both) {
        2
    } else {
        1
    };
    ensure!(
        frames.saturating_mul(160 * 1024 * views) <= limit,
        "Preview is too large for the HD cache. Try one monitor or a shorter edit."
    );
    let size = || {
        FILES
            .iter()
            .filter_map(|s| dir.path().join(s).metadata().ok())
            .map(|m| m.len())
            .sum::<u64>()
    };
    let started = Instant::now();
    let fits =
        || size() <= limit && analysis::proxy_cache::free(&root).is_some_and(|n| n > RESERVE);
    let current = || active() && started.elapsed() < Duration::from_secs(600) && fits();
    for (i, name) in FILES.iter().enumerate() {
        if !enabled(scope.view, i) {
            continue;
        }
        ensure!(current(), "HD preview canceled");
        let destination = dir.path().join(name);
        let graph = render::command(
            edit,
            paths,
            0,
            frames,
            Target::PreviewCache(i == 1, &destination, false),
        )?;
        let result = render::execute(graph, &current);
        ensure!(
            fits(),
            "Preview cache full. Try a shorter edit or one monitor."
        );
        ensure!(current(), "HD preview canceled or timed out");
        result.context("Could not render HD. Check that source media is online.")?;
        ensure!(
            analysis::proxy_cache::complete(&destination).is_some(),
            "Incomplete HD preview"
        );
    }
    ensure!(location==store::location(&root,&scope),"Source changed while rendering HD");
    if let Some(path)=&location {
        // A cache miss or unsupported filesystem must never break playback.
        let _=store::publish(path,dir.path(),scope.view,size());
    }
    finish(scope,dir,location,false).map(Some)
}

fn finish(scope:Scope,dir:tempfile::TempDir,location:Option<PathBuf>,_reused:bool)->Result<Prepared>{
    let bytes=FILES.iter().filter_map(|f|dir.path().join(f).metadata().ok()).map(|m|m.len()).sum();
    let prepared=Prepared {
        location,
        #[cfg(debug_assertions)] reused:_reused,
        scope,
        dir: Arc::new(dir),
        bytes,
        readers: Default::default(),
    };
    // Prepare on the cache worker, never on the pointer or audio threads.
    for i in 0..2 { if enabled(prepared.scope.view,i) {let _=prepared.decoder(i);} }
    Ok(prepared)
}

impl Session {
    pub(crate) fn hd_preview_label(&self) -> String {
        let cache = &self.player.hd;
        if cache.pending.is_some() {
            "Cancel HD render".into()
        } else if let Some(ready) = &cache.ready {
            format!("Clear HD · {} MB", ready.bytes.div_ceil(1_000_000))
        } else {
            "Prepare HD".into()
        }
    }

    pub(crate) fn prepare_hd_preview(&mut self) {
        self.player.hd.warm = Some((Arc::downgrade(&self.edit), self.view));
        if self.player.hd.pending.take().is_some() {
            self.status = "HD render canceled".into();
            return;
        }
        if let Some(old)=self.player.hd.ready.take() {
            if let Some(path)=&old.location{store::discard(path);}
            self.player.active_hd=None;
            self.status = "HD preview cleared".into();
            return;
        }
        if self.playing
            || self.review.is_some()
            || self.adjustment.is_some()
            || self.source_preview()
        {
            self.status = "Pause on the saved timeline to prepare HD".into();
            return;
        }
        if self.edit.duration() == 0 {
            self.status = "Add a clip before preparing HD".into();
            return;
        }
        self.set_preview_quality("1080p");
        self.queue_hd(false, false);
    }

    fn queue_hd(&mut self, automatic: bool, restore_only: bool) {
        let resolving = Arc::new(AtomicBool::new(automatic));
        let lookup = resolving.clone();
        let canceled = Arc::new(AtomicBool::new(false));
        let flag = canceled.clone();
        let studio = self.root.clone();
        let epoch = Arc::downgrade(&self.epoch);
        let scope = Scope::capture(self);
        let task = scope.clone();
        let wanted = scope.epoch;
        let (tx, result) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let active = || {
                !flag.load(Ordering::Acquire)
                    && epoch
                        .upgrade()
                        .is_some_and(|e| e.load(Ordering::Acquire) == wanted)
            };
            let _ = tx.send(build_or_restore(&studio, task, active, automatic.then_some(&*lookup), restore_only));
        });
        self.player.hd.pending = Some(Pending {
            started: Instant::now(),
            resolving,
            scope,
            canceled,
            result,
        });
        if !restore_only { self.status = "Rendering private HD preview…".into(); }
    }

    fn warm_motion_if_idle(&mut self) -> bool {
        if (cfg!(windows) && (self.player.direct.output_busy.load(Ordering::Acquire) || scheduler::pressure() >= 2))
            || !self.visible || !self.timeline || self.player.hd.ready.is_some()
            || self.player.hd.pending.is_some() || self.preview_quality() != "1080p"
            || self.review.is_some() || self.adjustment.is_some() || self.source_preview()
            || self.rendering.is_some() || self.playing || self.player.skimming() || self.root.as_os_str().is_empty()
        {
            return false;
        }
        let doc = Arc::downgrade(&self.edit);
        if self.player.hd.warm.as_ref().is_some_and(|(old, view)| doc.ptr_eq(old) && self.view == *view) {
            return false;
        }
        let restore_only = cfg!(windows) || self.player.direct.ready(&self.edit, &self.paths)
            || self.player.direct.pending();
        let eligible = self.edit.duration() > 0
            && self.edit.duration() <= 30 * u64::from(self.edit.fps)
            && (restore_only || self.edit.titles.iter().any(|t| t.style.motion.is_some()));
        self.player.hd.warm = Some((doc, self.view));
        if eligible {
            self.queue_hd(true, restore_only);
        }
        eligible
    }

    pub(in crate::nle) fn awaiting_hd(&self) -> bool {
        self.player.hd.pending.as_ref().is_some_and(|job| {
            job.resolving.load(Ordering::Acquire)
                && job.started.elapsed() < Duration::from_millis(850)
                && job.scope.current(self)
        })
    }

    pub(crate) fn poll_hd_preview(&mut self) -> bool {
        if self.visible && self.timeline && !self.player.original && !self.root.as_os_str().is_empty() {
            self.player.direct.warm_at(&self.edit,&self.paths,self.position);
            if !self.dirty && !self.playing && !self.player.skimming() && !self.player.exact_scrub
                && self.player.hd.ready.is_none() && self.player.hd.pending.is_none()
                && self.adjustment.is_none() && self.review.is_none() && !self.source_preview()
                && self.rendering.is_none() && self.player.direct.ready(&self.edit,&self.paths) {
                self.player.direct.prefetch(self.edit.clone(),self.position,self.view,self.player.token.clone(),self.preview_quality()!="540p");
            }
        }
        if self.warm_motion_if_idle() { return true; }
        let cache = &self.player.hd;
        if let Some(ready) = &cache.ready {
            if !ready.scope.current(self) {
                self.player.hd.ready = None;
                self.player.hd.warm = None;
                self.warm_motion_if_idle();
                return true;
            }
            if !Arc::ptr_eq(&ready.scope.doc.0, &self.edit) {
                Arc::make_mut(self.player.hd.ready.as_mut().unwrap())
                    .scope
                    .doc
                    .0 = self.edit.clone();
            }
            return false;
        }
        let Some(job) = &cache.pending else {
            return false;
        };
        let interrupted = (self.playing || self.player.skimming()) && !self.awaiting_hd();
        if !job.scope.current(self)
            || interrupted
            || self.adjustment.is_some()
            || self.review.is_some()
            || self.source_preview()
        {
            self.player.hd.pending = None;
            // A transport interruption is different from the explicit Cancel
            // button. On the next idle pause, retry the lookup automatically.
            self.player.hd.warm = None;
            self.status = "HD render canceled".into();
            return true;
        }
        match job.result.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(_) => self.status = "HD render interrupted".into(),
            Ok(Err(e)) => self.status = e.to_string(),
            Ok(Ok(None)) => {}
            Ok(Ok(Some(mut ready))) => {
                ready.scope.doc.0 = self.edit.clone();
                self.status = match (ready.hardware(), cfg!(windows)) {
                    (true,true) => "1080p ready · Media Foundation",
                    (true,false) => "1080p ready · VideoToolbox",
                    _ => "HD preview ready",
                }.into();
                self.player.hd.ready = Some(Arc::new(ready));
                if !self.playing && !self.player.skimming() && !self.player.exact_scrub {
                    self.dirty = true;
                    self.due = Instant::now();
                }
            }
        }
        self.player.hd.pending = None;
        true
    }
}

#[cfg(any(test,debug_assertions))]
impl Player {
    #[cfg(debug_assertions)]
    pub(in crate::nle) fn bench_reused(&self)->bool { self.hd.ready.as_ref().is_some_and(|r|r.reused) }
    pub(in crate::nle) fn bench_hd(
        &mut self,
        studio: &Path,
        doc: Document,
        view: CanvasView,
    ) -> Result<()> {
        let started = Instant::now();
        let prepared = build(
            studio,
            Scope {
                doc,
                view,
                epoch: 0,
                timeline: String::new(),
                project: String::new(),
            },
            || true,
        )?;
        eprintln!(
            "Prepared HD in {:?}, {:.2} MiB",
            started.elapsed(),
            prepared.bytes as f64 / MIB as f64
        );
        self.hd.ready = Some(Arc::new(prepared));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retain_hd_only_for_audio_and_name_edits_in_this_timeline() -> Result<()> {
        use producer_production_contract::editorial::Clip;
        let mut session = Session::default();
        assert!(session.player.select_quality("1080p"));
        let edit = Arc::make_mut(&mut session.edit);
        edit.assets.insert(
            "footage".into(),
            Asset {
                video: true,
                audio: true,
                ..Default::default()
            },
        );
        edit.clips.push(Clip {
            asset: "footage".into(),
            lane: 1,
            duration: 20,
            ..Default::default()
        });
        let mut scope = Scope::capture(&session);
        scope.timeline.push('x');
        assert!(!scope.current(&session));
        scope.timeline.pop();
        session.player.hd.ready = Some(Arc::new(Prepared {
            scope,
            dir: Arc::new(tempfile::tempdir()?),
            bytes: 0,
            location:None,
            #[cfg(debug_assertions)] reused:false,
            readers: Default::default(),
        }));
        let edit = Arc::make_mut(&mut session.edit);
        edit.revision += 1;
        edit.name = "Festival mix".into();
        edit.clips[0].gain_db = -6.;
        edit.clips[0].fade_out = 4;
        edit.clips[0].transform.pan = 0.5;
        producer_production_contract::editorial::put_key(
            &mut edit.clips[0].transform.keys,
            "gainDb",
            4,
            -6.,
        );
        edit.lanes.entry(1).or_default().muted = true;
        assert!(!session.poll_hd_preview());
        assert!(session.player.hd.ready.as_ref().unwrap().scope.matches(
            &session.edit,
            &session.paths,
            session.view
        ));
        let mut picture = (*session.edit).clone();
        picture.clips[0].transition = Some(Default::default());
        let mut sound = picture.clone();
        sound.clips[0].transition.as_mut().unwrap().audio_crossfade = true;
        assert!(same_picture(&picture, &sound));
        sound.clips[0].transition.as_mut().unwrap().frames += 2;
        assert!(!same_picture(&picture, &sound));
        let mut hidden = (*session.edit).clone();
        producer_production_contract::editorial::put_key(
            &mut hidden.clips[0].transform.keys,
            "opacity",
            4,
            0.2,
        );
        assert!(!same_picture(&session.edit, &hidden));
        hidden = (*session.edit).clone();
        hidden.lanes.entry(1).or_default().hidden = true;
        assert!(!same_picture(&session.edit, &hidden));
        Arc::make_mut(&mut session.edit).clips[0].grade.exposure = 0.1;
        assert!(session.poll_hd_preview());
        assert!(session.player.hd.ready.is_none());
        Ok(())
    }

    #[test]
    fn disk_key_tracks_visible_media_but_ignores_tab_and_mix_changes() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("source");
        fs::write(&path, b"first")?;
        let mut edit = Edit::default();
        edit.assets.insert("camera".into(), Asset {
            video: true, hash: "a".repeat(64), ..Default::default()
        });
        edit.clips.push(producer_production_contract::editorial::Clip {
            asset:"camera".into(), lane:1, duration:20, ..Default::default()
        });
        let mut scope = Scope {
            doc:(Arc::new(edit),Arc::new(Paths::from([("camera".into(),path.clone())]))),
            view:CanvasView::Both, epoch:1, project:String::new(), timeline:String::new()
        };
        let key = |s:&Scope|store::location(dir.path(),s).unwrap();
        let first=key(&scope);
        let edit = Arc::make_mut(&mut scope.doc.0);
        edit.revision+=1;
        edit.clips[0].gain_db=-4.;
        edit.lanes.entry(1).or_default().muted=true;
        edit.assets.insert("unused".into(), Asset::default());
        assert_eq!(key(&scope), first);
        scope.view=CanvasView::Vertical;
        assert_ne!(key(&scope), first);
        scope.view=CanvasView::Both;
        Arc::make_mut(&mut scope.doc.0).clips[0].grade.exposure=0.5;
        assert_ne!(key(&scope), first);
        Arc::make_mut(&mut scope.doc.0).clips[0].grade.exposure=0.;
        assert_eq!(key(&scope), first);
        fs::write(path, b"replacement")?;
        assert_ne!(key(&scope), first);
        Ok(())
    }

    #[test]
    fn incomplete_cache_never_restores_a_single_eye_of_a_pair() -> Result<()> {
        let root=tempfile::tempdir()?;
        let dir=root.path().join("pair");
        fs::create_dir(&dir)?;
        let sentinel=dir.join("unrelated.txt");
        fs::write(&sentinel,b"untouched")?;
        fs::write(dir.join(FILES[0]),b"truncated")?;
        let dest=tempfile::tempdir_in(root.path())?;
        assert!(!store::restore(&dir,dest.path(),CanvasView::Both));
        assert_eq!(fs::read_dir(dest.path())?.count(),0);
        assert_eq!(fs::read(sentinel)?,b"untouched");
        Ok(())
    }

    #[test]
    fn restore_only_does_not_render_on_a_miss() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut session = Session::default();
        session.apply(vec![Op::Title {
            value: producer_production_contract::editorial::Title {
                id: "overlay".into(), text: "Test".into(), duration: 30, ..Default::default()
            },
        }]);
        let lookup = AtomicBool::new(true);
        let result = build_or_restore(temp.path(), Scope::capture(&session), || true, Some(&lookup), true)?;
        assert!(result.is_none());
        assert!(lookup.load(Ordering::Acquire));
        assert_eq!(fs::read_dir(temp.path().join("Editorial/Cache"))?.count(), 1);
        Ok(())
    }

    #[test]
    fn same_revision_does_not_imply_same_timeline_and_cancel_is_immediate() {
        let edit = Arc::new(Edit::default());
        let paths = Arc::new(Paths::new());
        let scope = Scope {
            doc: (edit.clone(), paths.clone()),
            view: CanvasView::Both,
            epoch: 2,
            timeline: String::new(),
            project: String::new(),
        };
        assert!(scope.matches(&edit, &paths, CanvasView::Both));
        assert!(!scope.matches(&Arc::new((*edit).clone()), &paths, CanvasView::Both));
        assert!(!scope.matches(&edit, &Arc::new((*paths).clone()), CanvasView::Both));
        assert!(!scope.matches(&edit, &paths, CanvasView::Vertical));
        let canceled = Arc::new(AtomicBool::new(false));
        let (_, result) = mpsc::sync_channel(1);
        let job = Pending {
            started: Instant::now(),
            resolving: Arc::new(AtomicBool::new(false)),
            scope,
            canceled: canceled.clone(),
            result,
        };
        drop(job);
        assert!(canceled.load(Ordering::Acquire));
    }

    #[test]
    #[ignore = "requires packaged ffmpeg and 2 GiB free"]
    fn prepared_seek_preserves_exact_cut_and_clears_on_drop() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let source = temp.path().join("camera.mp4");
        let status = Command::new(ffmpeg())
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=black:s=320x180:r=30:d=0.5,drawbox=color=white:t=fill:enable='gte(n,7)'",
                "-c:v",
                "libx264",
                "-threads",
                "1",
            ])
            .arg(&source)
            .status()?;
        ensure!(status.success(), "camera fixture");
        let mut edit = Edit::default();
        let asset = storage::probe(&ffmpeg(), &source, edit.fps)?;
        let id = asset.id.clone();
        edit.assets.insert(id.clone(), asset);
        let edit = Arc::new(
            edit.apply(
                edit.revision,
                &[Op::Insert {
                    id: "camera".into(),
                    asset: id.clone(),
                    start: 0,
                    source_in: 4,
                    duration: 8,
                    lane: 1,
                }],
            )
            .map_err(anyhow::Error::msg)?,
        );
        let paths = Arc::new(Paths::from([(id, source)]));
        let scope = Scope {
            doc: (edit, paths),
            view: CanvasView::Both,
            epoch: 0,
            timeline: String::new(),
            project: String::new(),
        };
        let first = build(temp.path(), scope.clone(), || true)?;
        let location = first.location.clone().context("Expected a cacheable edit")?;
        let transient = first.dir.path().to_path_buf();
        drop(first);
        assert!(!transient.exists());
        assert!(location.is_dir());
        let mut reopened = scope;
        let doc = Arc::make_mut(&mut reopened.doc.0);
        doc.revision += 10;
        doc.name.push_str(" · remix");
        doc.clips[0].gain_db = -8.;
        let prepared = build(temp.path(), reopened, || true)?;
        #[cfg(debug_assertions)]
        assert!(prepared.reused);
        // The open player's links must survive Clear HD and LRU eviction.
        store::discard(&location);
        assert!(!location.exists());
        let dir = prepared.dir.path().to_path_buf();
        for i in 0..2 {
            for (at, expected) in [(0, 16u8), (2, 16), (3, 235), (7, 235), (1,16)] {
                #[cfg(windows)]
                {
                    let mut nv = vec![0u8; 1920*1080*3/2];
                    let (y,uv) = nv.split_at_mut(1920*1080);
                    ensure!(prepared.decoder(i).context("MF reader unavailable")?.read(at,y,uv), "MF frame {at}");
                    ensure!(y.iter().all(|v| v.abs_diff(expected) <= 2), "wrong MF frame {at}");
                    ensure!(uv.iter().all(|v| v.abs_diff(128) <= 2), "padded MF chroma {at}");
                }
                let out = prepared.command(i, at, 1).output()?;
                assert!(out.status.success());
                assert_eq!(out.stdout.len(), 1920 * 1080 * 3 / 2);
                assert!(out.stdout[0].abs_diff(expected) <= 2, "frame {at}");
            }
        }
        // Follow the exact brightness change across the cut, including a
        // reverse jump and the last sample, without returning another view.
        let token = Arc::new(AtomicU64::new(42));
        let stats = Stats::default();
        let mut job = Adjustment {
            #[cfg(windows)] piece: None,
            indexed_hold: false,
            #[cfg(windows)]
            scrub: None,
            display: None,
            direct: None,
            token: 42,
            at: 0,
            doc: prepared.scope.doc.clone(),
            prepared: Some(Arc::new(prepared)),
            intra: Arc::default(),
            full: true,
            hold: false,
            grading: false,
            view: CanvasView::Both,
            surfaces: [NativeSurface::new(), NativeSurface::new()],
            update: None,
            requested: Instant::now(),
        };
        let mut readers = reader::Readers::default();
        for at in [0, 1, 2, 3, 4, 2, 1, 7] {
            job.at = at;
            let packet = readers.frame(&job, &token, &stats).expect("prepared seek");
            assert_eq!(packet.len(), 2);
            for (i, bytes) in packet {
                let reference = job.prepared.as_ref().unwrap().command(i, at, 1).output()?;
                assert!(reference.status.success());
                assert!(
                    bytes.as_ref() == &reference.stdout[..],
                    "frame {at} view {i}"
                );
            }
        }
        assert!(stats.prefetch_hits.load(Ordering::Relaxed) >= 4);
        drop(readers);
        drop(job);
        assert!(!dir.exists());
        Ok(())
    }
}

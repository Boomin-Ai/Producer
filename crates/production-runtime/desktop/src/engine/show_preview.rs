//! Private native set renderer. Only the editor advances time. The worker
//! consumes the most recent requested shot and shares live input frames.
use super::*;
use producer_production_contract::editorial::Edit;
use producer_production_core::timeline_graph::TimelineGraph;
use rune::NativeSurface;

struct Request {
    project: Arc<RoomProject>,
    generation: u64,
    segment: String,
    show: String,
    cue: Option<u64>,
    clock: Arc<set_camera::PreviewClock>,
    upcoming: Vec<(String, Option<u64>)>,
}
type Output = Arc<Mutex<Option<Arc<Shared>>>>;
type Key = (u64, String, String, usize, Option<u64>, Arc<Edit>);

fn same_shot(
    project: &RoomProject,
    show: &str,
    segment: &str,
    a: Option<u64>,
    b: Option<u64>,
) -> bool {
    if a == b {
        return true;
    }
    let Some(lane) = show_lane::lane(project, show, segment) else {
        return false;
    };
    a.and_then(|ms| lane.get(&ms))
        .zip(b.and_then(|ms| lane.get(&ms)))
        .is_some_and(|(left, right)| right.same_prepared_shot(left))
}

struct Worker {
    output: Output,
    tx: mpsc::Sender<Request>,
    error: mpsc::Receiver<(u64, String)>,
    source: Option<Arc<RoomProject>>,
    generation: Arc<AtomicU64>,
    last: Option<Key>,
    clock: Arc<set_camera::PreviewClock>,
    times: [f64; 2],
    delivery: Arc<Mutex<Delivery>>,
    requested: Instant,
    latency: Option<Duration>,
}

pub(crate) struct Player {
    graph: Option<TimelineGraph>,
    worker: Option<Worker>,
    pub(crate) surfaces: [NativeSurface; 2],
    pub(crate) showing: bool,
    pub(crate) wake: Option<rune::Waker>,
    pub(crate) error: Option<String>,
}
impl Default for Player {
    fn default() -> Self {
        Self {
            worker: None,
            graph: None,
            surfaces: std::array::from_fn(|_| NativeSurface::new()),
            showing: false,
            wake: None,
            error: None,
        }
    }
}

fn render_jobs(
    handle: Arc<Handle>,
    output: Output,
    rx: mpsc::Receiver<Request>,
    error: mpsc::Sender<(u64, String)>,
    latest: Arc<AtomicU64>,
) {
    let mut cache = crate::visuals::VisualCache::new(&handle.root);
    let mut worker: Option<PreviewRuntime> = None;
    // Repeated blocks share immutable preparation. Clock, decoder and frame
    // state stay request-local. A changed document invalidates all entries.
    type Shot = (String, String, Option<u64>);
    type Saved = (
        Shot,
        Arc<RoomProject>,
        Arc<Plan>,
        Arc<crate::visuals::Visuals>,
        crate::global_cues::Visibility,
    );
    let mut ready = std::collections::VecDeque::<Saved>::new();
    let mut source = None::<Arc<RoomProject>>;
    let mut warm = std::collections::VecDeque::<Request>::new();
    loop {
        // Prepare upcoming distinct shots only when no interactive work is pending.
        let (mut request, mut background) = if warm.is_empty() {
            match rx.recv() {
                Ok(r) => (r, false),
                Err(_) => break,
            }
        } else {
            match rx.recv_timeout(Duration::from_millis(24)) {
                Ok(r) => (r, false),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(_) => (warm.pop_front().unwrap(), true),
            }
        };
        for newer in rx.try_iter() {
            request = newer;
            background = false;
        }
        let revision = request.generation;
        if !background {
            warm.clear();
        }
        let result = (|| -> Result<()> {
            let Request {
                project: original,
                generation: _,
                show,
                segment,
                cue,
                clock,
                upcoming,
            } = request;
            if source.as_ref().is_none_or(|s| !Arc::ptr_eq(s, &original)) {
                ready.clear();
                source = Some(original.clone());
            }
            let key = (show.clone(), segment.clone(), cue);
            let reusable = !handle.root.join("movie.json").exists()
                && take_asset_hash(&original).is_none()
                && crate::weather::CitySlot::Primary
                    .location(&handle.root)
                    .is_none();
            if reusable && !background {
                for (next, mark) in upcoming {
                    if !ready
                        .iter()
                        .any(|x| x.0 .0 == show && x.0 .1 == next && x.0 .2 == mark)
                    {
                        warm.push_back(Request {
                            project: original.clone(),
                            generation: revision,
                            segment: next,
                            show: show.clone(),
                            cue: mark,
                            clock: Default::default(),
                            upcoming: vec![],
                        });
                    }
                }
            }
            if background && !reusable {
                return Ok(());
            }
            // A first compile may have been superseded before it started
            // the worker. A cached Layout needs an existing renderer.
            if !reusable || worker.is_none() {
                ready.clear();
            }
            let cached = ready.iter().position(|entry| {
                let (saved_show, saved_segment, saved_cue) = &entry.0;
                saved_show == &show && saved_segment == &segment
                    && same_shot(&original, &show, &segment, *saved_cue, cue)
            });
            let prepared = if let Some(index) = cached {
                if background {
                    return Ok(());
                }
                let entry = ready.remove(index).unwrap();
                let op = RenderOp::Layout {
                    project: entry.1.clone(),
                    plan: entry.2.clone(),
                    visuals: entry.3.clone(),
                    editorial: Some((clock, entry.4.clone())),
                    revision,
                };
                ready.push_front(entry);
                op
            } else {
                let mut project = (*original).clone();
                if show.is_empty() {
                    // Private source timeline preview. Never take this layout on Program.
                    project.mount_set(
                        Some(segment.clone()),
                        Some(crate::model::SetLayoutPair {
                            landscape: "stage-landscape".into(),
                            vertical: "stage-vertical".into(),
                        }),
                    )?;
                } else {
                    project.enter_segment(&show, &segment)?;
                }
                let saved = cue
                    .map(|ms| {
                        show_lane::lane(&project, &show, &segment)
                            .and_then(|l| l.get(&ms))
                            .cloned()
                            .context("This cue is no longer in the source show")
                    })
                    .transpose()?;
                if let Some(c) = &saved {
                    c.apply(&mut project)?;
                }
                let live = project.live_set()?;
                let set = &live.production.sets[&live.scene];
                let mut visible = crate::global_cues::Visibility::new();
                for actions in set.actions.values() {
                    if let [producer_production_contract::Action::EmitCue { cue }] =
                        actions.as_slice()
                    {
                        if let Some(default) = crate::global_cues::default_visibility(set, cue) {
                            visible.insert(
                                cue.clone(),
                                saved
                                    .as_ref()
                                    .and_then(|c| c.visible.get(cue))
                                    .copied()
                                    .unwrap_or(default),
                            );
                        }
                    }
                }
                // The same validation and plan reuse as the Layouts accordion.
                // Never share decoder state across external movies or takes.
                let simple = reusable && take_asset_hash(&live).is_none();
                if background && !simple {
                    return Ok(());
                }
                if !simple {
                    ready.clear();
                }
                let fast = worker.as_ref().filter(|_| simple);
                let mut op = if let Some(w) = fast {
                    w.render
                        .prepare_layout(live, revision, &mut cache, &handle.root)?
                } else {
                    prepare_publish(&handle.root, live, 0., false, revision, &mut cache)?
                };
                match &mut op {
                    RenderOp::Publish {
                        project,
                        plan,
                        visuals,
                        editorial,
                        ..
                    }
                    | RenderOp::Layout {
                        project,
                        plan,
                        visuals,
                        editorial,
                        ..
                    } => {
                        if simple {
                            ready.push_front((
                                key,
                                project.clone(),
                                plan.clone(),
                                visuals.clone(),
                                visible.clone(),
                            ));
                            ready.truncate(8);
                        }
                        *editorial = Some((clock, visible));
                    }
                    _ => unreachable!(),
                }
                if let RenderOp::Publish { playing, .. } = &mut op {
                    *playing = false;
                }
                op
            };
            // Compilation can outlive a quick drag across several shots.
            if background || latest.load(Ordering::Acquire) != revision {
                return Ok(());
            }
            if worker.is_none() {
                let RenderOp::Publish {
                    project,
                    plan,
                    visuals,
                    ..
                } = &prepared
                else {
                    bail!("Missing set frame")
                };
                worker = Some(start_prepared_preview(
                    &handle,
                    project.clone(),
                    plan.clone(),
                    visuals.clone(),
                    output.clone(),
                )?);
            }
            let render = &worker.as_ref().unwrap().render;
            render.request(prepared)?;
            Ok(())
        })();
        if let Err(e) = result {
            if background {
                continue;
            }
            let _ = error.send((revision, e.to_string()));
        }
    }
    if let Some(w) = worker {
        drop(w.render);
        let _ = w.worker.join();
    }
}

// Use the same pair-completion notification as the Program monitor. Copying
// both outputs inside a UI poll used to cost an extra desk redraw per picture.
// Each worker owns fresh surfaces, so a closing room cannot repaint a new one.
#[derive(Default)]
struct Delivery {
    generation: u64,
    first: Option<Instant>,
    times: [f64; 2],
}
fn monitor(
    output: Output,
    latest: Arc<AtomicU64>,
    delivery: std::sync::Weak<Mutex<Delivery>>,
    surfaces: [NativeSurface; 2],
    wake: Option<rune::Waker>,
) {
    let mut times = [0.; 2];
    while delivery.strong_count() != 0 {
        let Some(bus) = output.lock().unwrap().clone() else {
            std::thread::park_timeout(Duration::from_millis(5));
            continue;
        };
        bus.monitor_reader.get_or_init(std::thread::current);
        let generation = latest.load(Ordering::Acquire);
        let pair = [bus.frame(3), bus.frame(4)];
        if generation != 0
            && pair[0]
                .as_ref()
                .zip(pair[1].as_ref())
                .is_some_and(|(a, b)| a.at == b.at)
            && pair.iter().enumerate().all(|(i, f)| {
                f.as_ref()
                    .is_some_and(|f| f.generation == generation && f.at > times[i])
            })
        {
            let Some(slot) = delivery.upgrade() else {
                break;
            };
            let mut ok = true;
            for (i, frame) in pair.iter().flatten().enumerate() {
                if generation != latest.load(Ordering::Acquire)
                    || !crate::rune_studio::publish_show_frame(
                        &surfaces[i],
                        frame,
                        (frame.at * 1e9) as u64,
                    )
                {
                    ok = false;
                    break;
                }
            }
            if ok && generation == latest.load(Ordering::Acquire) {
                times = pair.map(|v| v.unwrap().at);
                let mut state = slot.lock().unwrap();
                if state.generation != generation {
                    state.first = Some(Instant::now());
                    state.generation = generation;
                }
                state.times = times;
                drop(state);
                if let Some(signal) = &wake {
                    signal();
                }
            }
        }
        std::thread::park_timeout(Duration::from_millis(34));
    }
}

impl Worker {
    fn start(
        handle: &Arc<Handle>,
        surfaces: [NativeSurface; 2],
        wake: Option<rune::Waker>,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let (err, error) = mpsc::channel();
        let output = Output::default();
        let h = handle.clone();
        let target = output.clone();
        let generation = Arc::new(AtomicU64::new(0));
        let delivery = Arc::new(Mutex::new(Delivery::default()));
        let slot = Arc::downgrade(&delivery);
        let bus = target.clone();
        let token = generation.clone();
        std::thread::spawn(move || monitor(bus, token, slot, surfaces, wake));
        let latest = generation.clone();
        std::thread::spawn(move || render_jobs(h, target, rx, err, latest));
        Self {
            tx,
            output,
            error,
            last: None,
            generation,
            source: None,
            clock: Default::default(),
            times: [0.; 2],
            requested: Instant::now(),
            delivery,
            latency: None,
        }
    }
}

impl Player {
    pub(crate) fn cached_graph(&self, e: &Arc<Edit>) -> Option<&TimelineGraph> {
        self.graph.as_ref().filter(|g| g.matches(e))
    }

    pub(crate) fn graph(&mut self, e: &Arc<Edit>) -> &TimelineGraph {
        TimelineGraph::current(&mut self.graph, e);
        self.graph.as_ref().unwrap()
    }

    pub(crate) fn readout(&self) -> String {
        if self.error.is_some() {
            return "Preview unavailable".into();
        }
        match self.worker.as_ref().and_then(|w| w.latency) {
            Some(elapsed) => format!("Show · {} ms", elapsed.as_millis()),
            None => "Loading shot…".into(),
        }
    }

    pub(crate) fn update(
        &mut self,
        handle: &Arc<Handle>,
        s: &Snapshot,
        e: &Arc<Edit>,
        frame: u64,
        active: bool,
    ) -> bool {
        self.drive(handle, s, e, frame, active, None)
    }

    pub(crate) fn drive(
        &mut self,
        handle: &Arc<Handle>,
        s: &Snapshot,
        e: &Arc<Edit>,
        frame: u64,
        active: bool,
        stage: Option<&str>,
    ) -> bool {
        let previous = self.showing;
        self.showing = false;
        if !active || (e.show_run.is_none() && stage.is_none()) {
            self.worker = None;
            self.error = None;
            if e.show_run.is_none() && stage.is_none() { self.graph = None; }
            return previous;
        }
        TimelineGraph::current(&mut self.graph, e);
        let graph = self.graph.as_ref().unwrap();
        let at = frame.min(graph.duration().saturating_sub(1));
        let run = e.show_run.as_ref();
        let (show, segment, i, ticks, cue) = if let Some(run) = run {
            let Some(shot) = graph.shot(at) else {
                self.worker = None;
                return previous;
            };
            if s.project
                .production
                .shows
                .get(&run.show)
                .is_none_or(|x| x.set != run.set)
            {
                self.error = Some("Source show unavailable".into());
                self.worker = None;
                return previous;
            }
            (run.show.as_str(), shot.segment, shot.index, shot.ticks, shot.cue_ms)
        } else {
            ("", stage.unwrap(), 0, producer_production_core::timeline_graph::samples(at,e.fps), None)
        };
        let worker = self.worker.get_or_insert_with(|| {
            self.surfaces = std::array::from_fn(|_| NativeSurface::new());
            Worker::start(handle, self.surfaces.clone(), self.wake.clone())
        });
        // A media-only change leaves the current shot and camera graph warm.
        // Distinguish tabs at the same revision, index and cue by actual segment.
        // A moved destination changes the camera interpolation even before
        // the playhead crosses that cue. Reuse the shot for media-only edits.
        // A prepared shot owns the whole camera track. Compare the two
        // snapshots even for a large seek, without stepping through cues.
        if worker.last.as_ref().is_none_or(|k| k.0 != s.revision || k.1 != show
            || k.2 != segment || k.3 != i || !same_shot(&s.project, show, segment, k.4, cue)
            || (!Arc::ptr_eq(&k.5, e) && (k.5.fps != e.fps ||
                k.5.show_run.as_ref().and_then(|r| r.segments.get(i)).map(|b| &b.cues)
                != run.map(|r| &r.segments[i].cues)))) {
            let key = (s.revision, show.to_owned(), segment.to_owned(), i, cue, e.clone());
            worker.requested = Instant::now();
            worker.latency = None;
            if worker
                .last
                .as_ref()
                .is_none_or(|old| old.0 != key.0)
            {
                worker.source = Some(Arc::new(s.project.clone()));
            }
            worker.last = Some(key);
            let mut cameras = set_camera::CameraTrack::default();
            if let (Some(run), Some(lane)) = (run, show_lane::lane(&s.project, show, segment)) {
                for (&frame, ms) in &run.segments[i].cues {
                    if let Some(cue) = lane.get(ms) {
                        cameras.insert(producer_production_core::timeline_graph::samples(frame, e.fps), cue);
                    }
                }
            }
            worker.clock = Arc::new(set_camera::PreviewClock { ticks: AtomicU64::new(ticks), cameras });
            self.error = None;
            let mut upcoming = Vec::new();
            for block in run
                .into_iter()
                .flat_map(|r| r.segments.iter().skip(i + 1).chain(&r.segments[..i]))
            {
                let mark = block.cues.get(&0).copied();
                if (block.segment != segment || mark != cue)
                    && !upcoming
                        .iter()
                        .any(|(a, t)| a == &block.segment && *t == mark)
                {
                    upcoming.push((block.segment.clone(), mark));
                    if upcoming.len() == 5 {
                        break;
                    }
                }
            }
            if worker
                .tx
                .send(Request {
                    project: worker.source.as_ref().unwrap().clone(),
                    generation: worker.generation.fetch_add(1, Ordering::AcqRel) + 1,
                    show: show.to_owned(),
                    segment: segment.to_owned(),
                    cue,
                    clock: worker.clock.clone(),
                    upcoming,
                })
                .is_err()
            {
                self.error = Some("Show renderer stopped".into());
            }
        }
        worker.clock.ticks.store(ticks, Ordering::Release);
        let generation = worker.generation.load(Ordering::Acquire);
        for (id, e) in worker.error.try_iter() {
            if id == generation {
                self.error = Some(e);
            }
        }
        self.showing = !graph.covered(at);
        let mut changed = previous != self.showing;
        if let Ok(pair) = worker.delivery.try_lock() {
            if pair.generation == generation && worker.times != pair.times {
                worker.times = pair.times;
                if worker.latency.is_none() {
                    worker.latency = pair
                        .first
                        .map(|at| at.saturating_duration_since(worker.requested));
                    changed = true;
                }
                // With a window the paired wake redraws native surfaces directly.
                changed |= self.wake.is_none();
            }
        }
        changed
    }
}

#[cfg(test)]
#[test]
fn native_run_pictures_and_insert() -> Result<()> {
    let Some(dir) = std::env::var_os("PRODUCER_SHOW_LANE_CAPTURE").map(PathBuf::from) else {
        return Ok(());
    };
    let root = dir.join("../Studio").canonicalize()?;
    let (h, _commands, _plan) = initial_room(&root)?;
    let snapshot = h.snapshot();
    let mut n = crate::nle::Session::default();
    n.attach(&root);
    n.monitor(true);
    let fps = u64::from(n.edit.fps);
    anyhow::ensure!(n.edit.show_run.is_some(), "No run loaded: {}", n.status);
    let mut pictures = Vec::new();
    for t in [1, 9, 14, 18, 40] {
        n.seek(t * fps);
        let deadline = Instant::now() + Duration::from_secs(6);
        let started = platform::host_time();
        loop {
            n.tick(h.clone(), &snapshot);
            if let Some(e) = &n.show_picture.error {
                bail!("Set at {t}s: {e}");
            }
            if t == 14 && !n.show_picture.showing && n.surfaces.iter().all(|s| s.latest().is_some())
            {
                anyhow::ensure!(n.preview_issue.is_none(), "{:?}", n.preview_issue);
                break;
            }
            if n.show_picture.showing && platform::host_time() - started > 0.6 {
                let output = n
                    .show_picture
                    .worker
                    .as_ref()
                    .unwrap()
                    .output
                    .lock()
                    .unwrap()
                    .clone();
                if let Some(output) = output {
                    let mut both = vec![];
                    for view in 0..2 {
                        let f = output.frames[3 + view].lock().unwrap().clone();
                        if let Some(f) = f.filter(|f| f.at > started + 0.4) {
                            let mut pixels = vec![];
                            anyhow::ensure!(
                                f.write_stage_packet(&mut pixels),
                                "Missing show frame"
                            );
                            anyhow::ensure!(
                                pixels[4..4 + f.width * f.height].iter().any(|y| *y > 100),
                                "Black output"
                            );
                            both.push(pixels);
                        }
                    }
                    if both.len() == 2 {
                        for (v, frame) in both.iter().enumerate() {
                            fs::write(dir.join(format!("sample-{t}-{v}.nv12")), frame)?;
                        }
                        pictures.push(both);
                        break;
                    }
                }
            }
            anyhow::ensure!(
                Instant::now() < deadline,
                "No paired output at {t}s. {:?} {}",
                n.preview_issue,
                n.status
            );
            std::thread::sleep(Duration::from_millis(12));
        }
    }
    anyhow::ensure!(
        pictures.len() == 4 && pictures[0] != pictures[1] && pictures[1] != pictures[3],
        "Missing segment cuts"
    );
    // Keep playing across both sides of the insert, not only paused seeks.
    n.seek(13 * fps);
    n.toggle_play();
    let deadline = Instant::now() + Duration::from_secs(14);
    let mut route = Vec::new();
    let mut media: [std::collections::BTreeSet<u64>; 2] = Default::default();
    while n.position < 18 * fps {
        n.tick(h.clone(), &snapshot);
        let on_set = n.show_picture.showing;
        if route.last().map(|v: &(u64, bool)| v.1) != Some(on_set) {
            route.push((n.position, on_set));
        }
        if !on_set {
            for (i, ids) in media.iter_mut().enumerate() {
                if let Some(f) = n.surfaces[i].latest() {
                    ids.insert(f.id);
                }
            }
        }
        anyhow::ensure!(
            Instant::now() < deadline,
            "Playback stalled at {}: {:?} {} {:?}",
            n.position,
            n.preview_issue,
            n.status,
            route
        );
        std::thread::sleep(Duration::from_millis(6));
    }
    n.toggle_play();
    eprintln!(
        "Private timeline switches {route:?}, MOV frames sampled {} / {}",
        media[0].len(),
        media[1].len()
    );
    assert_eq!(
        route.iter().map(|v| v.1).collect::<Vec<_>>(),
        vec![true, false, true]
    );
    assert!(media.iter().all(|v| v.len() > 5));
    assert_eq!(h.snapshot().program_revision, snapshot.program_revision);
    h.closed.store(true, Ordering::Release);
    Ok(())
}

// Exercise the same NativeSurfaces used by the window. Retain display history
// while advancing across segments to catch compositor pool exhaustion.
#[cfg(all(debug_assertions, target_os = "macos"))]
pub(crate) fn verify_run(h: &Arc<Handle>, dir: &std::path::Path) -> Result<()> {
    let doc: serde_json::Value =
        serde_json::from_slice(&fs::read(h.root.join("Editorial/current.json"))?)?;
    let edit: Arc<Edit> = serde_json::from_value(doc["edit"].clone())?;
    edit.validate()
        .map_err(|e| anyhow!("Invalid edit: {e:?}"))?;
    let run = edit.show_run.as_ref().context("No active show run")?;
    let mut player = Player::default();
    let snapshot = h.snapshot();
    let mut history = [
        std::collections::VecDeque::new(),
        std::collections::VecDeque::new(),
    ];
    let mut first = 0;
    for (index, block) in run.segments.iter().enumerate() {
        let start = Instant::now();
        let mut previous = [0; 2];
        let mut changes = [0; 2];
        loop {
            let local = (start.elapsed().as_secs_f64() * f64::from(edit.fps)) as u64;
            player.update(
                h,
                &snapshot,
                &edit,
                first + local.min(block.duration - 1),
                true,
            );
            anyhow::ensure!(player.showing, "Check expects an uncovered show lane");
            if let Some(err) = &player.error {
                bail!("Block {index}: {err}")
            }
            for view in 0..2 {
                if let Some(f) = player.surfaces[view]
                    .latest()
                    .filter(|v| v.id != previous[view])
                {
                    previous[view] = f.id;
                    changes[view] += 1;
                    history[view].push_back(f);
                    if history[view].len() > 9 {
                        history[view].pop_front();
                    }
                }
            }
            if changes.iter().all(|n| *n >= 18) && start.elapsed() > Duration::from_millis(1100) {
                let bus = player
                    .worker
                    .as_ref()
                    .unwrap()
                    .output
                    .lock()
                    .unwrap()
                    .clone()
                    .context("Missing output")?;
                for view in 0..2 {
                    let f = bus.frames[3 + view]
                        .lock()
                        .unwrap()
                        .clone()
                        .context("No picture")?;
                    let mut bytes = Vec::new();
                    anyhow::ensure!(f.write_stage_packet(&mut bytes), "Cannot read frame");
                    fs::write(dir.join(format!("sample-{index}-{view}.nv12")), bytes)?;
                }
                break;
            }
            anyhow::ensure!(
                start.elapsed() < Duration::from_secs(8),
                "Stalled at block {index}: {changes:?}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        first += block.duration;
    }
    Ok(())
}

// Measure delivery of both new pictures, never the previous held frames.
// Triggered only in the offline Dev fixture, with one cue per block.
#[cfg(all(debug_assertions, target_os = "macos"))]
pub(crate) fn verify_scrub(h: &Arc<Handle>) -> Result<Vec<u128>> {
    let doc: serde_json::Value =
        serde_json::from_slice(&fs::read(h.root.join("Editorial/current.json"))?)?;
    let edit: Arc<Edit> = serde_json::from_value(doc["edit"].clone())?;
    let run = edit.show_run.as_ref().context("Missing run")?;
    anyhow::ensure!(
        run.segments.len() == 10
            && run
                .segments
                .iter()
                .all(|b| b.duration == 900 && b.cues.is_empty())
    );
    let mut player = Player::default();
    let snapshot = h.snapshot();
    let mut timings = Vec::new();
    for (n, block) in [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0]
        .into_iter()
        .enumerate()
    {
        if n > 0 && n <= 5 && std::env::var_os("PRODUCER_PACED_CUTS").is_some() {
            std::thread::sleep(Duration::from_millis(1400));
        }
        let start = Instant::now();
        loop {
            player.update(h, &snapshot, &edit, block * 900 + 111, true);
            if let Some(err) = &player.error {
                bail!("{err}");
            }
            let worker = player.worker.as_ref().context("Missing renderer")?;
            if let Some(bus) = worker.output.lock().unwrap().clone() {
                if (0..2).all(|v| {
                    bus.frame(3 + v)
                        .is_some_and(|f| f.generation == (n + 1) as u64 && worker.times[v] >= f.at)
                }) {
                    timings.push(start.elapsed().as_millis());
                    break;
                }
            }
            anyhow::ensure!(
                start.elapsed() < Duration::from_secs(20),
                "Timed out at {n}, {timings:?} with {:?}",
                worker.times
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    // Alternating direction through 40 cuts in less than one render interval.
    // Demand the final frame in both orientations, even if a job was in flight.
    let final_frame = 3 * 900 + 317;
    for n in 0..40 {
        player.update(h, &snapshot, &edit, ((n * 7 + 4) % 10) * 900 + 299, true);
    }
    let released = Instant::now();
    loop {
        player.update(h, &snapshot, &edit, final_frame, true);
        let worker = player.worker.as_ref().context("Missing renderer")?;
        if let Some(err) = &player.error {
            bail!("{err}");
        }
        if worker.latency.is_some() {
            anyhow::ensure!(worker.clock.ticks.load(Ordering::Acquire) == 317 * 48000 / 30);
            let bus = worker.output.lock().unwrap().clone().context("No frames")?;
            let generation = worker.generation.load(Ordering::Acquire);
            anyhow::ensure!(
                (0..2).all(|v| bus.frame(3 + v).is_some_and(|f| f.generation == generation))
            );
            eprintln!(
                "Show scrub burst settled in {} ms",
                released.elapsed().as_millis()
            );
            break;
        }
        anyhow::ensure!(released.elapsed() < Duration::from_secs(3), "Burst stalled");
        std::thread::sleep(Duration::from_millis(3));
    }
    anyhow::ensure!(h.snapshot().program_revision == snapshot.program_revision);
    Ok(timings)
}

// Rehearse a local copy. No camera stills, sound, network output or user-room writes.
#[cfg(debug_assertions)]
pub(crate) fn benchmark_studio(args: &[String]) -> Result<()> {
    use serde_json::json;
    let follow = args.len() == 3 && args[2] == "--program";
    anyhow::ensure!(
        args.len() == 2 || follow,
        "Expected rehearsal room and seconds [--program]"
    );
    let seconds = args[1].parse::<u64>()?;
    anyhow::ensure!((3..=1800).contains(&seconds), "Choose 3 to 1800 seconds");
    let source = std::path::Path::new(&args[0]);
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let mut room: RoomProject = serde_json::from_slice(&fs::read(source.join("room.json"))?)?;
    let link = room.motion_link.clone();
    anyhow::ensure!(
        follow || link.is_some(),
        "Preview benchmark requires a linked timeline"
    );
    anyhow::ensure!(room.inputs.is_empty(), "Use a fresh isolated rehearsal");
    // Isolate all content-addressed scene assets for both cameras.
    fs::create_dir(root.join("assets"))?;
    let mut remaining = 256u64 << 20;
    for asset in room.production.assets.values() {
        use producer_production_contract::AssetKind;
        let names: &[(&str, u64)] = match asset.kind {
            AssetKind::Image => &[("png", 16 << 20)],
            AssetKind::Geometry => &[("vclip", 32 << 20), ("glb", 8 << 20)],
            _ => continue,
        };
        let hash = &asset.hash;
        anyhow::ensure!(
            hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid scene asset digest"
        );
        for &(suffix, limit) in names {
            let name = format!("{hash}.{suffix}");
            let original = source.join("assets").join(&name);
            let copy = root.join("assets").join(name);
            if !copy.exists() && original.is_file() {
                let meta = original.symlink_metadata()?;
                anyhow::ensure!(
                    meta.is_file() && meta.len() <= limit.min(remaining),
                    "Expected a bounded local scene asset"
                );
                remaining -= meta.len();
                fs::copy(original, copy)?;
            }
        }
    }
    if follow {
        super::show_music::Backing::stage_rehearsal(source, root)?;
    }
    let devices = platform::cameras();
    let id = devices
        .as_array()
        .and_then(|c| {
            c.iter()
                .find(|d| d["name"].as_str().is_some_and(|v| v.contains("FaceTime")))
        })
        .and_then(|c| c["id"].as_str())
        .context("FaceTime missing")?;
    room.configure_input("camera", "camera", id, "FaceTime")?;
    persist(root, &room)?;
    fs::create_dir(root.join("Editorial"))?;
    fs::copy(
        source.join("Editorial/current.json"),
        root.join("Editorial/current.json"),
    )?;
    let h = start(root.to_owned(), false)?;
    let result = (|| -> Result<()> {
        let ready = Instant::now() + Duration::from_secs(20);
        while h.snapshot().output_frames.contains(&0) {
            anyhow::ensure!(
                Instant::now() < ready && !h.closed.load(Ordering::Acquire),
                "No initial set output: {:?}",
                h.snapshot().error
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        let reply = h.request(RoomCommand::Capture {
            camera: true,
            screen: false,
            mic: false,
        })?;
        anyhow::ensure!(reply["ok"] == true, "Capture failed: {}", reply["error"]);
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let s = h.snapshot();
            if s.captured_camera_id.as_deref() == Some(id)
                && s.source_frames[0] > 5
                && s.output_frames.iter().all(|n| *n > 0)
            {
                break;
            }
            anyhow::ensure!(
                Instant::now() < deadline && !h.closed.load(Ordering::Acquire),
                "Camera timeout: {:?} {:?}",
                s.native_status,
                s.error
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        let program = h.media.lock().unwrap().clone().context("No Program")?;
        let mut session = crate::nle::Session::default();
        session.attach(root);
        // Prefer the active show regardless of its display name. A studio
        // may have multiple shows and a user-renamed rehearsal tab.
        let run_tab = session
            .tabs()
            .into_iter()
            .filter(|t| {
                !t.2 && session
                    .run_for_tab(t.0)
                    .is_some_and(|run| room.mounted_set.as_ref() == Some(&run.set))
            })
            .min_by_key(|t| t.0 != session.timeline_id())
            .context("Missing show run for the mounted set")?
            .0
            .to_string();
        if follow {
            return measure_program(&h, &program, &mut session, &run_tab, seconds);
        }
        let link = link.context("Expected a linked timeline")?;
        session.switch_tab(&link.tab);
        session.monitor(true);
        let mut snapshot = h.snapshot();
        let start = Instant::now();
        let mut mode = "";
        let mut last_second = 0;
        let mut counters = [0_u64; 5];
        let mut prev = [0_u64; 5];
        let mut last = [0.; 5];
        let mut gaps = [0.; 5];
        let mut total = [0_u64; 5];
        let mut worst = [u64::MAX; 5];
        let mut readings = 0;
        let mut phase_misses = 0;
        let mut phase_checks = 0;
        let mut max_skew = 0_f64;
        let mut last_pair = 0.;
        let mut paired = 0;
        let mut cuts = 0;
        let mut switches = 0;
        let mut last_gen = 0;
        let mut resolution = [[0usize; 2]; 2];
        let mut counts_start = None;
        let mut most_recent = 0.;
        let _ = h.request(RoomCommand::Play)?;
        let mut by_mode = [[0u64; 2]; 2];
        loop {
            let now = start.elapsed().as_secs_f64();
            let elapsed = (now - 3.).max(0.);
            let next = if elapsed < (seconds as f64 * 0.33).max(1.) {
                "timeline"
            } else {
                "show"
            };
            if next != mode {
                if next == "show" {
                    session.switch_tab(&run_tab);
                    session.monitor(true);
                }
                mode = next;
                session.seek(0);
                session.toggle_play();
                switches += 1;
            }
            if !session.playing {
                session.seek(0);
                session.toggle_play();
            }
            if now - most_recent >= 0.1 {
                snapshot = h.snapshot();
                most_recent = now;
            }
            session.tick(h.clone(), &snapshot);
            if let Some(err) = &session.show_picture.error {
                bail!("Preview: {err}");
            }
            let Some(worker) = session.show_picture.worker.as_ref() else {
                anyhow::ensure!(
                    now < 2.,
                    "Missing linked preview: {} {:?}",
                    session.status,
                    session.live_stage_available
                );
                std::thread::sleep(Duration::from_millis(4));
                continue;
            };
            let Some(bus) = worker.output.lock().unwrap().clone() else {
                anyhow::ensure!(now < 3., "Renderer did not initialize");
                std::thread::sleep(Duration::from_millis(4));
                continue;
            };
            if now >= 3. {
                anyhow::ensure!(
                    if mode == "timeline" {
                        session.live_stage_available && session.timeline_id() == link.tab
                    } else {
                        session.edit.show_run.is_some()
                    },
                    "Unexpected mode {mode} in {}",
                    session.edit.name
                );
                let frame = session
                    .position
                    .min(session.edit.duration().saturating_sub(1));
                let local = session
                    .edit
                    .show_run
                    .as_ref()
                    .and_then(|r| r.at(frame))
                    .map_or(frame, |v| v.1);
                let expected = local * 48000 / u64::from(session.edit.fps);
                if worker.clock.ticks.load(Ordering::Acquire) != expected {
                    phase_misses += 1;
                }
                phase_checks += 1;
                by_mode[usize::from(mode == "show")][1] += 1;
                for (i, (shared, slot)) in [
                    (&program, 0),
                    (&program, 3),
                    (&program, 4),
                    (&bus, 3),
                    (&bus, 4),
                ]
                .into_iter()
                .enumerate()
                {
                    counters[i] = shared.counts[slot].load(Ordering::Acquire);
                    if let Some(f) = shared.frame(slot) {
                        if last[i] > 0. && f.at > last[i] {
                            gaps[i] = f64::max(gaps[i], (f.at - last[i]) * 1000.);
                        }
                        last[i] = f.at;
                        if i > 2 {
                            resolution[i - 3] = [f.width, f.height];
                        }
                    }
                }
                let pair = worker.delivery.lock().unwrap();
                if pair.times[0] > last_pair {
                    last_pair = pair.times[0];
                    max_skew = max_skew.max((pair.times[0] - pair.times[1]).abs() * 1000.);
                    if pair.generation != last_gen {
                        cuts += 1;
                        last_gen = pair.generation;
                    }
                    paired += 1;
                    by_mode[usize::from(mode == "show")][0] += 1;
                }
                if counts_start.is_none() {
                    counts_start = Some(counters);
                    prev = counters;
                }
                if elapsed as u64 > last_second {
                    last_second = elapsed as u64;
                    for i in 0..5 {
                        worst[i] = worst[i].min(counters[i].saturating_sub(prev[i]));
                    }
                    prev = counters;
                    readings += 1;
                }
                if elapsed >= seconds as f64 {
                    for i in 0..5 {
                        total[i] = counters[i].saturating_sub(counts_start.unwrap()[i]);
                    }
                    let fps = total.map(|n| (n as f64 / elapsed * 1000.).round() / 1000.);
                    println!(
                        "{}",
                        json!({"streams":["FaceTime","programWide","programTall","previewWide","previewTall"],
                        "seconds":elapsed,"counts":total,"fps":fps,"minOneSecondCounts":worst,"samples":readings,
                        "maxObservedGapMs":gaps,"resolution":resolution,"pairedSurfaces":paired,"maxPairSkewMs":max_skew,
                        "clockPolls":phase_checks,"clockMismatches":phase_misses,"layoutGenerations":cuts,
                        "modes":switches,"timelineAndShowPairsPolls":by_mode,"microphone":false,"recording":false})
                    );
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    })();
    h.closed.store(true, Ordering::Release);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !h.done.load(Ordering::Acquire) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    result
}

#[cfg(debug_assertions)]
fn guarded_window(stamps: &[(f64,f64,u64)], begin: f64, stop: f64) -> bool {
    let Some(left) = stamps.iter().rposition(|p| p.0 < begin) else { return false };
    let Some(right) = stamps.iter().position(|p| p.0 >= stop) else { return false };
    left < right && stamps[left..=right].windows(2).all(|w| {
        let pts = w[1].0 - w[0].0;
        let delivery = w[1].1 - w[0].1;
        pts > 0. && pts <= 0.05 && delivery > 0. && delivery <= 0.05
    })
}

#[cfg(all(test, debug_assertions))]
#[test]
fn cadence_guards_detect_stalls_crossing_window_boundaries() {
    let mut frames = [(0.,0.01,1),(0.033,0.043,1),(0.066,0.076,2)];
    assert!(guarded_window(&frames,0.02,0.05));
    assert!(!guarded_window(&frames[..2],0.02,0.05));
    frames[2].1 += 0.02;
    assert!(!guarded_window(&frames,0.02,0.05));
}

/// A matching average alone could hide a stall followed by a burst. Qualify
/// presentation timestamps and completion spacing on every delivered pair.
#[cfg(debug_assertions)]
fn paired_30fps(
    wide: &[(f64, f64)],
    tall: &[(f64, f64)],
    seconds: u64,
    skipped: u64,
    refused: u64,
) -> bool {
    let regular = |v: &[(f64, f64)]| {
        v.windows(2).all(|pair| {
            let pts = pair[1].0 - pair[0].0;
            let delivered = pair[1].1 - pair[0].1;
            pts > 0. && pts <= 0.05 && delivered > 0. && delivered <= 0.05
        })
    };
    skipped == 0
        && refused == 0
        && seconds > 0
        && wide.len() as u64 == seconds * 30
        && wide.len() == tall.len()
        && wide.iter().zip(tall).all(|(a, b)| a.0 == b.0)
        && regular(wide)
        && regular(tall)
}

#[cfg(all(test, debug_assertions))]
#[test]
fn dual_output_acceptance_rejects_unpaired_and_bursty_callbacks() {
    let wide: Vec<_> = (0..30).map(|i| (i as f64 / 30., i as f64 / 30.)).collect();
    assert!(paired_30fps(&wide, &wide, 1, 0, 0));
    assert!(!paired_30fps(&wide, &wide[1..], 1, 0, 0));
    assert!(!paired_30fps(&wide, &wide, 1, 1, 0));
    assert!(!paired_30fps(&wide, &wide, 1, 0, 1));
    let mut tall = wide.clone();
    tall[4].0 += 0.001;
    assert!(!paired_30fps(&wide, &tall, 1, 0, 0));
    tall[4] = wide[4];
    tall[4].1 += 0.020;
    assert!(!paired_30fps(&wide, &tall, 1, 0, 0));
}

// The ordinary show route runs the native timeline and both displays from one
// Program clock. Measure delivered frame callbacks, not redraws of the desk.
#[cfg(debug_assertions)]
fn measure_program(
    h: &Arc<Handle>,
    bus: &Shared,
    n: &mut crate::nle::Session,
    tab: &str,
    seconds: u64,
) -> Result<()> {
    use serde_json::json;
    n.switch_tab(tab);
    n.visible = true;
    n.monitor(false);
    let run = n.edit.show_run.as_ref().context("Missing show")?;
    let show = run.show.clone();
    let original_blocks = run.segments.len();
    let length = run.duration();
    anyhow::ensure!(length > 0, "Empty show");
    // Repeating a show with an A1 backing would invalidate the approved
    // segment offsets. Reserve three seconds for startup and frame guards.
    let music = h.snapshot().show_music.is_some();
    let frames = (seconds + if music {3} else {10}) * u64::from(n.edit.fps);
    anyhow::ensure!(!music || frames <= length, "Leave three seconds for music rehearsal pre-roll");
    let repeat = frames.div_ceil(length).max(1);
    if repeat > 1 {
        anyhow::ensure!(
            repeat * run.segments.len() as u64 <= 4096,
            "Too many repetitions"
        );
        n.edit_run(|r| {
            let base = r.segments.clone();
            for _ in 1..repeat {
                r.segments.extend_from_slice(&base);
            }
        });
    }
    n.seek(0);
    n.monitor(false);
    let link = n
        .program_candidate(&h.snapshot(), &show)
        .context("Incompatible run")?;
    let stamps = bus.graph_stamps.get_or_init(|| {
        std::array::from_fn(|_| Mutex::new(Vec::with_capacity((seconds as usize + 5) * 40)))
    });
    let cold = Instant::now();
    let reply = h.request(link.command(0, false, true))?;
    anyhow::ensure!(reply["ok"] == true, "Run failed: {}", reply["error"]);
    let mut s = h.snapshot();
    while !s.program_playing || s.program_run.is_none() || s.program_position < 0.25 {
        anyhow::ensure!(
            cold.elapsed().as_secs() < 10,
            "Show did not start: {:?}",
            s.error
        );
        std::thread::sleep(Duration::from_millis(10));
        s = h.snapshot();
    }
    let first_revision = reply["state"]["programRevision"].as_u64().context("Missing start revision")?;
    let startup = cold.elapsed();
    n.tick(h.clone(), &s);
    std::thread::sleep(Duration::from_secs(2));
    let initial = h.snapshot();
    // Place the window boundary halfway between ticks. Both views use
    // the same submission clock, independent of callback latency.
    let begin = stamps[1].lock().unwrap().last().context("No landscape guard")?.0 + 1. / 60.;
    let wait = (begin - platform::host_time()).max(0.);
    std::thread::sleep(Duration::from_secs_f64(wait));
    let mut segments = std::collections::BTreeSet::new();
    let mut cuts = Vec::new();
    let mut camera_draws = std::collections::BTreeSet::new();
    let mut previous_block = None;
    let mut checked = 0usize;
    let mut worst = 0u64;
    let mut mismatches = 0;
    let mut music_peaks = std::collections::BTreeMap::<usize,f32>::new();
    let mut last = -1.;
    while platform::host_time() - begin < seconds as f64 {
        if h.closed.load(Ordering::Acquire) {
            bail!("Engine stopped");
        }
        let revision_changed = {
            let latest = h.snapshot.lock().unwrap();
            latest.program_revision != s.program_revision
        };
        if revision_changed {
            s = h.snapshot();
        } else {
            h.sample_program_clock(&mut s);
        }
        if let Some(l) = s.program_run.as_ref() {
            if music {
                let peak = music_peaks.entry(l.index).or_default();
                *peak = peak.max(s.program_peak[0]).max(s.program_peak[1]);
            }
            let cut = previous_block != Some(l.index);
            if cut {
                previous_block = Some(l.index);
                cuts.push(json!({
                    "index":l.index,"segment":l.run.segments[l.index].segment,
                    "observedSeconds":platform::host_time()-begin,
                    "timelineFrame":l.start(),"revision":s.program_revision
                }));
            }
            if cut || s.program_position != last {
                n.tick(h.clone(), &s);
                // Compare independently on the engine's integer audio grid.
                // A binary float just below a boundary can be one frame early.
                let sample = (s.program_position * 48_000.).round() as u64;
                let offset = ((sample + 1) * u64::from(l.fps) - 1) / 48_000;
                let end = l.run.segments[l.index].duration
                    - u64::from(l.index + 1 < l.run.segments.len());
                let frame = l.start() + offset.min(end);
                segments.insert(l.index);
                let error = frame.abs_diff(n.position);
                if error > 0 || n.private() {
                    mismatches += 1;
                }
                worst = worst.max(error);
                checked += 1;
                last = s.program_position;
            }
        }
        std::thread::sleep(Duration::from_millis(6));
    }
    // Drain in-flight commands and collect the first guard pair after
    // the observation window. Polling counters update at 100 ms intervals.
    std::thread::sleep(Duration::from_millis(200));
    let end = h.snapshot();
    let stop = begin + seconds as f64;
    let all = stamps.each_ref().map(|v| v.lock().unwrap().clone());
    let in_window = |pts: f64| pts >= begin && pts < stop;
    let rows = [0, 1, 2].map(|i| all[i].iter()
        .filter(|p| in_window(p.0)).map(|p| (p.0,p.1)).collect::<Vec<_>>());
    let guards = [0, 1, 2].map(|i| guarded_window(&all[i], begin, stop));
    let delivered = [1, 2].map(|i| all[i].iter().filter(|p| in_window(p.0))
        .map(|p| (p.0.to_bits(), p.2)).collect::<std::collections::BTreeSet<_>>());
    let drawn = [0, 1].map(|i| all[i + 3].iter()
        .filter(|p| delivered[i].contains(&(p.0.to_bits(), p.2)))
        .map(|p| ((p.0.to_bits(),p.2),p.1.to_bits()))
        .collect::<std::collections::BTreeMap<_,_>>());
    let camera_revisions = drawn[0].iter().filter(|(key, camera)| drawn[1].get(*key) == Some(*camera))
        .map(|(key,_)| key.1).collect::<std::collections::BTreeSet<_>>();
    // Reference the first rendered frame of the original show. This
    // measures cumulative drift, with one frame of initial phase uncertainty.
    let first = [1,2].map(|i| {
        let mut map = std::collections::BTreeMap::new();
        for &(pts, when, revision) in &all[i] {
            map.entry(revision).or_insert((pts, when));
        }
        map
    });
    let origin = first[0].get(&first_revision).context("Missing first Program frame")?.0;
    let mut cuts_paired = true;
    for cut in &mut cuts {
        let revision = cut["revision"].as_u64().unwrap();
        let index = cut["index"].as_u64().unwrap() as usize;
        if camera_revisions.contains(&revision) {
            camera_draws.insert(index);
        }
        let scheduled = origin + cut["timelineFrame"].as_u64().unwrap() as f64 / f64::from(n.edit.fps);
        let pair = first.each_ref().map(|map| map.get(&revision).copied());
        cuts_paired &= pair[0].is_some() && pair[0].map(|p|p.0) == pair[1].map(|p|p.0);
        cut["scheduledSeconds"] = json!(scheduled - begin);
        cut["firstOutputSeconds"] = json!(pair.map(|v| v.map(|p| p.0 - begin)));
        cut["firstOutputErrorMs"] = json!(pair.map(|v| v.map(|p| (p.0 - scheduled)*1000.)));
        cut["firstDeliverySeconds"] = json!(pair.map(|v| v.map(|p| p.1 - begin)));
    }
    let reports=rows.each_ref().map(|v|{
        let mut gaps=v.windows(2).map(|w|(w[1].0-w[0].0)*1000.).collect::<Vec<_>>();
        gaps.sort_by(f64::total_cmp);
        let quantile=|p:f64|gaps.get((p*gaps.len().saturating_sub(1) as f64).round() as usize).copied();
        let worst_delivery=v.windows(2).map(|w|(w[1].1-w[0].1)*1000.).fold(0.,f64::max);
        json!({"frames":v.len(),"fps":v.len() as f64/seconds as f64,
          "nonIncreasing":gaps.iter().filter(|g|**g<=0.).count(),"over50ms":gaps.iter().filter(|g|**g>50.).count(),
          "p95ms":quantile(0.95),"p99ms":quantile(0.99),"maxMs":quantile(1.),"maxDeliveryGapMs":worst_delivery})
    });
    let ids = rows.each_ref().map(|v| {
        v.iter()
            .map(|p| p.0.to_bits())
            .collect::<std::collections::BTreeSet<_>>()
    });
    let paired = ids[1].intersection(&ids[2]).count();
    let sizes = [3, 4].map(|i| bus.frame(i).map(|f| [f.width, f.height]));
    let skipped = end
        .skipped_render_deadlines
        .saturating_sub(initial.skipped_render_deadlines);
    let refused = end.refused_frames.saturating_sub(initial.refused_frames);
    let cadence = paired_30fps(&rows[1], &rows[2], seconds, skipped, refused)
        && guards[1] && guards[2] && delivered[0] == delivered[1];
    let camera_cadence = guards[0] && rows[0].len() as f64 >= 29.9 * seconds as f64 - 1.;
    let coverage = !segments.is_empty() && camera_draws == segments;
    let passed = cadence && cuts_paired && coverage && !rows[0].is_empty()
        && checked > 0 && mismatches == 0;
    println!(
        "{}",
        json!({"mode":"program","seconds":seconds,"music":music,"programPeaks":music_peaks,"resolution":sizes,"expectedPerView":seconds*30,
        "startThroughFirstQuarterMs":startup.as_millis() as u64,"camera":reports[0],"landscape":reports[1],
        "portrait":reports[2],"commonTimestamps":paired,"skippedDeadlines":skipped,
        "refusedFrames":refused,"paired30fps":cadence,"originalBlocks":original_blocks,
        "cameraDrawObservedBoth":camera_draws,"cuts":cuts,"cameraCoverage":coverage,
        "cameraCadence":camera_cadence,"guardedCadence":guards,"cutsPaired":cuts_paired,
        "programPassed":passed,"cutReference":"first Program landscape PTS","outputOrder":["landscape","portrait"],
        "blocks":segments.len(),"positionChecks":checked,"clockMismatches":mismatches,"worstClockErrorFrames":worst,
        "recording":false,"microphone":false})
    );
    anyhow::ensure!(
        passed,
        "Program cadence, cut pairing, camera coverage or timeline follow failed"
    );
    Ok(())
}

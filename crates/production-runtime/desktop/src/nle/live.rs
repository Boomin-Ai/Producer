//! Chase editing. The moving source lives beside the project, never inside its
//! undo history. A request pins sealed media and timestamps, not the live head.
use super::*;
use crate::{clips, recording::Progress};
use anyhow::{ensure, Context};
use producer_native_media::recording::{RecordingHead, RecordingStore};
use producer_production_contract::editorial::Word;
use std::{fs, io::Write, process::Command, sync::atomic::AtomicBool};

const WINDOW_SECONDS: u64 = 90;
const WINDOW_BYTES: u64 = 192 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Record(u64),
    Stream(Instant),
    Clips(Instant),
}

enum Input {
    Take(PathBuf, RecordingHead, u64),
    Replay(clips::Segment),
}

// Only accepted cuts keep their local media. A pending review owns a reference
// even when the operator stops recording or the rolling window moves past it.
// Each worker owns one take. A genuine break in video time starts a
// new section, independently of where the encoder happens to close a GOP.
struct ChunkFolder {
    stamp: u64,
    path: PathBuf,
}
impl ChunkFolder {
    fn new(root: &Path) -> Self {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64;
        Self {
            stamp,
            path: root.join(format!("take-{stamp}")),
        }
    }
}
impl Drop for ChunkFolder {
    fn drop(&mut self) {
        // Never remove the contents of a take. An empty scratch bin may go.
        let _ = fs::remove_dir(&self.path);
    }
}
struct Media {
    _folder: Option<Arc<ChunkFolder>>,
    path: PathBuf,
    keep: AtomicBool,
    size: u64,
}
impl Drop for Media {
    fn drop(&mut self) {
        if !self.keep.load(Ordering::Acquire) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[derive(Clone)]
pub(crate) struct Part {
    pub start: u64,
    pub end: u64,
    pub cover: Option<Arc<[u8]>>,
    media: Arc<Media>,
    asset: Arc<Asset>,
    pub speech: &'static str,
}

impl Part {
    pub(crate) fn words(&self) -> &[Word] { &self.asset.words }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Quote {
    pub start: u64,
    pub end: u64,
    pub text: String,
}

enum Event {
    Ready(Result<Part>),
    Words(u64, Result<Vec<Word>>),
}

struct Workers {
    queue: mpsc::SyncSender<Input>,
    replies: mpsc::Receiver<Event>,
    running: Arc<AtomicBool>,
}
impl Drop for Workers {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Release);
    }
}

impl Workers {
    fn new(root: &Path, fps: u32, adapter: Option<PathBuf>) -> Self {
        let root = root.join("Editorial/Live/Chunks");
        let tool = ffmpeg();
        let running = Arc::new(AtomicBool::new(true));
        let (queue, jobs) = mpsc::sync_channel(2);
        let (reply, replies) = mpsc::sync_channel(8);
        let (speech, audio) = mpsc::sync_channel::<Part>(4);
        let transcribing = adapter.is_some();
        if let Some(adapter) = adapter {
            let (alive, tx, tool) = (running.clone(), reply.clone(), tool.clone());
            thread::spawn(move || {
                let active = || alive.load(Ordering::Acquire);
                while let Ok(part) = audio.recv() {
                    if !active() {
                        break;
                    }
                    let result = (|| -> Result<Vec<Word>> {
                        let temp = tempfile::tempdir()?;
                        let words = analysis::transcript(
                            &tool,
                            &part.media.path,
                            temp.path(),
                            part.asset.frames,
                            fps,
                            Some(&adapter),
                            &active,
                        )
                        .map_err(anyhow::Error::msg)?;
                        Ok(words.unwrap_or_default())
                    })();
                    if tx.send(Event::Words(part.start, result)).is_err() {
                        break;
                    }
                }
            });
        }
        let alive = running.clone();

        thread::spawn(move || {
            let active = || alive.load(Ordering::Acquire);
            let mut folder = Arc::new(ChunkFolder::new(&root));
            let mut previous = None;
            while let Ok(input) = jobs.recv() {
                if !active() {
                    break;
                }
                let mut result = prepare(input, &mut folder, previous, &tool, fps, &active);
                if let Ok(part) = &mut result {
                    previous = Some(part.end);
                    if transcribing && part.asset.audio {
                        part.speech = "Transcribing";
                    }
                }
                let pending = result
                    .as_ref()
                    .ok()
                    .filter(|p| p.speech == "Transcribing")
                    .cloned();
                if reply.send(Event::Ready(result)).is_err() {
                    break;
                }
                if let Some(part) = pending {
                    let start = part.start;
                    if speech.try_send(part).is_err() {
                        let _ =
                            reply.send(Event::Words(start, Err(anyhow::anyhow!("Speech backlog"))));
                    }
                }
            }
        });
        Self {
            queue,
            replies,
            running,
        }
    }
}

fn prepare(
    input: Input,
    folder: &mut Arc<ChunkFolder>,
    previous: Option<u64>,
    tool: &Path,
    fps: u32,
    active: &impl Fn() -> bool,
) -> Result<Part> {
    let parent = folder
        .path
        .parent()
        .context("Missing capture folder")?
        .to_path_buf();
    fs::create_dir_all(&parent)?;
    let scratch = tempfile::tempdir_in(&parent)?;
    let (source, start, end) = match input {
        Input::Take(dir, head, index) => {
            // Track zero is Program. Never index isolated cameras, mics or screen shares.
            let (chunk, file) = RecordingStore::read_chunk(&dir, &head, 0, index)?;
            let video = chunk
                .spans
                .iter()
                .find(|s| s.media == "video")
                .context("No program video")?;
            (file, video.start.as_f64(), video.end()?.as_f64())
        }
        Input::Replay(segment) => {
            let path = scratch.path().join("fragment.mp4");
            let mut file = fs::File::create(&path)?;
            file.write_all(&segment.init)?;
            file.write_all(&segment.bytes)?;
            (path, segment.start, segment.end)
        }
    };
    let frame = |s: f64| (s * fps as f64).round() as u64;
    let (start, end) = (frame(start), frame(end));
    ensure!(end > start, "No whole picture in this fragment");
    // The cut bounds refer to the first *video* sample. AAC packets can start
    // one or more frames earlier. Give the picture stream its own zero, also
    // when a collected file is played outside Producer. Keep PTS/DTS spacing.
    if previous.is_some_and(|last| start > last) {
        *folder = Arc::new(ChunkFolder::new(&parent));
    }
    fs::create_dir_all(&folder.path)?;
    let path = folder.path.join(format!("{}.mp4", uuid::Uuid::new_v4()));
    let mut media = Media {
        _folder: Some(folder.clone()),
        path,
        keep: AtomicBool::new(false),
        size: 0,
    };
    let mut cmd = Command::new(tool);
    cmd.args([
        "-nostdin",
        "-v",
        "error",
        "-protocol_whitelist",
        "file,pipe",
        "-i",
    ])
    .arg(source)
    .args([
        "-map",
        "0:v:0",
        "-map",
        "0:a:0?",
        "-c",
        "copy",
        "-bsf:v",
        "setts=ts=TS-STARTPTS",
        "-n",
    ])
    .arg(&media.path);
    analysis::run(&mut cmd, 10, active, |out| analysis::bounded(out, 0))
        .context("Could not prepare recorded video")?;
    media.size = fs::metadata(&media.path)?.len();
    let mut asset = storage::probe(tool, &media.path, fps)?;
    ensure!(
        asset.video && asset.frames.saturating_add(1) >= end - start,
        "Incomplete video fragment"
    );
    // Preserve the take and source frame across Save As, relinking and
    // package collection. Identical still/slate chunks can share a digest
    // without losing their distinct recording positions.
    asset.id = format!("take-{}-{start:010}-{}", folder.stamp, &asset.hash[..20]);
    asset.name = format!(
        "Program · {:02}:{:02}:{:02}",
        start / fps as u64 / 3600,
        start / fps as u64 / 60 % 60,
        start / fps as u64 % 60
    );
    asset.frames = end - start;
    let cover =
        analysis::thumbnail(tool, &media.path, scratch.path(), 0, fps, active).map(Arc::from);
    Ok(Part {
        start,
        end,
        cover,
        speech: if asset.audio {
            "No adapter"
        } else {
            "No audio"
        },
        media: Arc::new(media),
        asset: Arc::new(asset),
    })
}

struct AutoAdd {
    project: String,
    timeline: String,
    cursor: u64,
    last_revision: Option<u64>,
}

#[derive(Default)]
pub(crate) struct Capture {
    source: Option<Source>,
    workers: Option<Workers>,
    anchor: Option<Instant>,
    fps: u32,
    next: u64,
    queued_end: f64,
    pub running: bool,
    pub edge: u64,
    pub parts: VecDeque<Part>,
    pub selection: Option<(u64, u64)>,
    pub problem: Option<String>,
    // None follows the write head. A manual scroll pins absolute time.
    pub first: Option<f64>,
    pub seconds: Option<f64>,
    pub collapsed: bool,
    pub(crate) drag: Option<(u64, f64, f64)>,
    auto: Option<AutoAdd>,
}

impl Capture {
    // A quote can cross a file boundary, never a hole in the recording.
    // Keep frame positions in the same half-open space as window.cut().
    pub(crate) fn draft_ranges(&self, draft: &Edit) -> Vec<(u64,u64)> {
        // Match IDs, not just timestamps. A new take may reuse the same times.
        let mut ranges = Vec::new();
        for part in &self.parts {
            for c in draft.clips.iter().filter(|c| c.asset == part.asset.id) {
                let start = part.start.saturating_add(c.source_in);
                let end = start.saturating_add(c.duration).min(part.end);
                if end > start { ranges.push((start,end)); }
            }
        }
        ranges
    }

    pub(crate) fn quotes(&self) -> Vec<Quote> {
        let second = u64::from(self.fps.max(1));
        let mut out: Vec<Quote> = Vec::new();
        let mut previous = None;
        for p in &self.parts {
            let mut join = previous == Some(p.start);
            previous = Some(p.end);
            for word in p.words() {
                let text = word.text.trim();
                let start = p.start.saturating_add(word.start);
                let end = p.start.saturating_add(word.end).min(p.end);
                if text.is_empty() || end <= start { continue; }
                if let Some(q) = out.last_mut() {
                    if join && !q.text.ends_with(['.', '!', '?'])
                        && start.saturating_sub(q.end) <= second / 2
                        && end.saturating_sub(q.start) <= 12 * second
                        && q.text.len() + text.len() < 320 {
                        if !text.starts_with([',', '.', '?', '!', ';', ':']) { q.text.push(' '); }
                        q.text.push_str(text);
                        q.end = q.end.max(end);
                        continue;
                    }
                }
                out.push(Quote {start, end, text:text.to_owned()});
                join = true;
            }
        }
        out
    }

    pub(crate) fn mark_quote(&mut self, start: u64, end: u64) {
        // A delayed click must not select an expired or replaced sentence.
        if self.quotes().iter().any(|q| (q.start, q.end) == (start,end)) {
            self.selection = Some((start,end));
            self.first = Some(start.saturating_sub(u64::from(self.fps)) as f64);
            self.seconds = Some(((end-start) as f64 / self.fps.max(1) as f64 + 2.).clamp(4.,120.));
        }
    }

    pub fn auto_adding(&self) -> bool {
        self.auto.is_some()
    }
    pub(super) fn stop_auto_add(&mut self) {
        self.auto = None;
    }
    pub fn label(&self) -> &'static str {
        if !self.running {
            return "Captured";
        }
        match self.source {
            Some(Source::Stream(_)) => "Live",
            Some(Source::Clips(_)) => "Replay",
            _ => "Recording",
        }
    }
    pub fn ready(&self) -> u64 {
        self.parts.back().map_or(0, |p| p.end)
    }
    pub fn start(&self) -> u64 {
        self.parts.front().map_or(0, |p| p.start)
    }
    pub fn range(&self) -> (u64, u64) {
        self.selection.unwrap_or_else(|| {
            let end = self.ready();
            let mut start = end;
            for p in self.parts.iter().rev() {
                if p.end < start {
                    break;
                }
                start = p.start;
            }
            (start.max(end.saturating_sub(15 * self.fps as u64)), end)
        })
    }
    fn begin(&mut self, source: Source, root: &Path, fps: u32, adapter: Option<PathBuf>) {
        let since = match source {
            Source::Record(_) => Instant::now(),
            Source::Stream(t) | Source::Clips(t) => t,
        };
        *self = Self {
            source: Some(source),
            running: true,
            fps,
            anchor: Some(since),
            workers: Some(Workers::new(root, fps, adapter)),
            ..Self::default()
        };
    }
    fn queue(&self, input: Input) -> bool {
        self.workers
            .as_ref()
            .is_some_and(|w| w.queue.try_send(input).is_ok())
    }
    fn take(&mut self, p: &Progress) {
        if p.started.is_some() {
            self.anchor = p.started;
        }
        self.running = matches!(p.phase.as_str(), "recording" | "starting");
        if p.phase == "failed" {
            self.problem = Some("Recording stopped".into());
        }
        let (Some(path), Some(head)) = (&p.path, &p.head) else {
            return;
        };
        let Some(cap) = head.tracks.first().and_then(Option::as_ref) else {
            return;
        };
        if let Some(video) = cap.spans.iter().find(|s| s.media == "video") {
            if let Ok(end) = video.end() {
                self.queued_end = end.as_f64();
            }
        }
        // A late panel mount must not compete with capture to index an entire show.
        self.next = self.next.max(cap.index.saturating_sub(WINDOW_SECONDS / 2));
        while self.next <= cap.index {
            if !self.queue(Input::Take(path.clone(), head.clone(), self.next)) {
                break;
            }
            self.next += 1;
        }
    }
    fn replay(&mut self, buffer: clips::Buffer) {
        for part in buffer.fragments {
            if part.end <= self.queued_end {
                continue;
            }
            let end = part.end;
            if !self.queue(Input::Replay(part)) {
                break;
            }
            self.queued_end = end;
        }
    }
    fn poll(&mut self) -> bool {
        let mut changed = false;
        let Some(workers) = &self.workers else {
            return false;
        };
        while let Ok(event) = workers.replies.try_recv() {
            changed = true;
            match event {
                Event::Ready(Ok(part)) => {
                    if self.parts.back().is_some_and(|p| part.end <= p.end) {
                        continue;
                    }
                    self.problem = None;
                    self.parts.push_back(part);
                    while self.parts.len() > 1
                        && (self.ready() - self.start() > WINDOW_SECONDS * self.fps as u64
                            || self.parts.iter().map(|p| p.media.size).sum::<u64>() > WINDOW_BYTES)
                    {
                        self.parts.pop_front();
                    }
                    if self.selection.is_some_and(|(a, _)| a < self.start()) {
                        self.selection = None;
                        self.drag = None;
                        self.problem = Some("Range expired".into());
                    }
                }
                Event::Ready(Err(e)) => self.problem = Some(e.to_string()),
                Event::Words(start, result) => {
                    if let Some(p) = self.parts.iter_mut().find(|p| p.start == start) {
                        match result {
                            Ok(words) => {
                                p.speech = if words.is_empty() {
                                    "No speech"
                                } else {
                                    "Transcribed"
                                };
                                Arc::make_mut(&mut p.asset).words = words;
                            }
                            Err(_) => p.speech = "Speech unavailable",
                        }
                    }
                }
            }
        }
        let confirmed = (self.queued_end * self.fps as f64).round() as u64;
        let elapsed = self
            .anchor
            .map_or(0, |t| (t.elapsed().as_secs_f64() * self.fps as f64) as u64);
        // Only the tinted write head is extrapolated. Never make a clock-derived
        // frame selectable, and stop extrapolating when the encoder stalls.
        let edge = if self.running {
            confirmed.max(elapsed.min(confirmed + 4 * self.fps as u64))
        } else {
            confirmed
        };
        changed |= self.edge != edge;
        self.edge = edge;
        changed
    }

    pub(super) fn tick(
        &mut self,
        handle: &Handle,
        take: &Progress,
        fps: u32,
        visible: bool,
    ) -> bool {
        if !visible && self.source.is_none() {
            return false;
        }
        if self.source.is_some() && self.fps != fps {
            *self = Self::default();
        }
        let adapter = || std::env::var_os("PRODUCER_TRANSCRIBE_ADAPTER").map(PathBuf::from);
        let mut changed = false;
        if take.busy() || (self.running && self.source == Some(Source::Record(take.session))) {
            let source = Source::Record(take.session);
            if self.source != Some(source) || self.fps != fps {
                self.begin(source, &handle.root, fps, adapter());
                changed = true;
            }
            self.take(take);
        } else {
            // Never block a media callback and never mistake lock contention
            // for the end of a take.
            let media = handle.media.try_lock().ok().and_then(|m| m.clone());
            let Some(media) = media else {
                return self.poll();
            };
            let buffer = match media.broadcast.editorial() {
                Some(Some(b)) => Some((Source::Stream(b.since), b)),
                Some(None) => match media.clips.editorial() {
                    Some(b) => b.map(|b| (Source::Clips(b.since), b)),
                    None => return self.poll(),
                },
                None => return self.poll(),
            };
            if let Some((source, b)) = buffer {
                if self.source != Some(source) || self.fps != fps {
                    self.begin(source, &handle.root, fps, adapter());
                    changed = true;
                }
                self.replay(b);
            } else if self.source == Some(Source::Record(take.session)) {
                self.take(take);
            } else if self.running {
                self.running = false;
                changed = true;
            }
        }
        (self.poll() || changed) && visible
    }

    pub(crate) fn window(&self) -> Window {
        Window {
            parts: self.parts.iter().cloned().collect(),
            fps: self.fps,
            selection: self.selection,
        }
    }
}

// A frozen, room-local view of the editable portion of the recording.
// Frame ranges are half-open. A gap is never silently removed.
#[derive(Clone, Default)]
pub(crate) struct Window {
    parts: Vec<Part>,
    fps: u32,
    selection: Option<(u64, u64)>,
}
impl Window {
    pub(crate) fn empty(&self) -> bool {
        self.parts.is_empty()
    }

    pub(crate) fn summary(&self, speech: bool) -> serde_json::Value {
        use serde_json::json;
        let mut remaining = 12_000usize;
        let mut ranges = vec![];
        for p in self.parts.iter().rev() {
            let mut range = json!({"start":p.start, "end":p.end, "speech":p.speech});
            if speech {
                let mut words = vec![];
                for word in &p.asset.words {
                    let size = word.text.len() + 40;
                    if size > remaining {
                        break;
                    }
                    remaining -= size;
                    words.push(json!({"start":p.start + word.start, "end":p.start + word.end, "text":word.text}));
                }
                range["words"] = json!(words);
            }
            ranges.push(range);
        }
        ranges.reverse();
        json!({"fps":self.fps, "selection":self.selection, "segments":ranges,
            "readyThroughExclusive":self.parts.last().map(|p| p.end)})
    }

    pub(crate) fn cut(
        &self,
        start: u64,
        end: u64,
        at: u64,
        lane: i32,
        nonce: uuid::Uuid,
    ) -> Result<Vec<Op>> {
        ensure!(
            start < end && (1..=8).contains(&lane),
            "Choose a recorded range and video lane"
        );
        let mut cursor = start;
        let mut ops = Vec::new();
        for p in &self.parts {
            if p.end <= cursor {
                continue;
            }
            ensure!(
                p.start <= cursor,
                "Range starts before the available media or crosses a gap"
            );
            let duration = end.min(p.end) - cursor;
            ops.push(Op::Insert {
                asset: p.asset.id.clone(),
                id: format!("live-{}-{}", nonce.simple(), ops.len()),
                start: at
                    .checked_add(cursor - start)
                    .context("Invalid placement")?,
                source_in: cursor - p.start,
                duration,
                lane,
            });
            cursor += duration;
            if cursor == end {
                return Ok(ops);
            }
        }
        anyhow::bail!("Only completed program frames can be cut")
    }
    pub(crate) fn used(&self, ops: &[Op]) -> Self {
        let parts = self
            .parts
            .iter()
            .filter(|p| {
                ops.iter()
                    .any(|op| matches!(op, Op::Insert { asset, .. } if asset == &p.asset.id))
            })
            .cloned()
            .collect();
        Self {
            parts,
            fps: self.fps,
            selection: None,
        }
    }
    pub(crate) fn enrich(&self, edit: &mut Edit) {
        for p in &self.parts {
            edit.assets
                .entry(p.asset.id.clone())
                .or_insert_with(|| (*p.asset).clone());
        }
    }
    pub(super) fn paths(&self, paths: &Arc<Paths>) -> Arc<Paths> {
        if self.empty() {
            return paths.clone();
        }
        let mut all = (**paths).clone();
        for p in &self.parts {
            all.entry(p.asset.id.clone())
                .or_insert_with(|| p.media.path.clone());
        }
        Arc::new(all)
    }
}

impl Session {
    pub(crate) fn recording_group(&self, id: &str) -> Option<u64> {
        if let Some(rest) = id.strip_prefix("take-") {
            let mut fields = rest.split('-');
            let stamp = fields.next()?.parse::<u64>().ok()?;
            let _frame = fields.next()?.parse::<u64>().ok()?;
            let digest = fields.next()?;
            if fields.next().is_none()
                && digest.len() == 20
                && self
                    .edit
                    .assets
                    .get(id)
                    .is_some_and(|a| a.hash.starts_with(digest))
            {
                return Some(stamp);
            }
        }
        // Earlier builds used UUID files in Editorial/Live without take IDs.
        self.paths
            .get(id)
            .is_some_and(|p| render::program_fragment(p))
            .then_some(0)
    }

    pub(crate) fn can_auto_add(&self) -> bool {
        self.capture.running
            && !self.read_only
            && self.review.is_none()
            && !self.source_preview()
            && !self.edit.lane(1).locked
            && !self.playing
            && self.adjustment.is_none()
            && !self.preparing_output()
    }

    pub(crate) fn toggle_auto_add(&mut self) {
        if self.capture.auto.take().is_some() || !self.can_auto_add() {
            return;
        }
        self.capture.auto = Some(AutoAdd {
            project: self.project_id().to_owned(),
            timeline: self.timeline_id().to_owned(),
            cursor: self.capture.ready(),
            last_revision: None,
        });
    }

    // An explicit, session-scoped edit. Idle capture still never changes the
    // document. An uninterrupted batch is a single Undo, and cannot follow
    // the operator to another tab or replace an Assistant proposal.
    pub(super) fn append_ready(&mut self) -> bool {
        let Some(mut auto) = self.capture.auto.take() else {
            return false;
        };
        if auto.project != self.project_id()
            || auto.timeline != self.timeline_id()
            || self.read_only
            || self.review.is_some()
            || self.edit.lane(1).locked
            || self.preparing_output()
            || self.failed_save
        {
            self.status = "Auto-add stopped · timeline unavailable".into();
            return true;
        }
        let end = self.capture.ready();
        let draining = end < (self.capture.queued_end * self.capture.fps as f64).round() as u64;
        if end <= auto.cursor || self.playing || self.adjustment.is_some() || self.source_preview()
        {
            if self.capture.running
                || (draining && self.capture.problem.is_none())
                || end > auto.cursor
            {
                self.capture.auto = Some(auto);
                return false;
            }
            return true;
        }
        let start = if auto.cursor == 0 {
            self.capture.start()
        } else {
            auto.cursor
        };
        let window = self.capture.window();
        let ops = match window.cut(start, end, self.edit.duration(), 1, uuid::Uuid::new_v4()) {
            Ok(ops) => ops,
            Err(_) => {
                self.status = "Auto-add stopped · break in recording".into();
                return true;
            }
        };
        let used = window.used(&ops);
        let remember = auto.last_revision != Some(self.edit.revision);
        if self.apply_batch(&used, ops, remember) && (self.capture.running || draining) {
            auto.last_revision = Some(self.edit.revision);
            auto.cursor = end;
            self.capture.auto = Some(auto);
        }
        true
    }

    pub(crate) fn review_live(&mut self, window: Window) {
        self.review_media = window;
    }

    pub(crate) fn apply_live(&mut self, window: &Window, ops: Vec<Op>) -> bool {
        self.apply_batch(window, ops, true)
    }

    fn apply_batch(&mut self, window: &Window, ops: Vec<Op>, remember: bool) -> bool {
        let mut base = (*self.edit).clone();
        window.enrich(&mut base);
        let next = match base.apply(base.revision, &ops) {
            Ok(doc) => doc,
            Err(reason) => {
                self.status = reason;
                return false;
            }
        };
        if remember {
            self.remember();
        }
        let epoch = self.epoch.load(Ordering::Acquire);
        for p in &window.parts {
            let id = &p.asset.id;
            if self.paths.contains_key(id) {
                continue;
            }
            p.media.keep.store(true, Ordering::Release);
            Arc::make_mut(&mut self.paths).insert(id.clone(), p.media.path.clone());
            self.sizes.insert(id.clone(), p.media.size);
            if let Some(cover) = &p.cover {
                self.thumbs
                    .entry(id.clone())
                    .or_default()
                    .insert(0, cover.clone());
            }
            self.job(Job::Analyze(
                epoch,
                p.media.path.clone(),
                (*p.asset).clone(),
                next.fps,
            ));
        }
        self.edit = Arc::new(next);
        self.status.clear();
        self.changed();
        true
    }

    pub(crate) fn save_program(&mut self, library: &clips::Clips) -> Result<()> {
        let (a, b) = self.capture.range();
        let window = self.capture.window();
        let ops = window.cut(a, b, 0, 1, uuid::Uuid::new_v4())?;
        let pinned = window.used(&ops);
        let mut base = Edit {
            fps: window.fps,
            ..Default::default()
        };
        pinned.enrich(&mut base);
        let edit = base.apply(0, &ops).map_err(anyhow::Error::msg)?;
        let source = &pinned.parts[0].asset;
        let portrait = source.height > source.width;
        let output = if portrait {
            clips::Output::Vertical
        } else {
            clips::Output::Landscape
        };
        let tx = self.tx.clone();
        library.save_highlight(
            output,
            move |file| {
                let paths = pinned.paths(&Arc::default());
                let graph = render::command(
                    &edit,
                    &paths,
                    0,
                    edit.duration(),
                    render::Target::Movie(portrait, file),
                )?;
                let result = render::execute(graph, &|| true);
                drop(pinned);
                result
            },
            move |error| {
                let _ = tx.send(Message::Notice(
                    error.unwrap_or_else(|| "Highlight saved to Clips".into()),
                ));
            },
        )
    }

    pub(crate) fn cut_program(&mut self) {
        let (start, end) = self.capture.range();
        let window = self.capture.window();
        let result = (|| -> Result<()> {
            ensure!(
                self.review.is_none() && self.tabs().len() < 64 && self.edit.fps == window.fps,
                "Finish the review or free a timeline tab first"
            );
            let mut ops = window.cut(start, end, 0, 1, uuid::Uuid::new_v4())?;
            ops.push(Op::Rename {
                name: format!("Highlight {}", self.tabs().len()),
            });
            let used = window.used(&ops);
            let mut check = Edit {
                fps: self.edit.fps,
                assets: self.edit.assets.clone(),
                ..Default::default()
            };
            used.enrich(&mut check);
            check.apply(0, &ops).map_err(anyhow::Error::msg)?;
            let live = !self.private();
            let old = self.timeline_id().to_owned();
            self.add_tab(false);
            ensure!(self.timeline_id() != old, "Cannot open a new highlight tab");
            if live {
                self.monitor(false);
            }
            ensure!(
                self.apply_live(&used, ops),
                "Cannot place the recorded range"
            );
            Ok(())
        })();
        if let Err(e) = result {
            self.status = e.to_string();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::timeline::{Scope, Snapshot as Request};
    use crate::recording::{NativeSpan, Recorder};
    use producer_native_media::recording::{RecordingHeader, RecordingTrack};
    use serde_json::json;

    fn synthetic_part(start: u64, end: u64, id: &str) -> Part {
        Part {
            start,
            end,
            cover: None,
            speech: "No audio",
            media: Arc::new(Media {
                _folder: None,
                path: PathBuf::new(),
                size: 1,
                keep: AtomicBool::new(true),
            }),
            asset: Arc::new(Asset {
                id: id.into(),
                name: id.into(),
                hash: "a".repeat(64),
                video: true,
                width: 640,
                height: 360,
                frames: end - start,
                ..Default::default()
            }),
        }
    }

    #[test]
    fn live_quotes_cross_sealed_chunks_but_not_gaps_or_expiry() {
        let mut c = Capture { fps: 30, ..Default::default() };
        for (i, text) in [(0, "Here"), (30, "we"), (60, "go."), (90, "New"), (125, "take")] {
            let mut p = synthetic_part(i,i+30,"speech");
            Arc::make_mut(&mut p.asset).words.push(Word {text:text.into(),start:2,end:29});
            c.parts.push_back(p);
        }
        let q = c.quotes();
        assert_eq!(q.len(),3);
        assert_eq!(q[0].text, "Here we go.");
        c.mark_quote(2,89);
        assert_eq!(c.range(), (2,89));
        c.parts.pop_front();
        c.selection = None;
        c.mark_quote(2,89);
        assert!(c.selection.is_none());
    }

    #[test]
    fn auto_add_is_opt_in_contiguous_and_undoable_as_one_batch() {
        let mut s = Session::default();
        s.capture.fps = 30;
        s.capture.running = true;
        s.capture.parts.push_back(synthetic_part(0, 60, "earlier"));
        assert!(!s.append_ready());
        assert!(s.edit.clips.is_empty());
        s.toggle_auto_add();
        s.capture.collapsed = true;
        for i in 1..=3 {
            s.capture
                .parts
                .push_back(synthetic_part(i * 60, (i + 1) * 60, &format!("shot-{i}")));
            assert!(s.append_ready());
            assert!(!s.append_ready());
            assert!(!s.private());
            assert_eq!(s.edit.duration(), 60 * i);
            assert_eq!(s.edit.clips.len(), i as usize);
            assert_eq!(s.edit.clips.last().unwrap().start, (i - 1) * 60);
        }
        assert_eq!(s.history.len(), 1);
        assert!(!s.edit.assets.contains_key("earlier"));
        s.undo();
        assert!(!s.capture.auto_adding() && s.edit.clips.is_empty());
        s.redo();
        assert_eq!(s.edit.duration(), 180);
        s.toggle_auto_add();
        s.add_tab(false);
        assert!(!s.capture.auto_adding());
        s.capture.parts.push_back(synthetic_part(240, 300, "other"));
        assert!(!s.append_ready() && s.edit.clips.is_empty());
    }

    #[test]
    fn auto_add_waits_for_playback_and_final_fragment_and_rejects_gaps() {
        let mut s = Session::default();
        s.capture.fps = 30;
        s.capture.running = true;
        s.toggle_auto_add();
        s.capture.parts.push_back(synthetic_part(3, 60, "start"));
        s.playing = true;
        assert!(!s.append_ready());
        assert!(s.playing && s.edit.clips.is_empty());
        s.playing = false;
        s.capture.running = false;
        s.capture.queued_end = 4.;
        assert!(s.append_ready() && s.capture.auto_adding());
        s.capture.parts.push_back(synthetic_part(60, 120, "end"));
        assert!(s.append_ready());
        assert_eq!(s.edit.duration(), 117);
        assert!(!s.capture.auto_adding());
        s.capture.running = true;
        s.toggle_auto_add();
        s.capture.parts.push_back(synthetic_part(150, 210, "gap"));
        assert!(s.append_ready());
        assert!(!s.capture.auto_adding());
        assert_eq!(s.edit.duration(), 117);
    }

    #[test]
    fn unsealed_ranges_gaps_and_expired_frames_are_rejected() {
        let mut capture = Capture {
            fps: 30,
            running: true,
            edge: 350,
            ..Default::default()
        };
        capture.parts.extend([
            synthetic_part(60, 120, "a"),
            synthetic_part(120, 180, "b"),
            synthetic_part(240, 300, "c"),
        ]);
        assert_eq!(capture.range(), (240, 300));
        let window = capture.window();
        let cut = |a, b| window.cut(a, b, 10, 1, uuid::Uuid::nil());
        assert!(cut(59, 100).is_err());
        assert!(cut(300, 301).is_err());
        assert!(cut(160, 250).is_err());
        assert!(cut(95, 95).is_err());
        let ops = cut(90, 150).unwrap();
        assert!(matches!(
            ops[0],
            Op::Insert {
                start: 10,
                source_in: 30,
                duration: 30,
                ..
            }
        ));
        assert!(matches!(
            ops[1],
            Op::Insert {
                start: 40,
                source_in: 0,
                duration: 30,
                ..
            }
        ));
        let mut s = Session::default();
        s.capture = capture;
        s.capture.selection = Some((90, 150));
        s.cut_program();
        assert!(!s.private());
        assert_eq!(s.edit.duration(), 60);
        assert_eq!(s.tabs().len(), 2);
        assert_eq!(s.edit.assets.len(), 2);
        s.undo();
        assert!(s.edit.clips.is_empty());
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG"]
    fn recording_chase_assistant_and_export_before_stop() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let tool = ffmpeg();
        let file = root.join("fixture.mp4");
        let output = Command::new(&tool)
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=320x180:r=30:d=8",
                "-f",
                "lavfi",
                "-i",
                "sine=f=700:r=48000:d=8",
                "-c:v",
                "libx264",
                "-g",
                "60",
                "-sc_threshold",
                "0",
                "-bf",
                "0",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-movflags",
                "frag_keyframe+empty_moov+default_base_moof",
            ])
            .arg(&file)
            .output()?;
        ensure!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let bytes = fs::read(&file)?;
        let mut offsets = Vec::new();
        let mut offset = 0;
        while offset + 8 <= bytes.len() {
            if &bytes[offset + 4..offset + 8] == b"moof" {
                offsets.push(offset);
            }
            let len = u32::from_be_bytes(bytes[offset..offset + 4].try_into()?) as usize;
            ensure!(len >= 8);
            offset += len;
        }
        assert_eq!(offsets.len(), 4);
        offsets.push(bytes.len());
        let adapter = root.join("test-adapter");
        fs::write(
            &adapter,
            r#"#!/bin/sh
test "$1" = "--input" && test -s "$2" && test "$3" = "--fps" && test "$4" = 30 || exit 2
echo '[{"text":"evidence","start":10,"end":24}]'
"#,
        )?;
        fs::set_permissions(&adapter, fs::Permissions::from_mode(0o700))?;
        let recorder = Recorder::new()?;
        let session = recorder.start(
            root.join("take-1"),
            RecordingHeader {
                version: 1,
                room: "private".into(),
                host_origin_ns: 1,
                asset_refs: Default::default(),
                tracks: (0..2)
                    .map(|id| RecordingTrack {
                        id,
                        source: format!("program-{id}"),
                        incarnation: 1,
                        width: 320,
                        height: 180,
                        audio: true,
                    })
                    .collect(),
            },
        )?;
        let mut s = Session::default();
        s.capture
            .begin(Source::Record(session), root, 30, Some(adapter));
        let init = &bytes[..offsets[0]];
        for t in 0..2 {
            assert!(recorder.event(session, t, 0, init, Default::default(), 0));
        }
        let spans = |i: usize| {
            [0, 1].map(|media| NativeSpan {
                start: (i * 2) as i64,
                rate: 1,
                duration: 2,
                duration_rate: 1,
                media,
            })
        };
        let append = |i: usize| {
            for t in 0..2 {
                assert!(recorder.event(
                    session,
                    t,
                    1,
                    &bytes[offsets[i]..offsets[i + 1]],
                    spans(i),
                    2
                ));
            }
        };
        let wait = |s: &mut Session, target| -> Result<()> {
            let deadline = Instant::now() + Duration::from_secs(15);
            while Instant::now() < deadline {
                let p = recorder.snapshot();
                ensure!(p.error.is_none(), "{:?}", p.error);
                s.capture.take(&p);
                s.capture.poll();
                if s.capture.ready() == target
                    && s.capture.parts.iter().all(|p| p.speech == "Transcribed")
                {
                    return Ok(());
                }
                thread::sleep(Duration::from_millis(20));
            }
            anyhow::bail!(
                "Waiting for {target}, got {} · {:?} · {:?}",
                s.capture.ready(),
                s.capture.problem,
                s.capture.parts.iter().map(|p| p.speech).collect::<Vec<_>>()
            )
        };
        append(0);
        wait(&mut s, 60)?;
        assert!(s.capture.parts[0].cover.is_some());
        append(1);
        wait(&mut s, 120)?;
        let scope = Scope::new(&s, None);
        let req = Request {
            edit: s.edit.clone(),
            playhead: 0,
            selected: None,
        };
        let report = scope.inspected(req.inspect(json!({}))?);
        assert_eq!(
            report["liveRecording"]["segments"][1]["words"][0]["start"],
            70
        );
        assert!(!report
            .to_string()
            .contains(&root.to_string_lossy().to_string()));
        assert!(!scope
            .annotate(req.summary())
            .to_string()
            .contains("evidence"));
        let args = json!({"projectId":s.project_id(),"timelineId":s.timeline_id(),"expected":0,
            "destination":"create","liveRange":{"start":45,"end":90},
            "operations":[{"op":"rename","name":"Moment"},
                {"op":"title","value":{"id":"quote","kind":"caption","text":"evidence","start":25,"duration":14}}]});
        let mut draft = scope.submit(&req, args)?.timeline.unwrap();
        append(2);
        wait(&mut s, 180)?;
        assert_eq!(s.edit.revision, 0);
        assert!(s.capture.running && !s.private());
        assert!(draft.prepare_review(&s));
        s.review_live(draft.review_media());
        s.review(Some(draft.draft.clone()));
        assert!(s.private() && s.edit.clips.is_empty());
        let review = s.review_media.paths(&s.paths);
        let preview =
            render::command(&draft.draft, &review, 15, 1, render::Target::Picture(false))?
                .output()?;
        ensure!(
            preview.status.success() && !preview.stdout.is_empty(),
            "{}",
            String::from_utf8_lossy(&preview.stderr)
        );
        s.review(None);
        assert!(draft.commit(&mut s));
        assert_eq!(s.edit.duration(), 45);
        assert_eq!(s.edit.titles[0].start, 25);
        assert_eq!(s.edit.clips.len(), 2);
        assert!(!s.private());
        let library = clips::Clips::default();
        library.load(root);
        s.capture.selection = Some((45, 90));
        s.save_program(&library)?;
        let deadline = Instant::now() + Duration::from_secs(20);
        while library.status().saving && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        let status = library.status();
        assert!(status.error.is_none(), "{:?}", status.error);
        let file = &status.recent[0].files[0];
        assert!(file.path.is_file() && file.duration_ms.abs_diff(1500) < 100);
        assert!(library.local_queue().is_empty());
        assert!(recorder.snapshot().busy());
        append(3);
        let movies = render::pair(&s.edit, &s.paths, &root.join("private-export"), || true)?;
        for movie in movies {
            let output = storage::probe(&tool, &movie, 30)?;
            assert!(output.video && output.audio);
            assert!(output.frames.abs_diff(45) <= 1);
        }
        wait(&mut s, 240)?;
        assert_eq!(recorder.snapshot().phase, "recording");
        for t in 0..2 {
            assert!(recorder.event(session, t, 2, &[], Default::default(), 0));
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while recorder.snapshot().busy() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(recorder.snapshot().phase, "saved");
        s.capture.take(&recorder.snapshot());
        s.capture.poll();
        assert!(!s.capture.running);
        assert_eq!(s.capture.edge, 240);
        crate::rune_studio::timeline::capture::verify_drag(&s.capture, &s.edit);
        let unclaimed = s.capture.parts[3].media.path.clone();
        drop(scope);
        drop(draft);
        s.capture = Capture::default();
        assert!(!unclaimed.exists());
        storage::save(root, &s.edit, &s.paths)?;
        let (reopened, paths) = storage::load(root)?.unwrap();
        assert_eq!(reopened.duration(), 45);
        assert_eq!(paths.len(), 2);
        assert!(paths.values().all(|p| p.exists()
            && p.parent()
                .unwrap()
                .parent()
                .unwrap()
                .ends_with("Editorial/Live/Chunks")));
        let folders: std::collections::BTreeSet<_> =
            paths.values().map(|p| p.parent().unwrap()).collect();
        assert_eq!(folders.len(), 1);
        let groups: std::collections::BTreeSet<_> = paths
            .keys()
            .map(|id| s.recording_group(id).unwrap())
            .collect();
        assert_eq!(groups.len(), 1);
        assert!(!groups.contains(&0));
        // Same fragment goes through the real rolling Clips path with a nonzero PTS.
        let clips = clips::Clips::default();
        clips.load(root);
        assert_eq!(clips.status().recent.len(), 1);
        let (id, _) = clips.begin()?;
        assert!(clips.event(id, 0, 0, init, &[]));
        assert!(clips.event(id, 0, 1, &bytes[offsets[1]..offsets[2]], &spans(1)));
        let b = clips.editorial().flatten().unwrap();
        s.capture.begin(Source::Clips(b.since), root, 30, None);
        s.capture.replay(b);
        let deadline = Instant::now() + Duration::from_secs(10);
        while s.capture.ready() == 0 && Instant::now() < deadline {
            s.capture.poll();
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(s.capture.range(), (60, 120));
        clips.end(None);
        Ok(())
    }
}

#[cfg(test)]
impl Capture {
    pub(crate) fn set_test_rate(&mut self, fps: u32) {
        self.fps = fps;
    }
}
#[cfg(test)]
impl Session {
    pub(crate) fn fixture_covers(&mut self) {
        for p in &self.capture.parts {
            if let Some(cover) = &p.cover {
                self.thumbs
                    .entry(p.asset.id.clone())
                    .or_default()
                    .insert(0, cover.clone());
            }
        }
    }
}

#[cfg(test)]
mod continuity {
    use super::*;
    use std::io::Read;

    // Exercise the exact compositor, one-frame seeking, and the encoded movie
    // over a known continuously illuminated source. No viewer or recorder needed.
    fn verify(doc: &Edit, paths: &Paths) -> Result<()> {
        let (w, h) = render::size(false, false);
        let mut frame = vec![0u8; w * h * 3 / 2];
        let mut graph = render::command(
            doc,
            paths,
            0,
            doc.duration(),
            render::Target::Picture(false),
        )?;
        let mut child = graph.stdout(std::process::Stdio::piped()).spawn()?;
        let mut stdout = child.stdout.take().unwrap();
        let mut missing = Vec::new();
        let mut seams = vec![];
        for i in 0..doc.duration() {
            stdout.read_exact(&mut frame)?;
            if !frame[..w * h].iter().any(|y| *y > 40) {
                missing.push(i);
            }
            if doc.clips.iter().any(|c| c.start == i || c.end() == i + 1) {
                seams.push((i, frame.clone()));
            }
        }
        drop(stdout);
        ensure!(child.wait()?.success(), "preview failure");
        ensure!(missing.is_empty(), "missing frames {missing:?}");
        for (i, expected) in &seams {
            let still =
                render::command(doc, paths, *i, 1, render::Target::Picture(false))?.output()?;
            ensure!(
                still.status.success() && still.stdout == *expected,
                "seek diverged at {i}"
            );
        }
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("clip.mp4");
        render::execute(
            render::command(
                doc,
                paths,
                0,
                doc.duration(),
                render::Target::Movie(false, &file),
            )?,
            &|| true,
        )?;
        let scan = Command::new(ffmpeg())
            .args(["-nostdin", "-hide_banner", "-i"])
            .arg(&file)
            .args([
                "-vf",
                "blackframe=amount=99:threshold=25",
                "-an",
                "-f",
                "null",
                "-",
            ])
            .output()?;
        let report = String::from_utf8_lossy(&scan.stderr);
        ensure!(
            scan.status.success() && !report.contains("pblack:"),
            "{report}"
        );
        eprintln!(
            "Verified {} preview frames, {} boundary seeks and encoded movie",
            doc.duration(),
            seams.len()
        );
        Ok(())
    }

    #[test]
    #[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG"]
    fn audio_lead_in_older_program_media_does_not_black_out_each_cut() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path().join("Editorial/Live");
        fs::create_dir_all(&dir)?;
        let input = dir.join(format!("{}.mp4", uuid::Uuid::new_v4()));
        let output = Command::new(ffmpeg())
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=320x180:r=30:d=2",
                "-f",
                "lavfi",
                "-i",
                "sine=f=700:r=48000:d=2",
                "-vf",
                "setpts=PTS+1",
                "-vsync",
                "0",
                "-c:v",
                "libx264",
                "-bf",
                "0",
                "-c:a",
                "aac",
            ])
            .arg(&input)
            .output()?;
        ensure!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let mut asset = storage::probe(&ffmpeg(), &input, 30)?;
        asset.frames = 60;
        let mut base = Edit {
            fps: 30,
            ..Default::default()
        };
        let id = asset.id.clone();
        base.assets.insert(id.clone(), asset);
        let ops: Vec<_> = [(0, 43, 17), (17, 0, 60), (77, 0, 60)]
            .into_iter()
            .enumerate()
            .map(|(i, (start, source_in, duration))| Op::Insert {
                asset: id.clone(),
                id: format!("clip-{i}"),
                lane: 1,
                start,
                source_in,
                duration,
            })
            .collect();
        let doc = base.apply(0, &ops).map_err(anyhow::Error::msg)?;
        verify(&doc, &Paths::from([(id, input)]))
    }

    #[test]
    #[ignore = "manual opt-in, local illuminated highlight fixture"]
    fn existing_program_highlight() -> Result<()> {
        let root =
            PathBuf::from(std::env::var_os("LIVE_HIGHLIGHT_FIXTURE").context("Choose a fixture")?);
        let (doc, paths) = storage::load(&root)?.context("Missing fixture")?;
        ensure!(
            doc.duration() <= 30 * u64::from(doc.fps)
                && doc.clips.len() >= 2
                && doc.clips.iter().all(|c| paths
                    .get(&c.asset)
                    .is_some_and(|p| render::program_fragment(p)))
        );
        verify(&doc, &paths)
    }
}

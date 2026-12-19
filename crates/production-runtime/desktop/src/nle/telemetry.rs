//! Private monitor telemetry. A push into Rune's latest-frame slot can be
//! overwritten before draw. Only the first UI submit of a given serial counts.
//! This boundary precedes physical scan-out. A GPU timestamp is the UI pass.
use super::{clock::Transport, CanvasView, Duration, Instant, Session, VecDeque};
use rune::native_surface::FrameTiming;
use std::sync::{Arc, Mutex, Weak};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Scrub,
    Edit,
    Hold,
    Play,
}

impl Mode {
    pub(super) fn still(hold: bool, update: bool) -> Self {
        match (hold, update) {
            (false, _) => Self::Scrub,
            (true, false) => Self::Edit,
            (true, true) => Self::Hold,
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Play => "Play",
            Self::Scrub => "Scrub",
            Self::Edit => "Edit",
            Self::Hold => "Still",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Sample {
    Play(u64),
    Still(Mode, Instant, Option<&'static str>),
}

#[derive(Clone, Default)]
struct Latency {
    requests: u64,
    draws: u64,
    recent: VecDeque<Duration>,
    prepared: bool,
}

impl Latency {
    fn record(&mut self, elapsed: Duration) {
        self.draws += 1;
        if self.recent.len() == 120 {
            self.recent.pop_front();
        }
        self.recent.push_back(elapsed);
    }
    fn p95(&mut self) -> Option<Duration> {
        let index = (self.recent.len() * 95).div_ceil(100).checked_sub(1)?;
        Some(*self.recent.make_contiguous().select_nth_unstable(index).1)
    }
}

#[derive(Clone, Default)]
struct Playback {
    requested: Option<Instant>,
    clock: Weak<Transport>,
    fps: u32,
    first: Option<Instant>,
    last: Option<Instant>,
    recent: VecDeque<Instant>,
    published: u64,
    through: u64,
    drawn: u64,
    stalls: u64,
    #[cfg(debug_assertions)]
    intervals_us: Vec<u64>,
    longest: Duration,
    peak_lag: Option<u64>,
    path: &'static str,
    height: u32,
}

impl Playback {
    fn draw(&mut self, at: Instant, frame: u64) {
        if let Some(last) = self.last {
            let gap = at.saturating_duration_since(last);
            self.longest = self.longest.max(gap);
            #[cfg(debug_assertions)]
            if self.intervals_us.len() < 1200 {
                self.intervals_us.push(gap.as_micros() as u64);
            }
            if gap.as_secs_f64() * f64::from(self.fps) > 1.5 {
                self.stalls += 1;
            }
        }
        self.first.get_or_insert(at);
        self.last = Some(at);
        while self.recent.len() >= 180 || self.recent.front().is_some_and(|&t| {
            at.saturating_duration_since(t) > Duration::from_secs(1)
        }) {
            self.recent.pop_front();
        }
        self.recent.push_back(at);
        self.through = frame.saturating_add(1);
        self.drawn += 1;
        if let Some(clock) = self.clock.upgrade().filter(|c| !c.drained()) {
            if let Some(audio) = clock.frame(self.fps) {
                self.peak_lag = Some(self.peak_lag.unwrap_or(0).max(audio.abs_diff(frame)));
            }
        }
    }

    fn rate(&self, now: Option<Instant>, rolling: bool) -> Option<f64> {
        let last = self.last?;
        // Allow a normal inter-frame interval before charging a live stall.
        let end = now.filter(|t| {
            t.saturating_duration_since(last).as_secs_f64() * f64::from(self.fps) > 1.5
        }).unwrap_or(last);
        let (first, count) = if rolling {
            (*self.recent.front()?, self.recent.len() as u64)
        } else {
            (self.first?, self.drawn)
        };
        let span = end.saturating_duration_since(first).as_secs_f64();
        (span >= 0.25).then(|| count.saturating_sub(1) as f64 / span)
    }
}

#[derive(Clone, Default)]
struct Draws {
    play: Playback,
    still: [Latency; 3],
    last: Option<(Mode, Duration, u32)>,
    path: Option<&'static str>,
    completed: Option<(Instant, Duration, Option<f64>)>,
}

#[derive(Default)]
struct Monitor {
    draws: Draws,
    pending: VecDeque<(u64, Sample, u32)>,
    in_flight: VecDeque<(u64, Instant)>,
}

impl Monitor {
    fn observe(&mut self, timing: FrameTiming) {
        let at = timing.submitted_at;
        if let Some(done) = timing.completed_at {
            // A GPU can have multiple submissions in flight. Keeping only
            // the newest ID would hide slower completions under pressure.
            let Some(index) = self.in_flight.iter().position(|&v| v == (timing.frame_id, at)) else {
                return;
            };
            self.in_flight.remove(index);
            if self.draws.completed.is_some_and(|v| v.0 > at) {
                return;
            }
            let gpu = timing.gpu_start_seconds.zip(timing.gpu_end_seconds)
                .filter(|(a, b)| b > a && b.is_finite() && a.is_finite())
                .map(|(a, b)| (b - a) * 1000.);
            self.draws.completed = Some((at, done.saturating_duration_since(at), gpu));
            return;
        }
        let Some(index) = self.pending.iter().position(|x| x.0 == timing.frame_id) else {
            return; // repaint, abandoned playback or stale project
        };
        let (_, sample, height) = self.pending[index];
        self.pending.drain(..=index);
        if self.in_flight.len() == 32 {
            self.in_flight.pop_front();
        }
        self.in_flight.push_back((timing.frame_id, at));
        let d = &mut self.draws;
        match sample {
            Sample::Play(offset) => {
                d.play.height = height;
                d.play.draw(at, offset);
                d.last = Some((Mode::Play, Duration::ZERO, height));
                d.path = Some(d.play.path);
            }
            Sample::Still(mode, start, path) => {
                let elapsed = at.saturating_duration_since(start);
                if let Some(latency) = d.still.get_mut(mode as usize) {
                    latency.record(elapsed);
                }
                d.last = Some((mode, elapsed, height));
                d.path = path;
            }
        }
    }
}

#[derive(PartialEq)]
struct Scope {
    project: String,
    timeline: String,
    source: Option<String>,
    review: bool,
    view: CanvasView,
    quality: &'static str,
}

#[derive(Default)]
struct State {
    scope: Option<Scope>,
    input: Option<(Mode, Instant)>,
    monitors: [Monitor; 2],
}

#[derive(Default)]
pub(super) struct Telemetry(Mutex<State>);

impl Telemetry {
    pub(super) fn scope(&self, session: &Session) {
        let scope = Scope {
            project: session.project_id().to_owned(),
            timeline: session.timeline_id().to_owned(),
            source: session.source_id().map(str::to_owned),
            review: session.review.is_some(),
            view: session.view,
            quality: session.preview_quality(),
        };
        let mut state = self.0.lock().unwrap();
        if state.scope.as_ref() != Some(&scope) {
            *state = State { scope: Some(scope), ..Default::default() };
        }
    }

    pub(super) fn input(&self, kind: Mode, at: Instant) {
        self.0.lock().unwrap().input = Some((kind, at));
    }

    pub(super) fn reset_scrub(&self) {
        for m in &mut self.0.lock().unwrap().monitors {
            m.draws.still[Mode::Scrub as usize] = Latency::default();
            m.pending.retain(|(_, s, _)| !matches!(s, Sample::Still(Mode::Scrub, ..)));
        }
    }

    pub(super) fn still(&self, mode: Mode, view: CanvasView, prepared: bool) -> Instant {
        let mut state = self.0.lock().unwrap();
        for i in indices(view) {
            let monitor = &mut state.monitors[i];
            let stat = &mut monitor.draws.still[mode as usize];
            if stat.prepared != prepared {
                // The same quality setting can switch from direct to prepared
                // as the background render finishes, or back after an edit.
                *stat = Latency { prepared, ..Default::default() };
                monitor.pending.retain(|(_, sample, _)| {
                    !matches!(sample, Sample::Still(k, ..) if *k == mode)
                });
            }
            stat.requests += 1;
        }
        state.input.take().filter(|p| p.0 == mode).map_or_else(Instant::now, |p| p.1)
    }

    pub(super) fn start(&self, clock: &Arc<Transport>, fps: u32, at: Instant, path: &'static str) {
        let mut state = self.0.lock().unwrap();
        let requested = state.input.take().filter(|p| p.0 == Mode::Play).map_or(at, |p| p.1);
        for m in &mut state.monitors {
            m.pending.clear();
            m.draws.last = None;
            m.draws.path = None;
            m.in_flight.clear();
            m.draws.completed = None;
            m.draws.play = Playback {
                clock: Arc::downgrade(clock), requested: Some(requested), fps, path,
                ..Default::default()
            };
        }
    }

    // A regular producer can straddle a display refresh and alternate
    // between one and three refresh intervals. The last published
    // pair may still be in flight. Never wait for a window draw.
    pub(super) fn uneven_draws(&self, clock: &Arc<Transport>, next: u64) -> bool {
        let Ok(state) = self.0.try_lock() else { return false };
        let play = &state.monitors[0].draws.play;
        play.clock.as_ptr() == Arc::as_ptr(clock)
            && next.checked_sub(play.through).is_some_and(|lag| lag <= 1)
            && play.fps == 30
            && uneven_intervals(&play.recent)
    }

    // Only offer a grace window when the UI is one submission behind.
    // A hidden monitor, another generation, or a paused window must never
    // continually hold up the audio-driven presentation thread.
    pub(super) fn pair_pending(&self, clock: &Arc<Transport>, next: u64) -> bool {
        let Ok(state) = self.0.try_lock() else { return false };
        state.monitors.iter().any(|m| {
            let play = &m.draws.play;
            play.clock.as_ptr() == Arc::as_ptr(clock)
                && play.published == next
                && next.checked_sub(play.through) == Some(1)
        })
    }

    // The private playback probe is capped at 1200 frames. Report every
    // outlier as well as the tail, independently for the two orientations.
    #[cfg(debug_assertions)]
    pub(super) fn pacing_report(&self) -> String {
        let intervals = self.0.lock().unwrap().monitors.each_ref().map(|m|m.draws.play.intervals_us.clone());
        let views = intervals.map(|mut samples| {
            let gaps = samples.iter().enumerate().filter(|(_,n)|**n > 50_000)
                .map(|(i,n)|[i as u64+1,*n]).collect::<Vec<_>>();
            samples.sort_unstable();
            let quantile = |p:usize| samples.get((samples.len()*p).div_ceil(100).saturating_sub(1)).copied();
            serde_json::json!({"intervals":samples.len(),"p95us":quantile(95),"p99us":quantile(99),"maxUs":samples.last(),"gapIntervals":gaps})
        });
        serde_json::to_string(&views).unwrap_or_default()
    }

    pub(super) fn fallback(&self, i: usize, clock: &Arc<Transport>) {
        let mut state = self.0.lock().unwrap();
        let play = &mut state.monitors[i].draws.play;
        if play.clock.as_ptr() == Arc::as_ptr(clock) {
            play.path = "Cache + fallback";
        }
    }

    pub(super) fn path(&self, mode: Mode, view: CanvasView) -> Option<&'static str> {
        let state = self.0.lock().unwrap();
        let d = &state.monitors[indices(view).start].draws;
        d.last.filter(|v| v.0 == mode).and(d.path)
    }

    pub(super) fn publish(&self, i: usize, serial: u64, sample: Sample, height: u32) {
        let mut state = self.0.lock().unwrap();
        let m = &mut state.monitors[i];
        if let Sample::Play(offset) = sample {
            m.draws.play.published = offset + 1;
        }
        if m.pending.len() == 32 {
            m.pending.pop_front();
        }
        m.pending.push_back((serial, sample, height));
    }

    fn observe(&self, i: usize, timing: FrameTiming) {
        // May be called by wgpu's completion thread. Never panic or wait
        // for a UI operation while a device lock is held.
        if let Ok(mut state) = self.0.lock() {
            state.monitors[i].observe(timing);
        }
    }
}

// Look for a repeated short / long pattern, not an isolated hitch,
// a slow decoder or a change in playback speed.
fn uneven_intervals(recent: &VecDeque<Instant>) -> bool {
    if recent.len() < 12 { return false; }
    let mut last = recent.iter().rev().take(12).copied();
    let mut end = last.next().unwrap();
    let newest = end;
    let (mut short, mut long) = (0, 0);
    for start in last {
        let gap = end.saturating_duration_since(start).as_micros();
        if !(8_000..=58_000).contains(&gap) { return false; }
        short += usize::from(gap < 24_000);
        long += usize::from(gap > 43_000);
        end = start;
    }
    // Eleven 30 fps intervals span about 367 ms, plus or minus a refresh.
    short >= 2 && long >= 2
        && (345..=388).contains(&newest.saturating_duration_since(end).as_millis())
}

#[test]
fn draw_feedback_requires_repeated_jitter_at_normal_speed() {
    let test = |deltas: [u64; 11]| {
        let mut now = Instant::now();
        let mut recent = VecDeque::from([now]);
        for gap in deltas {
            now += Duration::from_millis(gap);
            recent.push_back(now);
        }
        uneven_intervals(&recent)
    };
    assert!(!test([33; 11]));
    assert!(!test([17,50,33,33,33,33,33,33,33,33,33]));
    assert!(!test([17,50,33,33,33,33,33,33,17,50,90]));
    assert!(test([17,50,33,33,33,33,33,33,17,50,33]));
}

fn indices(view: CanvasView) -> std::ops::Range<usize> {
    match view {
        CanvasView::Landscape => 0..1,
        CanvasView::Vertical => 1..2,
        CanvasView::Both => 0..2,
    }
}

impl Session {
    pub(super) fn observe_monitor(&self) {
        super::scheduler::watch_memory();
        self.player.stats.telemetry.scope(self);
        for (i, surface) in self.surfaces.iter().enumerate() {
            let stats = Arc::downgrade(&self.player.stats);
            surface.set_observer(Arc::new(move |timing| {
                if let Some(stats) = stats.upgrade() {
                    stats.telemetry.observe(i, timing);
                }
            }));
        }
    }

    pub(super) fn monitor_mode(&self) -> Mode {
        if self.adjustment.is_some() {
            Mode::Edit
        } else if self.player.skimming() || self.shuttle_clock.is_some() {
            Mode::Scrub
        } else if self.playing {
            Mode::Play
        } else {
            Mode::Hold
        }
    }

    // One short readout while editing. For dual output show the slower view.
    // Keep formatting and quantile work out of the render callback.
    pub(crate) fn drawn_preview_height(&self) -> Option<u32> {
        let mode = self.monitor_mode();
        let state = self.player.stats.telemetry.0.try_lock().ok()?;
        let mut lowest = u32::MAX;
        for i in indices(self.view) {
            let (_, _, height) = state.monitors[i].draws.last.filter(|v| v.0 == mode)?;
            lowest = lowest.min(height);
        }
        Some(lowest)
    }

    pub(crate) fn preview_badge(&self) -> String {
        if let Some(proxy) = self.held_quality() { return proxy.into(); }
        let request = self.preview_quality();
        match self.drawn_preview_height() {
            Some(h) if request == "Auto" || (request == "1080p" && h < 1080) =>
                format!("{request} → {h}p"),
            _ => request.into(),
        }
    }

    // A paused still is normally full resolution. Pausing does not constitute
    // a playback quality recovery. Wait for a real play or scrub submission.
    pub(crate) fn moving_preview_height(&self) -> Option<u32> {
        if !matches!(self.monitor_mode(), Mode::Play | Mode::Scrub) { return None; }
        self.drawn_preview_height()
    }

    pub(crate) fn monitor_readout(&self) -> String {
        let mode = self.monitor_mode();
        let state = self.player.stats.telemetry.0.lock().unwrap();
        let mut rate = f64::INFINITY;
        let mut latency = Duration::ZERO;
        let mut size = 0;
        let now = Instant::now();
        for i in indices(self.view) {
            let d = &state.monitors[i].draws;
            let Some((_, elapsed, height)) = d.last.filter(|p| p.0 == mode) else {
                return String::new();
            };
            if mode == Mode::Play {
                let Some(fps) = d.play.rate(Some(now), true) else {
                    return format!("Starting · {height}p");
                };
                rate = rate.min(fps);
            }
            size = height;
            latency = latency.max(elapsed);
        }
        drop(state);
        if mode == Mode::Play {
            format!("{rate:.1} fps · {size}p")
        } else {
            format!("{} {:.1} ms · {size}p", mode.name(), latency.as_secs_f64() * 1000.)
        }
    }

    pub(crate) fn monitor_metrics(&self) -> Vec<(&'static str, String)> {
        let state = self.player.stats.telemetry.0.lock().unwrap();
        let mut draws: Vec<_> = indices(self.view).map(|i| state.monitors[i].draws.clone()).collect();
        drop(state);
        let mut rows = Vec::new();
        let now = (self.monitor_mode() == Mode::Play).then(Instant::now);
        let views = draws.iter().map(|d| &d.play);
        let first = &draws[0].play;
        if first.requested.is_some() {
            let rates = views.clone().map(|p| {
                p.rate(now, false).map_or_else(|| "—".into(), |f| format!("{f:.1}"))
            }).collect::<Vec<String>>().join(" / ");
            let label = match (now.is_some(), self.view == CanvasView::Both) {
                (true, true) => "Playing L / P",
                (false, true) => "Last play L / P",
                (true, false) => "Playing",
                (false, false) => "Last play",
            };
            rows.push((label, format!("{rates} fps · target {}", first.fps)));
            let start = views.clone().filter_map(|v| {
                Some(v.first?.saturating_duration_since(v.requested?))
            }).max();
            if let Some(start) = start {
                let path = if views.clone().any(|v| v.path != first.path) {
                    "Mixed"
                } else {
                    first.path
                };
                let size = views.clone().map(|v| v.height).max().unwrap_or(0);
                rows.push(("First draw", format!("{} ms · {size}p {path}", start.as_millis())));
            }
            let drawn = views.clone().map(|v| v.drawn.to_string()).collect::<Vec<_>>().join(" / ");
            let missed = views.clone().map(|v| {
                // Avoid reporting the latest picture as lost while its UI submission is pending.
                let expected = if now.is_some() { v.through } else { v.published };
                expected.saturating_sub(v.drawn).to_string()
            }).collect::<Vec<_>>().join(" / ");
            rows.push(("Frames", format!("{drawn} drawn · {missed} missed")));
            let stalls = views.clone().map(|v| v.stalls).max().unwrap_or(0);
            let longest = views.clone().map(|v| v.longest.as_millis()).max().unwrap_or(0);
            rows.push(("Pacing", format!("{stalls} gaps · {longest} ms max")));
            let audio = views.clone().filter_map(|v| v.peak_lag).max();
            if let Some(peak) = audio {
                let resets = self.preview_resyncs();
                rows.push(("A/V clock", format!("{peak}f peak · {resets} resyncs")));
            }
        }
        for kind in [Mode::Scrub, Mode::Edit, Mode::Hold] {
            // Worst p95 and fewest draws across the active views. Quantile
            // selection mutates only our snapshot, preserving the ring order.
            let slot = kind as usize;
            let requests = draws[0].still[slot].requests;
            if requests != 0 {
                let count = draws.iter().map(|d| d.still[slot].draws).min().unwrap_or(0);
                let p95 = draws.iter_mut().filter_map(|d| d.still[slot].p95()).max();
                let time = p95.map_or_else(|| "Waiting".into(), |d| {
                    format!("p95 {:.1} ms", d.as_secs_f64() * 1000.)
                });
                rows.push((kind.name(), format!("{time} · {count} of {requests} drawn")));
            }
        }
        let completion = draws.iter().filter_map(|s| s.completed);
        if let Some(ms) = completion.clone().filter_map(|v| v.2).max_by(f64::total_cmp) {
            rows.push(("UI GPU pass", format!("{ms:.2} ms")));
        } else if let Some(t) = completion.map(|v| v.1).max() {
            rows.push(("UI submit to completion", format!("{:.1} ms", t.as_secs_f64() * 1000.)));
        }
        #[cfg(target_os="macos")]
        if !rows.is_empty() { super::scheduler::append(&mut rows); }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw(id: u64, at: Instant) -> FrameTiming {
        FrameTiming {
            frame_id: id,
            submitted_at: at,
            completed_at: None,
            gpu_start_seconds: None,
            gpu_end_seconds: None,
        }
    }

    #[test]
    fn only_a_single_pending_pair_qualifies_for_grace() {
        let time = Instant::now();
        let clock = Arc::new(Transport::new(2, true));
        let t = Telemetry::default();
        t.start(&clock, 30, time, "Decoder");
        t.publish(0, 10, Sample::Play(0), 1080);
        t.publish(1, 11, Sample::Play(0), 1080);
        t.observe(0, draw(10, time));
        assert!(t.pair_pending(&clock, 1));
        assert!(!t.pair_pending(&Arc::new(Transport::new(2, true)), 1));
        t.publish(1, 12, Sample::Play(1), 1080);
        assert!(!t.pair_pending(&clock, 2));
        t.observe(1, draw(12, time));
        assert!(!t.pair_pending(&clock, 2));
    }

    #[test]
    fn overwritten_repainted_and_stale_frames_never_count_as_new_ui_draws() {
        let time = Instant::now();
        let clock = Arc::new(Transport::new(1, true));
        clock.picture(0, 0);
        let t = Telemetry::default();
        t.start(&clock, 30, time, "Decoder");
        t.publish(0, 10, Sample::Play(0), 1080);
        t.publish(0, 11, Sample::Play(1), 1080);
        clock.audio(3200); // frame 2 at 30 fps
        let first = draw(11, time + Duration::from_millis(40));
        t.observe(0, first.clone());
        t.observe(0, draw(11, time + Duration::from_millis(50)));
        t.observe(0, draw(10, time + Duration::from_millis(55)));
        t.observe(0, FrameTiming {
            completed_at: Some(time + Duration::from_millis(60)),
            gpu_start_seconds: Some(1.0),
            gpu_end_seconds: Some(1.002),
            ..first
        });
        let d = t.0.lock().unwrap().monitors[0].draws.clone();
        assert_eq!(d.play.drawn, 1);
        assert_eq!(d.play.through, 2);
        assert_eq!(d.play.peak_lag, Some(1));
        assert!((d.completed.unwrap().2.unwrap() - 2.).abs() < 0.001);
        t.publish(0, 12, Sample::Play(2), 1080);
        t.start(&clock, 30, time, "Decoder");
        t.observe(0, draw(12, time));
        assert_eq!(t.0.lock().unwrap().monitors[0].draws.play.drawn, 0);
    }

    #[test]
    fn pacing_counts_stalls_and_measures_real_submission_spacing() {
        let mut p = Playback { fps: 25, ..Default::default() };
        let time = Instant::now();
        for i in 0..=25 {
            p.draw(time + Duration::from_millis(i * 40), i);
        }
        assert_eq!(p.rate(None, false), Some(25.));
        assert_eq!(p.peak_lag, None);
        assert_eq!(p.stalls, 0);
        p.draw(time + Duration::from_millis(1200), 30);
        assert_eq!(p.stalls, 1);
        assert_eq!(p.longest, Duration::from_millis(200));
        assert!(p.rate(None, false).unwrap() < 22.);
        assert!(p.rate(Some(time + Duration::from_secs(2)), true).unwrap() < 15.);
    }

    #[test]
    fn gesture_latency_includes_input_delay_and_survives_hold() {
        let session = Session::default();
        let t = &session.player.stats.telemetry;
        let time = Instant::now();
        for serial in 1..=20 {
            t.input(Mode::Scrub, time);
            let input = t.still(Mode::Scrub, CanvasView::Both, false);
            for i in 0..2 {
                t.publish(i, serial, Sample::Still(Mode::Scrub, input, None), 1080);
                let latency = Duration::from_millis(serial + i as u64);
                t.observe(i, draw(serial, time + latency));
            }
        }
        t.still(Mode::Edit, CanvasView::Both, false);
        t.still(Mode::Hold, CanvasView::Both, false);
        let rows = session.monitor_metrics();
        assert_eq!(rows[0], ("Scrub", "p95 20.0 ms · 20 of 20 drawn".to_owned()));
        assert_eq!(rows[1].0, "Edit");
        assert_eq!(rows[2].0, "Still");
        t.still(Mode::Scrub, CanvasView::Both, true);
        assert_eq!(session.monitor_metrics()[0].1, "Waiting · 0 of 1 drawn");
        let mut session = session;
        session.set_preview_quality("540p");
        assert!(session.monitor_metrics().is_empty());
    }

    #[test]
    fn private_views_rebind_wake_after_room_reset() {
        use rune::native_surface::{ByteFrame, ColorInfo, Format};
        use std::sync::atomic::{AtomicU64, Ordering};
        let mut s = Session::default();
        let count = Arc::new(AtomicU64::new(0));
        let w = count.clone();
        s.set_monitor_waker(Arc::new(move || {
            w.fetch_add(1, Ordering::Relaxed);
        }));
        s.reset_room();
        for surface in &s.surfaces {
            surface.push_bytes(ByteFrame {
                width: 2, height: 2, format: Format::Nv12Video,
                color: ColorInfo::default(), planes: [vec![16; 4], vec![128; 2]],
            }, 1).unwrap();
        }
        assert_eq!(count.load(Ordering::Relaxed), 2);
    }
}

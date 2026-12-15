//! Speculate on the next source sample only. One small mailbox per player,
//! independent of the foreground Metal workers and of prepared previews.
//! Predictions can populate a source cache but can never present a frame.
use super::*;
use std::sync::{mpsc, Weak};

#[derive(Default)]
pub(super) struct Predictor {
    last: Option<(u64, u64, i64, Instant)>,
    next: Option<Request>,
    wake: Option<mpsc::SyncSender<()>>,
}
struct Request {
    generation: u64,
    token: Arc<AtomicU64>,
    edit: Arc<Edit>,
    frame: u64,
    time: Instant,
}

impl Predictor {
    // A jump, pause or reversal cancels the earlier prediction. Require two
    // consistent deltas before using the decoder for speculative work.
    fn observe(&mut self, generation: u64, frame: u64, now: Instant) -> Option<u64> {
        self.next = None;
        let (prior, prev, step, when) = self.last.replace((generation, frame, 0, now))?;
        if prior != generation || now.duration_since(when) > Duration::from_millis(85) {
            return None;
        }
        let delta = i64::try_from(frame).ok()? - i64::try_from(prev).ok()?;
        if !(1..=16).contains(&delta.unsigned_abs()) {
            return None;
        }
        self.last = Some((generation, frame, delta, now));
        if step.signum() != delta.signum() || delta.abs_diff(step) > 1 {
            return None;
        }
        frame.checked_add_signed(delta)
    }
}

impl Pool {
    pub(in crate::nle::playback) fn predict(
        self: &Arc<Self>,
        edit: Arc<Edit>,
        at: u64,
        _view: CanvasView,
        token: Arc<AtomicU64>,
        _full: bool,
    ) {
        // Both orientations and both resolutions consume the same source.
        let now = Instant::now();
        let generation = token.load(Ordering::Acquire);
        let Ok(mut p) = self.predictor.try_lock() else {
            return;
        };
        let Some(frame) = p.observe(generation, at, now) else {
            return;
        };
        if frame >= edit.duration() {
            return;
        }
        if p.wake.is_none() {
            let (tx, rx) = mpsc::sync_channel(1);
            let weak = Arc::downgrade(self);
            if thread::Builder::new()
                .name("source-lookahead".into())
                .spawn(move || run(weak, rx))
                .is_err()
            {
                return;
            }
            p.wake = Some(tx);
        }
        p.next = Some(Request {
            generation,
            token,
            edit,
            frame,
            time: now,
        });
        if let Some(tx) = &p.wake {
            let _ = tx.try_send(());
        }
    }
}

fn run(weak: Weak<Pool>, rx: mpsc::Receiver<()>) {
    while rx.recv().is_ok() {
        // Give the current pointer position first use of the VT decoder.
        thread::sleep(Duration::from_millis(3));
        let Some(pool) = weak.upgrade() else { return };
        let Some(r) = pool.predictor.lock().unwrap().next.take() else {
            continue;
        };
        if scheduler::pressure() != 0 || pool.output_busy.load(Ordering::Acquire)
            || r.token.load(Ordering::Acquire) != r.generation
            || r.time.elapsed() > Duration::from_millis(22)
        {
            continue;
        }
        let e = &r.edit;
        let at = r.frame;
        let motion = e
            .titles
            .iter()
            .filter(|t| t.start <= at && at < t.end())
            .filter_map(|t| Some((t, t.style.motion.as_ref()?)))
            .find_map(|(t, m)| {
                Some((
                    m.inputs.first()?,
                    (at - t.start).saturating_add_signed(m.offset),
                ))
            });
        let target = motion.or_else(|| {
            e.clips
                .iter()
                .filter(|c| e.visible(c) && c.picture_start() <= at && at < c.end())
                .max_by_key(|c| c.lane)
                .map(|c| (&c.asset, c.picture_source(at)))
        });
        if let Some((asset, frame)) = target {
            if let Some(src) = pool.get(e, asset, frame) {
                // Skip speculative work if a foreground decode is busy.
                let _ = src.read_cached(frame, true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn predictor_changes_direction_and_rejects_jumps_and_stale_edits() {
        let mut p = Predictor::default();
        let now = Instant::now();
        assert_eq!(p.observe(0, 10, now), None);
        assert_eq!(p.observe(0, 14, now), None);
        assert_eq!(p.observe(0, 18, now), Some(22));
        assert_eq!(p.observe(0, 14, now), None);
        assert_eq!(p.observe(0, 10, now), Some(6));
        assert_eq!(p.observe(0, 6, now + Duration::from_millis(170)), None);
        assert_eq!(p.observe(0, 216, now + Duration::from_millis(180)), None);
        assert_eq!(p.observe(1, 220, now + Duration::from_millis(190)), None);
        assert_eq!(p.observe(1, 224, now + Duration::from_millis(200)), None);
    }
}

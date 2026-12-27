//! Bounded, opt-in Dev telemetry. Record transport sampling, successful Program
//! delivery and handoff to Rune independently. PTS + revision join the stages.
//! Never retain a pixel buffer, wait for a reader, or perform I/O on a producer.
use crate::model::SetCamera;
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Mutex,
};

// Enough for a complete one-minute 30 Hz run plus warmup and readback.
const CAPACITY: usize = 2400;

struct Ring<T> {
    samples: Mutex<VecDeque<T>>,
    contended: AtomicU64,
}

impl<T: Clone> Ring<T> {
    fn new() -> Self {
        Self {
            samples: Mutex::new(VecDeque::with_capacity(CAPACITY)),
            contended: AtomicU64::new(0),
        }
    }

    fn push(&self, value: T) {
        if let Ok(mut q) = self.samples.try_lock() {
            if q.len() == CAPACITY {
                q.pop_front();
            }
            q.push_back(value);
        } else {
            self.contended.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn after(&self, since: f64, pts: impl Fn(&T) -> f64) -> Vec<T> {
        self.samples
            .lock()
            .unwrap()
            .iter()
            .filter(|s| pts(s) > since)
            .cloned()
            .collect()
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Tick {
    pub pts: f64,
    pub revision: u64,
    pub position: f64,
    pub motion: f64,
    pub camera: Option<SetCamera>,
    pub skipped: u64,
    pub refused: u64,
    pub cpu_ms: f64,
    pub playing: bool,
    pub show: Option<String>,
}

#[derive(Clone, Copy, Serialize)]
struct Stamp {
    pts: f64,
    revision: u64,
    at: f64,
    width: usize,
    height: usize,
}

type Lane = [Ring<Stamp>; 2];

pub(crate) struct Trace {
    ticks: Ring<Tick>,
    delivered: Lane,
    monitor: Lane,
}

impl Trace {
    pub(crate) fn enabled() -> Option<Self> {
        (std::env::var("PRODUCER_DEV_FRAME_TRACE").as_deref() == Ok("1")
            && std::env::var("PRODUCER_DEV_OPEN_LOCAL_ROOM").as_deref() == Ok("1"))
        .then(|| Self {
            ticks: Ring::new(),
            delivered: std::array::from_fn(|_| Ring::new()),
            monitor: std::array::from_fn(|_| Ring::new()),
        })
    }

    pub(crate) fn tick(&self, tick: Tick) {
        self.ticks.push(tick)
    }

    pub(crate) fn mark(
        &self,
        monitor: bool,
        output: usize,
        pts: f64,
        revision: u64,
        width: usize,
        height: usize,
    ) {
        let lane = if monitor {
            &self.monitor
        } else {
            &self.delivered
        };
        lane[output].push(Stamp {
            pts,
            revision,
            at: super::host_time(),
            width,
            height,
        })
    }

    pub(crate) fn snapshot(&self, since: f64) -> serde_json::Value {
        let read = |lane: &Lane| {
            lane.each_ref()
                .map(|ring| ring.after(since, |stamp| stamp.pts))
        };
        let missed = self.ticks.contended.load(Ordering::Relaxed)
            + self
                .monitor
                .iter()
                .chain(&self.delivered)
                .map(|r| r.contended.load(Ordering::Relaxed))
                .sum::<u64>();
        serde_json::json!({
            "ok": true,
            "pid": std::process::id(),
            "hostTime": super::host_time(),
            "mode": std::env::var("PRODUCER_GRAPH_MODE").unwrap_or_else(|_| "live".into()),
            "traceContention": missed,
            "ticks": self.ticks.after(since, |tick| tick.pts),
            "delivered": read(&self.delivered),
            "monitor": read(&self.monitor),
        })
    }
}

#[cfg(test)]
#[test]
fn trace_is_bounded_and_never_blocks_callback() {
    let ring = Ring::new();
    for i in 0..CAPACITY + 2 {
        ring.push(i);
    }
    assert_eq!(ring.after(0., |i| *i as f64)[0], 2);
    assert_eq!(ring.after(CAPACITY as f64, |i| *i as f64), [CAPACITY + 1]);
    let held = ring.samples.lock().unwrap();
    ring.push(0);
    assert_eq!(ring.contended.load(Ordering::Relaxed), 1);
    assert_eq!(held.len(), CAPACITY);
}

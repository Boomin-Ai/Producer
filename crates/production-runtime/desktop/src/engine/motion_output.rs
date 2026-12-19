//! One transient, local-only overlay per room. No command, snapshot, project
//! or assistant serialization can persist or replay an output confirmation.
use crate::{platform, render_graph::composition, take_control::LiveGrant};
use producer_production_contract::editorial::Title;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, RwLock,
};

const _: () = assert!(std::mem::size_of::<composition::Frame>() == 10508);
const CONFIRM_SECS: f64 = 8.;
const PREPARE_SECS: f64 = 15.;

#[derive(Clone)]
pub(crate) struct Bus {
    grant: LiveGrant,
    state: Arc<RwLock<State>>,
}

struct Cue {
    title: Title,
    fps: u32,
    revision: u64,
    epoch: u64,
    // All outputs, including relief submissions, share one presentation clock.
    first_pts: AtomicU64,
}

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Armed(Arc<Cue>, f64),
    Preparing(Arc<Cue>, f64),
    Playing(Arc<Cue>, f64),
    Failed(String),
}

pub(crate) enum Status {
    Idle,
    Armed,
    Preparing,
    Playing(String),
    Failed(String),
}

impl Cue {
    fn at(&self, pts: f64) -> Option<u64> {
        let origin = match self.first_pts.compare_exchange(
            0,
            pts.to_bits(),
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => pts,
            Err(raw) => f64::from_bits(raw),
        };
        if pts < origin {
            return None;
        }
        // Sample the nearest edit frame. A Program tick landing a fraction
        // early must not hold the previous frame and skip the following one.
        let local = (pts - origin) * f64::from(self.fps);
        (local < self.title.duration as f64)
            .then(|| (local.round() as u64).min(self.title.duration - 1))
    }
}

impl State {
    fn stale(&self, revision: u64, epoch: u64, now: f64) -> bool {
        let (cue, expires) = match self {
            Self::Armed(c, until) | Self::Preparing(c, until) => (c, *until),
            Self::Playing(c, until) => {
                let raw = c.first_pts.load(Ordering::Acquire);
                (
                    c,
                    if raw == 0 {
                        *until
                    } else {
                        f64::from_bits(raw) + c.title.duration as f64 / f64::from(c.fps)
                    },
                )
            }
            _ => return false,
        };
        cue.revision != revision || cue.epoch != epoch || now >= expires
    }
}

impl Bus {
    pub(super) fn new(grant: LiveGrant) -> Self {
        Self {
            grant,
            state: Default::default(),
        }
    }
    pub(crate) fn status(&self, title: Option<&Title>) -> Status {
        match &*self.state.read().unwrap() {
            State::Armed(c, until) if title == Some(&c.title) && *until > platform::host_time() => {
                Status::Armed
            }
            State::Preparing(..) => Status::Preparing,
            State::Playing(c, _) => Status::Playing(c.title.text.clone()),
            State::Failed(msg) => Status::Failed(msg.clone()),
            _ => Status::Idle,
        }
    }

    pub(crate) fn clear(&self) {
        *self.state.write().unwrap() = State::Idle;
    }

    pub(crate) fn arm(&self, t: &Title, fps: u32, revision: u64) {
        let mut state = self.state.write().unwrap();
        if matches!(*state, State::Playing(..) | State::Preparing(..)) {
            return;
        }
        let epoch = self.grant.epoch();
        if epoch == 0 {
            *state = State::Failed("Output permission is disabled".into());
        } else if fps > 0
            && t.duration > 0
            && t.style
                .motion
                .as_ref()
                .is_some_and(|m| m.world.is_none() && m.composition.is_some() && m.valid_for(t))
        {
            let cue = Arc::new(Cue {
                title: t.clone(),
                fps,
                revision,
                epoch,
                first_pts: AtomicU64::new(0),
            });
            *state = State::Armed(cue, platform::host_time() + CONFIRM_SECS);
        }
    }

    pub(crate) fn confirm(&self, t: &Title, fps: u32, revision: u64) {
        let Some(cue) = self.begin(t, fps, revision) else {
            return;
        };
        let bus = self.clone();
        let work = cue.clone();
        if let Err(e) = std::thread::Builder::new()
            .name("motion-prepare".into())
            .spawn(move || {
                let result = composition::prepare_live();
                bus.finish(work, result);
            })
        {
            self.finish(cue, Err(e.into()));
        }
    }

    fn begin(&self, t: &Title, fps: u32, revision: u64) -> Option<Arc<Cue>> {
        let now = platform::host_time();
        let mut state = self.state.write().unwrap();
        let State::Armed(c, _) = &*state else {
            return None;
        };
        if &c.title != t || c.fps != fps || state.stale(revision, self.grant.epoch(), now) {
            *state = State::Idle;
            return None;
        }
        let cue = c.clone();
        *state = State::Preparing(cue.clone(), now + PREPARE_SECS);
        Some(cue)
    }

    fn finish(&self, cue: Arc<Cue>, result: anyhow::Result<()>) {
        let mut state = self.state.write().unwrap();
        // A delayed pipeline completion must not undo Clear, a new shot, or a revocation.
        if !matches!(&*state,State::Preparing(pending,_) if Arc::ptr_eq(pending,&cue)) {
            return;
        }
        let now = platform::host_time();
        *state = if state.stale(cue.revision, self.grant.epoch(), now) {
            State::Idle
        } else if let Err(err) = result {
            State::Failed(err.to_string())
        } else {
            State::Playing(cue, now + PREPARE_SECS)
        };
    }

    // Retire on the serial Program owner, never from a late guest-clock slot.
    pub(super) fn retire(&self, revision: u64, now: f64) {
        let epoch = self.grant.epoch();
        if self
            .state
            .try_read()
            .is_ok_and(|s| s.stale(revision, epoch, now))
        {
            if let Ok(mut s) = self.state.try_write() {
                if s.stale(revision, epoch, now) {
                    *s = State::Idle;
                }
            }
        }
    }

    pub(crate) fn frame(
        &self,
        revision: u64,
        pts: f64,
        w: u32,
        h: u32,
    ) -> Option<composition::Frame> {
        let cue = {
            let state = self.state.try_read().ok()?;
            let State::Playing(c, _) = &*state else {
                return None;
            };
            if c.revision != revision || c.epoch != self.grant.epoch() {
                return None;
            }
            c.clone()
        };
        let local = cue.at(pts)?;
        let frame = composition::Frame::sample(&cue.title, cue.fps, local, w, h).ok()?;
        let state = self.state.try_read().ok()?;
        (self.grant.epoch() == cue.epoch
            && matches!(&*state,State::Playing(c,_) if Arc::ptr_eq(c,&cue)))
        .then_some(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::take_control::Journal;
    use producer_production_contract::editorial::{Composition, MotionLayer, MotionScene};

    fn title() -> Title {
        let mut t = Title {
            kind: "title".into(),
            text: "Glow".into(),
            duration: 30,
            size: 0.1,
            x: 0.5,
            y: 0.5,
            ..Title::default()
        };
        t.style.motion = Some(MotionScene {
            design: "composition".into(),
            composition: Some(Composition {
                seed: 90,
                layers: vec![MotionLayer {
                    id: "spark".into(),
                    kind: "flare".into(),
                    size: 0.04,
                    ..Default::default()
                }],
            }),
            ..Default::default()
        });
        t
    }

    // Stand in only for the pipeline compilation. These tests never create
    // a Room, enable a camera, record, or put pixels on an output.
    fn prepare(bus: &Bus, t: &Title) -> Arc<Cue> {
        bus.arm(t, 30, 12);
        assert!(matches!(bus.status(Some(t)), Status::Armed));
        assert!(bus.frame(12, 1., 320, 180).is_none());
        let cue = bus.begin(t, 30, 12).unwrap();
        assert!(bus.frame(12, 1., 320, 180).is_none());
        cue
    }

    #[test]
    fn motion_live_clock_matches_both_outputs_and_expires() {
        let root = tempfile::tempdir().unwrap();
        let journal = Journal::open(root.path()).unwrap();
        let bus = Bus::new(journal.live.clone());
        let t = title();
        assert!(bus.begin(&t, 30, 12).is_none());
        let cue = prepare(&bus, &t);
        bus.finish(cue, Ok(()));
        // A relief worker delivering an obsolete generation cannot consume
        // the start of the newly confirmed cue.
        assert!(bus.frame(11, 8., 320, 180).is_none());
        assert_eq!(bus.frame(12, 10., 320, 180).unwrap().seconds, 0.);
        let early = bus.frame(12, 10.033, 320, 180).unwrap();
        assert_eq!(early.seconds, 1. / 30.);
        let a = bus.frame(12, 10.5, 320, 180).unwrap();
        let b = bus.frame(12, 10.5, 180, 320).unwrap();
        assert_eq!((a.seconds, b.seconds), (0.5, 0.5));
        assert_eq!(a.seed, 90);
        assert!(bus.frame(12, 11., 320, 180).is_none());
        bus.retire(12, 11.);
        assert!(matches!(bus.status(None), Status::Idle));
    }

    #[test]
    fn motion_live_clear_and_revoke_cannot_be_undone_by_delayed_prep() {
        let root = tempfile::tempdir().unwrap();
        let journal = Journal::open(root.path()).unwrap();
        let bus = Bus::new(journal.live.clone());
        let t = title();
        let old = prepare(&bus, &t);
        bus.clear();
        let next = prepare(&bus, &t);
        bus.finish(old, Ok(()));
        assert!(matches!(bus.status(None), Status::Preparing));
        bus.finish(next, Ok(()));
        assert!(bus.frame(12, 8., 320, 180).is_some());
        journal
            .permission("program.take", journal.permission_epoch(), false)
            .unwrap();
        assert!(bus.frame(12, 8.1, 320, 180).is_none());
        journal
            .permission("program.take", journal.permission_epoch(), true)
            .unwrap();
        assert!(bus.frame(12, 8.2, 320, 180).is_none());
        bus.retire(12, 8.2);
        let old = prepare(&bus, &t);
        bus.retire(13, 8.3);
        bus.finish(old, Ok(()));
        assert!(matches!(bus.status(None), Status::Idle));
        bus.arm(&t, 30, 13);
        let mut changed = t.clone();
        changed.text = "New".into();
        assert!(bus.begin(&changed, 30, 13).is_none());
        let cue = prepare(&bus, &t);
        bus.finish(cue, Ok(()));
        bus.clear();
        assert!(bus.frame(12, 9., 320, 180).is_none());
        assert!(matches!(bus.status(None), Status::Idle));
    }
}

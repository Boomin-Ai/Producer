//! Read-only taps. The render loop never waits for a viewer and never starts,
//! stops or retargets a device on behalf of a viewer.
use super::{Frame, RoomProject};
use crate::workspace::{MonitorTarget, Workspace};
use rune::NativeSurface;
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) enum Feed {
    Program(usize),
    Preview(usize),
    Input(String),
}
impl Feed {
    pub fn for_target(target: &MonitorTarget, i: usize) -> Option<Self> {
        match target {
            MonitorTarget::Program => Some(Self::Program(i)),
            MonitorTarget::Preview => Some(Self::Preview(i)),
            MonitorTarget::Source(id) => Some(Self::Input(id.clone())),
            MonitorTarget::Timeline => None, // Owned by the single editing transport.
        }
    }
}
#[derive(Clone)]
pub(crate) struct Tap {
    pub surface: NativeSurface,
    pub input: Option<Arc<Frame>>,
    pub thumbnail_only: bool,
}
/// One producer owns a group of NativeSurface mailboxes. Rune dispatches a
/// whole app poll for *each* wake. Publish all changed pictures first, then
/// notify it once, without holding a frame or routing lock. Studio pairs the
/// completed group with a timeline redraw when transport is already driving it.
pub(crate) struct BatchWake {
    pending: Arc<AtomicBool>,
    wake: rune::Waker,
}
impl BatchWake {
    pub(crate) fn new(wake: rune::Waker) -> Self {
        Self {
            pending: Default::default(),
            wake,
        }
    }
    pub(crate) fn waker(&self) -> rune::Waker {
        let pending = self.pending.clone();
        Arc::new(move || pending.store(true, Ordering::Release))
    }
    pub(crate) fn flush(&self) {
        if self.pending.swap(false, Ordering::AcqRel) {
            (self.wake)();
        }
    }
}

#[derive(Default)]
pub(crate) struct Taps {
    routes: Mutex<Routes>,
    batch: std::sync::OnceLock<BatchWake>,
    has_sources: AtomicBool,
}

#[derive(Clone, Default)]
pub(crate) struct Routes {
    revision: u64,
    pub feeds: BTreeMap<Feed, Tap>,
}

pub(crate) fn source_slot(p: &RoomProject, id: &str) -> Option<usize> {
    match id {
        "camera" => Some(0),
        "screen" => Some(1),
        "movie" => Some(2),
        "take" => Some(3),
        _ => {
            if let Some(i) = crate::model::GUEST_SOURCES
                .iter()
                .position(|key| *key == id)
            {
                return p.guest_video_slots()[i];
            }
            let b = p.inputs.get(id)?;
            (b.kind == "camera" && (4..8).contains(&b.slot)).then_some(b.slot as usize)
        }
    }
}
impl Taps {
    pub fn bind(&self, wake: rune::Waker) -> rune::Waker {
        let signal = self.batch.get_or_init(|| BatchWake::new(wake)).waker();
        for tap in self.routes.lock().unwrap().feeds.values() {
            tap.surface.set_waker(signal.clone());
        }
        signal
    }
    pub fn flush(&self) {
        if let Some(batch) = self.batch.get() {
            batch.flush();
        }
    }
    pub fn configure(&self, ws: &Workspace) {
        self.configure_with_sources(ws, &[]);
    }
    pub fn configure_with_sources(&self, ws: &Workspace, thumbnails: &[String]) {
        let mut wanted = Vec::with_capacity(6);
        for (_, r) in ws.aux_monitors() {
            for &i in r.indices() {
                if let Some(feed) = Feed::for_target(&r.target, i) {
                    wanted.push(feed);
                }
            }
        }
        let monitors = wanted.len();
        for id in thumbnails {
            let feed = Feed::Input(id.clone());
            if !wanted.contains(&feed) { wanted.push(feed); }
        }
        let mut routes = self.routes.lock().unwrap();
        routes.revision = routes.revision.wrapping_add(1);
        let taps = &mut routes.feeds;
        taps.retain(|feed, _| wanted.contains(feed));
        for (index, feed) in wanted.into_iter().enumerate() {
            taps.entry(feed).or_insert_with(|| {
                let surface = NativeSurface::new();
                if let Some(batch) = self.batch.get() {
                    surface.set_waker(batch.waker());
                }
                Tap {
                    surface,
                    input: None,
                    thumbnail_only: false,
                }
            }).thumbnail_only = index >= monitors;
        }
        self.has_sources.store(
            taps.keys().any(|feed| matches!(feed, Feed::Input(_))),
            Ordering::Release,
        );
    }
    /// A rehearsal can preview an input that isn't part of the current shot.
    /// Never make it an active Program layer to supply that preview.
    #[cfg(debug_assertions)]
    pub(crate) fn rehearsal_slots(&self, project: &RoomProject) -> [bool; 8] {
        let mut wanted = [false; 8];
        if let Ok(routes) = self.routes.try_lock() {
            for feed in routes.feeds.keys() {
                if let Feed::Input(id) = feed {
                    if let Some(index) = source_slot(project,id) { wanted[index] = true; }
                }
            }
        }
        wanted
    }
    pub fn sample(&self, project: &RoomProject, frames: &[Option<Arc<Frame>>; 8]) {
        if !self.has_sources.load(Ordering::Acquire) {
            return;
        }
        let Ok(mut routes) = self.routes.try_lock() else {
            return;
        };
        for (feed, tap) in routes.feeds.iter_mut() {
            if let Feed::Input(id) = feed {
                tap.input = source_slot(project, id).and_then(|n| frames[n].clone());
            }
        }
    }
    pub fn surface(&self, feed: &Feed) -> Option<NativeSurface> {
        self.routes.lock().unwrap().feeds.get(feed).map(|v| v.surface.clone())
    }
    /// Only a route change needs new strings, surfaces or tree nodes. Never
    /// hold the routing lock while importing a GPU picture or notifying Rune.
    pub fn read_into(&self, snapshot: &mut Routes) -> bool {
        let Ok(routes) = self.routes.try_lock() else {
            return false;
        };
        if routes.revision != snapshot.revision {
            *snapshot = routes.clone();
        } else if self.has_sources.load(Ordering::Relaxed) {
            for (dst, src) in snapshot.feeds.values_mut().zip(routes.feeds.values()) {
                dst.input.clone_from(&src.input);
            }
        }
        true
    }
    #[cfg(test)]
    pub fn active(&self) -> BTreeMap<Feed, Tap> {
        self.routes.lock().unwrap().feeds.clone()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::CanvasView,
        workspace::{MonitorRoute, PanelId, WorkspaceCommand},
    };
    #[test]
    fn one_poll_per_changed_group_including_late_routes_and_redraws() {
        use rune::native_surface::{ByteFrame, ColorInfo, Format, Matrix, Transfer};
        use std::sync::atomic::AtomicUsize;
        let taps = Taps::default();
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let primary = taps.bind(Arc::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
        }));
        let mut ws = Workspace::default();
        for panel in [PanelId::Monitor2, PanelId::Monitor3] {
            ws.apply_studio(WorkspaceCommand::PlaceCenter { panel, index: None })
                .unwrap();
        }
        taps.configure(&ws);
        let live = taps.surface(&Feed::Program(0)).unwrap();
        let camera = taps.surface(&Feed::Input("camera".into())).unwrap();
        primary();
        for surface in [&live, &camera] {
            let frame = ByteFrame {
                width: 2,
                height: 2,
                format: Format::Nv12Video,
                color: ColorInfo {
                    matrix: Matrix::Bt601,
                    transfer: Transfer::Bt709,
                },
                planes: [vec![16; 4], vec![128; 2]],
            };
            surface.push_bytes(frame, 1).unwrap();
        }
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        taps.flush();
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert!(live.latest().is_some() && camera.latest().is_some());
        taps.flush();
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        camera.set_mirrored(true);
        taps.flush();
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        camera.clear();
        taps.flush();
        assert_eq!(calls.load(Ordering::Relaxed), 3);
        assert!(live.latest().is_some() && camera.latest().is_none());
    }
    #[test]
    fn viewers_share_a_tap_without_sharing_routing() {
        let mut ws = Workspace::default();
        let taps = Taps::default();
        let mut snapshot = Routes::default();
        assert!(!taps.has_sources.load(Ordering::Acquire));
        let a = Feed::Input("camera".into());
        for panel in [PanelId::Monitor2, PanelId::Monitor3] {
            ws.apply_studio(WorkspaceCommand::PlaceCenter { panel, index: None })
                .unwrap();
            ws.apply_studio(WorkspaceCommand::RouteMonitor {
                panel,
                route: MonitorRoute {
                    target: MonitorTarget::Source("camera".into()),
                    view: CanvasView::Both,
                },
            })
            .unwrap();
        }
        taps.configure(&ws);
        assert!(taps.has_sources.load(Ordering::Acquire));
        assert!(taps.read_into(&mut snapshot));
        assert_eq!(snapshot.feeds.len(), 1);
        let first = snapshot.revision;
        {
            let _busy = taps.routes.lock().unwrap();
            assert!(!taps.read_into(&mut snapshot));
        }
        assert!(taps.read_into(&mut snapshot));
        assert_eq!(snapshot.revision, first);
        assert_eq!(taps.active().len(), 1);
        let key = taps.surface(&a).unwrap().key();
        ws.apply_studio(WorkspaceCommand::RouteMonitor {
            panel: PanelId::Monitor3,
            route: MonitorRoute {
                target: MonitorTarget::Program,
                view: CanvasView::Both,
            },
        })
        .unwrap();
        taps.configure(&ws);
        assert!(taps.read_into(&mut snapshot));
        assert_ne!(snapshot.revision, first);
        assert_eq!(snapshot.feeds[&a].surface.key(), key);
        assert_eq!(snapshot.feeds.len(), 3);
        assert_eq!(taps.active().len(), 3);
        assert_eq!(taps.surface(&a).unwrap().key(), key);
        taps.configure(&Workspace::default());
        assert!(taps.active().is_empty());
        assert!(taps.read_into(&mut snapshot));
        assert!(snapshot.feeds.is_empty());
        assert!(!taps.has_sources.load(Ordering::Acquire));
    }
}

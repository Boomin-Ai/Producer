//! Only visible layout pickers request these posters. Work is serial, private to
//! the studio and independent of render ticks, camera capture and program output.
use crate::model::RoomProject;
use crate::model::ProductionDocument;
use producer_native_media::boundary::OutputSize;
use producer_production_contract::Set;
use std::{collections::VecDeque, path::PathBuf, sync::mpsc, time::{Duration, Instant}};

const CAPACITY: usize = 64;

#[derive(PartialEq, Eq)]
struct Key {
    set: String,
    landscape: String,
    max_dimension: u32,
    draft: Option<(Instant, u64)>,
}

struct Entry {
    key: Key,
    last_used: Instant,
    image: Option<rune::Pixels>,
}

#[derive(Default)]
pub(super) struct LayoutPosters {
    pub(super) wake: Option<rune::Waker>,
    source: Option<(PathBuf, ProductionDocument, [OutputSize; 2])>,
    generation: u64,
    images: VecDeque<Entry>,
    pending: Option<mpsc::Receiver<(u64, Entry)>>,
}

impl LayoutPosters {
    pub(super) fn request(&mut self, room: &std::path::Path, project: &RoomProject, set_id: &str, set: &Set, landscape: &str,
        draft: Option<(Instant, u64)>, max_dimension: u32) -> Option<rune::Pixels> {
        let sizes = [project.canvas.landscape, project.canvas.vertical];
        if self.source.as_ref().is_none_or(|(path, doc, canvas)| path != room
            || !std::ptr::eq(&**doc, &*project.production) || *canvas != sizes)
        {
            self.source = Some((room.to_path_buf(), project.production.clone(), sizes));
            self.images.clear();
            self.generation = self.generation.wrapping_add(1);
        }
        let now = Instant::now();
        if let Some(index) = self.images.iter().position(|entry| entry.key.set == set_id
            && entry.key.landscape == landscape && entry.key.draft == draft && entry.key.max_dimension == max_dimension) {
            let mut entry = self.images.remove(index).unwrap();
            entry.last_used = now;
            let image = entry.image.clone();
            self.images.push_back(entry);
            return image;
        }
        if self.pending.is_some() { return None; }
        if self.images.len() == CAPACITY {
            // A large visible grid keeps the posters it already has. Evict when
            // the operator moves to other shots rather than churning every frame.
            if self.images.front()?.last_used.elapsed() < Duration::from_secs(1) { return None; }
            self.images.pop_front();
        }
        let key = Key { set: set_id.into(), landscape: landscape.into(), draft, max_dimension };
        let generation = self.generation;
        let project = project.clone();
        let room = room.to_path_buf();
        let edited = draft.map(|_| set.clone());
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let image = (|| -> anyhow::Result<_> {
                let project = match edited {
                    Some(set) => crate::engine::set_edit_project(&project, &key.set, &set)?,
                    None => project,
                };
                let bitmap = crate::posters::layout_thumbnail(&room, project, &key.set, &key.landscape, key.max_dimension)?;
                let pixels = rune::Pixels::new();
                pixels.set(bitmap.width(), bitmap.height(), bitmap.into_raw());
                Ok(pixels)
            })();
            if let Err(error) = &image {
                eprintln!("Layout thumbnail {} / {}: {error:#}", key.set, key.landscape);
            }
            let entry = Entry { key, last_used: Instant::now(), image: image.ok() };
            if tx.send((generation, entry)).is_ok() {
                if let Some(wake) = wake { wake(); }
            }
        });
        None
    }

    pub(super) fn poll(&mut self) -> bool {
        let Some(worker) = &self.pending else { return false };
        match worker.try_recv() {
            Ok((generation, entry)) => {
                self.pending = None;
                if self.generation == generation { self.images.push_back(entry); }
                true
            }
            Err(mpsc::TryRecvError::Empty) => false,
            Err(mpsc::TryRecvError::Disconnected) => { self.pending = None; true }
        }
    }
}

//! A room-local post player. File reads and FFmpeg decoding run on one worker.
//! Program audio and both renderers sample the same host-clock timeline.
use crate::{model::RoomProject, platform::{self, Frame, Movie}};
use anyhow::{ensure, Result};
use producer_native_media::boundary::{BLOCK_FRAMES, BLOCK_SAMPLES};
use std::{collections::VecDeque, path::Path, sync::{Arc, Mutex}, thread, time::Duration};

#[cfg(test)]
use std::path::PathBuf;

const RATE: f64 = 48_000.;
const LEAD: f64 = 0.22;

#[derive(Default, Clone)]
pub(crate) struct Playback(Arc<Mutex<State>>);

enum File {
    #[cfg(test)]
    Local(Arc<PathBuf>),
    Cached(Arc<tempfile::TempPath>),
}
impl File {
    fn path(&self) -> &Path {
        match self {
            #[cfg(test)]
            File::Local(p) => p.as_path(),
            File::Cached(p) => p.as_ref().as_ref(),
        }
    }
}

struct Post {
    set: String,
    layouts: Vec<String>,
    id: String,
    status: String,
    epoch: Option<f64>,
    duration: f64,
    frames: VecDeque<(f64, Arc<Frame>)>,
    audio: VecDeque<(usize, Box<[f32; BLOCK_SAMPLES]>)>,
}
#[derive(Default)]
struct State {
    generation: u64,
    post: Option<Post>,
    pending: Option<File>,
    running: bool,
}

impl State {
    fn close(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.post = None;
        self.pending = None;
    }
}

pub(crate) struct OnRoomClose(Playback);
impl Drop for OnRoomClose {
    fn drop(&mut self) { self.0.close(); }
}

impl Playback {
    pub(crate) fn on_room_close(&self) -> OnRoomClose { OnRoomClose(self.clone()) }

    pub(crate) fn begin(&self, set: &str, layouts: &[String], id: &str) -> Option<u64> {
        let mut state = self.0.lock().unwrap();
        let close = state.post.as_ref().is_some_and(|p| p.id == id && p.set == set && p.layouts == layouts);
        state.close();
        if close { return None; }
        state.post = Some(Post {
            set: set.into(), layouts: layouts.to_vec(), id: id.into(), status: "Loading post…".into(),
            epoch: None, duration: 0., frames: VecDeque::new(), audio: VecDeque::new(),
        });
        Some(state.generation)
    }

    pub(crate) fn current(&self, token: u64) -> bool {
        let state = self.0.lock().unwrap();
        state.generation == token && state.post.is_some()
    }

    pub(crate) fn close(&self) { self.0.lock().unwrap().close(); }

    pub(crate) fn scope(&self, set: &str, layouts: [&str; 2], enabled: bool) {
        let mut state = self.0.lock().unwrap();
        if state.post.as_ref().is_some_and(|p| p.set != set || !enabled ||
            !layouts.iter().any(|id| p.layouts.iter().any(|l| l.as_str() == *id))) {
            state.close();
        }
    }

    pub(crate) fn selected(&self) -> Option<(String, String)> {
        let state = self.0.lock().unwrap();
        let p = state.post.as_ref()?;
        Some((p.id.clone(), p.status.clone()))
    }

    pub(crate) fn fail(&self, token: u64, message: String) {
        let mut state = self.0.lock().unwrap();
        if state.generation == token {
            if let Some(post) = state.post.as_mut() {
                post.status = message;
                post.epoch = None;
                post.frames.clear();
                post.audio.clear();
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn open(&self, token: u64, path: Arc<PathBuf>) { self.queue(token, File::Local(path)); }

    pub(crate) fn open_cached(&self, token: u64, file: Arc<tempfile::TempPath>) {
        self.queue(token, File::Cached(file));
    }

    fn queue(&self, token: u64, file: File) {
        let mut state = self.0.lock().unwrap();
        if state.generation != token || state.post.is_none() { return; }
        state.pending = Some(file);
        if state.running { return; }
        state.running = true;
        let playback = self.clone();
        drop(state);
        if let Err(err) = thread::Builder::new().name("review-post-decoder".into()).spawn(move || loop {
            let (token, file) = {
                let mut state = playback.0.lock().unwrap();
                let Some(file) = state.pending.take() else { state.running = false; return; };
                (state.generation, file)
            };
            if let Err(err) = playback.decode(token, file.path()) {
                playback.fail(token, format!("Could not play post: {err}"));
            }
        }) {
            self.0.lock().unwrap().running = false;
            self.fail(token, err.to_string());
        }
    }

    fn decode(&self, token: u64, path: &Path) -> Result<()> {
        // TikTok serves ISO base media files. Never hand downloaded playlists or
        // documents containing external references to the general media reader.
        use std::io::Read;
        let file = std::fs::File::open(path)?;
        ensure!(file.metadata()?.len() <= 96 * 1024 * 1024, "post exceeds the playback size limit");
        let mut signature = [0u8; 12];
        (&file).read_exact(&mut signature)?;
        ensure!(&signature[4..8] == b"ftyp", "post is not an MP4 video");
        let mut movie = Movie::open(path)?;
        ensure!(movie.duration <= 60. * 60., "post exceeds the playback duration limit");
        let mut audio = movie.audio();
        let mut next_sample = 0usize;
        let mut picture = 0usize;
        let mut epoch = None;
        loop {
            if !self.current(token) { return Ok(()); }
            let wall = platform::host_time();
            let elapsed = epoch.map_or(0., |start: f64| (wall - start).max(0.));
            if epoch.is_some() && elapsed >= movie.duration {
                let mut state = self.0.lock().unwrap();
                if state.generation == token { state.close(); }
                return Ok(());
            }
            let at = next_sample as f64 / RATE;
            if at >= (elapsed + LEAD).min(movie.duration) {
                if epoch.is_none() {
                    let start = platform::host_time() + 0.025;
                    let mut state = self.0.lock().unwrap();
                    if state.generation != token { return Ok(()); }
                    let post = state.post.as_mut().unwrap();
                    ensure!(!post.frames.is_empty(), "video has no decodable frames");
                    ensure!(audio.is_none() || !post.audio.is_empty(), "audio track could not be decoded");
                    post.duration = movie.duration;
                    post.epoch = Some(start);
                    post.status.clear();
                    epoch = Some(start);
                }
                thread::sleep(Duration::from_millis(4));
                continue;
            }
            // Drop expired work when a slow device misses the decode deadline.
            if elapsed - at > LEAD {
                next_sample = ((elapsed * RATE) as usize / BLOCK_FRAMES) * BLOCK_FRAMES;
                picture = (elapsed * 30.) as usize;
                continue;
            }
            let frame_at = picture as f64 / 30.;
            let frame = if frame_at <= at + 0.00001 && frame_at < movie.duration {
                picture += 1;
                let decoded = movie.frame(frame_at + 0.0000001, token);
                ensure!(decoded.is_some() || picture > 1, "first video frame failed");
                decoded.map(|f| (frame_at, f))
            } else { None };
            let block = audio.as_mut().and_then(|decoder| {
                let mut pcm = Box::new([0.; BLOCK_SAMPLES]);
                (decoder.read(at, token, &mut pcm) > 0).then_some(pcm)
            });
            let mut state = self.0.lock().unwrap();
            if state.generation != token { return Ok(()); }
            let post = state.post.as_mut().unwrap();
            if let Some(frame) = frame { post.frames.push_back(frame); }
            if let Some(pcm) = block { post.audio.push_back((next_sample, pcm)); }
            while post.frames.len() > 12 { post.frames.pop_front(); }
            while post.audio.len() > ((RATE * (LEAD + 0.2)) as usize / BLOCK_FRAMES + 2) {
                post.audio.pop_front();
            }
            next_sample += BLOCK_FRAMES;
        }
    }

    pub(crate) fn frame(&self, at: f64) -> Option<Arc<Frame>> {
        let state = self.0.lock().unwrap();
        let post = state.post.as_ref()?;
        let time = at - post.epoch?;
        if !(0. ..post.duration).contains(&time) { return None; }
        post.frames.iter().rev().find(|(t, _)| *t <= time).map(|(_,f)| f.clone())
    }

    pub(crate) fn mix(&self, at: f64, pcm: &mut [f32; BLOCK_SAMPLES]) {
        let state = self.0.lock().unwrap();
        let Some(post) = &state.post else { return; };
        let Some(start) = post.epoch else { return; };
        let offset = ((at - start) * RATE).round() as i64;
        let end = offset + BLOCK_FRAMES as i64;
        for (sample, block) in &post.audio {
            let from = offset.max(*sample as i64);
            let to = end.min(*sample as i64 + BLOCK_FRAMES as i64);
            if to <= from { continue; }
            let dst = (from - offset) as usize * 2;
            let src = (from - *sample as i64) as usize * 2;
            for (d, s) in pcm[dst..dst + (to - from) as usize * 2].iter_mut().zip(&block[src..]) {
                *d = (*d + s).clamp(-1., 1.);
            }
        }
    }
}

pub(crate) fn placement(project: &RoomProject, layout_id: &str) -> Option<[f32; 4]> {
    use producer_production_contract::{capability::ReviewAction, Orientation};
    let set = project.production.sets.get(&project.scene)?;
    let cap = set.tiktok_review.as_ref()?;
    if !cap.actions.contains(&ReviewAction::PlayPost) { return None; }
    let bounds = cap.layouts.get(layout_id)?;
    let layout = set.layouts.get(layout_id)?;
    let rect = project.canvas.transform(set, layout).rect(bounds.player.unwrap_or(bounds.grid));
    let size = match layout.orientation {
        Orientation::Landscape => project.canvas.landscape,
        Orientation::Vertical => project.canvas.vertical,
    };
    let (w, h) = (size.width as f64, size.height as f64);
    Some([(rect.x/w) as f32, (rect.y/h) as f32, (rect.width/w) as f32, (rect.height/h) as f32])
}

// Keep the underlying grid and its layout intact. The stage is dimmed only inside
// the authored player bounds; preserve the entire post at its native aspect ratio.
pub(crate) fn composite(dst: &mut [u8], w: usize, h: usize, frame: &Frame, bounds: [f32; 4]) {
    let [x, y, width, height] = bounds;
    let (x, y) = (x*w as f32, y*h as f32);
    let (width, height) = (width*w as f32, height*h as f32);
    if width < 1. || height < 1. || frame.width == 0 || frame.height == 0 { return; }
    let scale = (width/frame.width as f32).min(height/frame.height as f32);
    let (vw, vh) = (frame.width as f32*scale, frame.height as f32*scale);
    let (left, top) = (x + (width-vw)*0.5, y + (height-vh)*0.5);
    let (xmin,xmax) = ((x.round() as usize).min(w), ((x+width).round() as usize).min(w));
    let (ymin,ymax) = ((y.round() as usize).min(h), ((y+height).round() as usize).min(h));
    for row in ymin..ymax {
        let cy = row as f32 + 0.5;
        let sy = (((cy-top)/scale) as usize).min(frame.height-1);
        for col in xmin..xmax {
            let cx = col as f32 + 0.5;
            let pixel = (row*w+col)*4;
            if cx >= left && cx < left+vw && cy >= top && cy < top+vh {
                let sx = (((cx-left)/scale) as usize).min(frame.width-1);
                let src = (sy*frame.width+sx)*4;
                dst[pixel..pixel+4].copy_from_slice(&frame.bgra[src..src+4]);
            } else {
                for v in &mut dst[pixel..pixel+3] { *v /= 3; }
            }
        }
    }
}

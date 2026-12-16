//! Cache the unmodified source at the playhead, before crop, scale or grade.
//! A drag changes parameters of the delivery graph, never the color pipeline.
//! Thumbnails belong exclusively to Assets and the track filmstrip.
use super::*;
use std::process::Command;

const MIB: usize = 1024 * 1024;
const LIMIT: usize = 64 * MIB;
const FRAME_LIMIT: usize = 32 * MIB;

#[derive(PartialEq)]
struct Sample {
    path: PathBuf,
    digest: String,
    modified: std::time::SystemTime,
    source: u64,
    fps: u32,
}
struct Held {
    key: Sample,
    bytes: usize,
    file: tempfile::NamedTempFile,
}

#[derive(Default)]
pub(super) struct Renderer {
    samples: VecDeque<Held>,
}

impl Renderer {
    // This map lives for one request. Never evict a layer while collecting
    // the next one, even during a multi-layer dissolve of the same asset.
    pub(super) fn prepare(
        &mut self,
        e: &Edit,
        paths: &Paths,
        at: u64,
        active: &impl Fn() -> bool,
    ) -> Paths {
        let mut map = Paths::new();
        let mut retained = VecDeque::<Held>::new();
        let mut used = 0;
        for c in e.clips.iter().filter(|c| {
            e.visible(c) && c.picture_start() <= at && at < c.end() + render::tail(e, c)
        }) {
            if !active() {
                break;
            }
            let Some(path) = paths.get(&c.asset) else {
                continue;
            };
            let Some(meta) = path
                .symlink_metadata()
                .ok()
                .filter(|m| m.is_file() && path.is_absolute())
            else {
                continue;
            };
            let Ok(modified) = meta.modified() else {
                continue;
            };
            let key = Sample {
                path: path.clone(),
                digest: e.assets[&c.asset].hash.clone(),
                modified,
                source: c.picture_source(at),
                fps: e.fps,
            };
            if let Some(hit) = retained.iter().find(|h| h.key == key) {
                map.insert(c.id.clone(), hit.file.path().to_owned());
                continue;
            }
            let held = self
                .samples
                .iter()
                .position(|h| h.key == key)
                .and_then(|i| self.samples.remove(i))
                .or_else(|| decode(key, active, FRAME_LIMIT.min(LIMIT - used)));
            if let Some(h) = held.filter(|h| h.bytes <= LIMIT - used) {
                used += h.bytes;
                map.insert(c.id.clone(), h.file.path().to_owned());
                retained.push_back(h);
            }
        }
        for h in self.samples.drain(..) {
            if used + h.bytes <= LIMIT && retained.len() < 16 {
                used += h.bytes;
                retained.push_back(h);
            }
        }
        self.samples = retained;
        map
    }
}

// One lossless source frame shared by both orientations. Disable implicit
// pixel conversion. Unsupported formats and oversized samples stay on the
// original decoder, so a cache miss cannot lower fidelity.
fn decode(key: Sample, active: &impl Fn() -> bool, limit: usize) -> Option<Held> {
    if limit == 0 {
        return None;
    }
    let mut cmd = Command::new(ffmpeg());
    cmd.args([
        "-nostdin",
        "-v",
        "error",
        "-copyts",
        "-start_at_zero",
        "-filter_threads",
        "2",
    ]);
    render::input(&mut cmd, &key.path, key.source, key.fps, 1);
    cmd.args(["-map", "0:V:0", "-an", "-sn", "-vf"])
        .arg(format!(
            "{},trim=start_pts={}:end_pts={},setpts=PTS-STARTPTS",
            render::picture_clock(key.fps, render::program_fragment(&key.path)),
            key.source,
            key.source + 1
        ))
        .args([
            "-frames:v",
            "1",
            "-pix_fmt",
            // Restrict the fast path to the exact input format. Matroska
            // preserves range, matrix, primaries and transfer for the graph.
            "+yuv420p",
            "-c:v",
            "rawvideo",
            "-threads",
            "1",
            "-f",
            "matroska",
            "pipe:1",
        ]);
    let bytes = analysis::run(&mut cmd, 8, active, move |p| analysis::bounded(p, limit))?;
    if bytes.len() < 1024 {
        return None;
    }
    let mut file = tempfile::Builder::new().suffix(".mkv").tempfile().ok()?;
    std::io::Write::write_all(file.as_file_mut(), &bytes).ok()?;
    Some(Held {
        key,
        bytes: bytes.len(),
        file,
    })
}

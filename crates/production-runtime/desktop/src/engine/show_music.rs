//! A private Dev rehearsal can point the Program mixer at a room-owned PCM
//! asset. Resolve it once on room open, before starting the render thread.
use super::{RoomProject, Time};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap, fs::OpenOptions, io::Read, os::unix::fs::OpenOptionsExt, path::Path,
    sync::Arc,
};

const RATE: usize = 48_000;
const PER_FRAME: usize = RATE / 30;
const MAX_SAMPLES: usize = 600 * RATE;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    show: String,
    set: String,
    hash: String,
    fps: u32,
    offsets: BTreeMap<String, u32>,
}

pub(crate) struct Backing {
    pub(crate) show: String,
    pub(crate) set: String,
    pub(crate) hash: String,
    pub(crate) offsets: BTreeMap<String, u32>,
    pub(crate) samples: usize,
    pcm: Vec<u8>,
    pub(super) listen: bool,
}

fn bounded(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= limit as u64,
        "Invalid backing file"
    );
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() == meta.len() as usize,
        "Backing file changed during read"
    );
    Ok(bytes)
}

fn pcm_range(bytes: &[u8]) -> Result<std::ops::Range<usize>> {
    let word = |i| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap()) as usize;
    ensure!(
        bytes.len() >= 12
            && &bytes[..4] == b"RIFF"
            && &bytes[8..12] == b"WAVE"
            && word(4) + 8 == bytes.len(),
        "Expected a RIFF WAV"
    );
    let mut start = 12;
    let mut format = false;
    let mut data = None;
    while start < bytes.len() {
        ensure!(start + 8 <= bytes.len(), "Truncated WAV header");
        let len = word(start + 4);
        let range = start + 8..start + 8 + len;
        let chunk = bytes.get(range.clone()).context("Truncated WAV chunk")?;
        match &bytes[start..start + 4] {
            b"fmt " => {
                ensure!(
                    !format
                        && chunk.get(..16)
                            == Some(&[1, 0, 2, 0, 128, 187, 0, 0, 0, 238, 2, 0, 4, 0, 16, 0][..]),
                    "Expected stereo 48 kHz PCM16"
                );
                format = true;
            }
            b"data" => {
                ensure!(
                    data.is_none() && len > 0 && len % 4 == 0 && len / 4 <= MAX_SAMPLES,
                    "Invalid PCM length"
                );
                data = Some(range);
            }
            _ => {}
        }
        start += 8 + len + (len & 1);
    }
    ensure!(format && start == bytes.len(), "Malformed WAV");
    data.context("Missing PCM")
}

impl Backing {
    // Keep the benchmark independent of the user's working room. Reject
    // symlinks and oversized assets before opening the copied manifest.
    pub(super) fn stage_rehearsal(source: &Path, target: &Path) -> Result<()> {
        let path = source.join("show-music.json");
        if !path.try_exists()? {
            return Ok(());
        }
        let data = bounded(&path, 16_384)?;
        let manifest: Manifest = serde_json::from_slice(&data)?;
        let hash = manifest.hash;
        ensure!(
            hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid track digest"
        );
        let dir = source.join("assets");
        ensure!(dir.symlink_metadata()?.is_dir(), "Expected room assets");
        let name = format!("{hash}.wav");
        let bytes = bounded(&dir.join(&name), MAX_SAMPLES * 4 + 1024 * 1024)?;
        ensure!(
            format!("{:x}", Sha256::digest(&bytes)) == hash,
            "Show music digest mismatch"
        );
        std::fs::write(target.join("assets").join(name), bytes)?;
        std::fs::write(target.join("show-music.json"), data)?;
        Ok(())
    }

    pub(super) fn open(root: &Path) -> Result<Option<Arc<Self>>> {
        let path = root.join("show-music.json");
        if !path.try_exists()? {
            return Ok(None);
        }
        let Manifest {
            show,
            set,
            hash,
            fps,
            offsets,
        } = serde_json::from_slice(&bounded(&path, 16_384)?)?;
        ensure!(
            hash.len() == 64
                && hash.bytes().all(|c| c.is_ascii_hexdigit())
                && fps == 30
                && !show.is_empty()
                && !set.is_empty()
                && !offsets.is_empty()
                && offsets.len() <= 256,
            "Invalid show music manifest"
        );
        let dir = root.join("assets");
        ensure!(dir.symlink_metadata()?.is_dir(), "Expected room assets");
        let mut pcm = bounded(
            &dir.join(format!("{hash}.wav")),
            MAX_SAMPLES * 4 + 1024 * 1024,
        )?;
        ensure!(
            format!("{:x}", Sha256::digest(&pcm)) == hash,
            "Show music digest mismatch"
        );
        let range = pcm_range(&pcm)?;
        let samples = range.len() / 4;
        ensure!(
            samples % PER_FRAME == 0
                && offsets
                    .iter()
                    .all(|(id, f)| !id.is_empty() && (*f as usize) < samples / PER_FRAME),
            "Backing must span its frame offsets"
        );
        pcm.copy_within(range, 0);
        pcm.truncate(samples * 4);
        let listen = std::env::var("PRODUCER_DEV_SHOW_LISTEN").as_deref() == Ok("1");
        Ok(Some(Arc::new(Self {
            show,
            set,
            hash,
            offsets,
            samples,
            pcm,
            listen,
        })))
    }

    pub(super) fn frame(&self, project: &RoomProject) -> Option<u32> {
        let (show, segment) = project.playing_segment.as_ref()?;
        if !project.rendering_show || project.scene != self.set || show != &self.show {
            return None;
        }
        self.offsets.get(segment).copied()
    }

    // The audio ring runs ~40 ms behind the wall clock. Back-project from
    // the host sample instead of asking a just-cut transport for a position
    // before its anchor. Negative local positions bridge adjacent cuts only.
    pub(super) fn mix(
        &self,
        start: u32,
        local: i64,
        duration: Time,
        contiguous: bool,
        pcm: &mut [f32],
        mut monitor: Option<&mut [f32]>,
    ) -> bool {
        let first = start as i64 * PER_FRAME as i64 + local;
        let skip = (-first).max(if contiguous { 0 } else { -local }).max(0) as usize;
        let end = ((duration.as_f64() * RATE as f64).round() as i64 - local)
            .min(self.samples as i64 - first)
            .max(0) as usize;
        let n = end.min(pcm.len() / 2);
        if skip >= n {
            return false;
        }
        let from = (first + skip as i64) as usize * 4;
        let raw = &self.pcm[from..from + (n - skip) * 4];
        for (i, word) in raw.chunks_exact(2).enumerate() {
            let sample = i16::from_le_bytes([word[0], word[1]]) as f32 / 32768.;
            let j = 2 * skip + i;
            pcm[j] = (pcm[j] + sample).clamp(-1., 1.);
            if let Some(out) = monitor.as_deref_mut() {
                out[j] = sample;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    fn wave(frames: usize) -> Vec<u8> {
        let count = frames * PER_FRAME;
        let mut bytes = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0".to_vec();
        bytes.extend_from_slice(&[1, 0, 2, 0]);
        bytes.extend_from_slice(&48_000u32.to_le_bytes());
        bytes.extend_from_slice(&192_000u32.to_le_bytes());
        bytes.extend_from_slice(&[4, 0, 16, 0]);
        bytes.extend_from_slice(b"JUNK\x01\0\0\0x\0data");
        bytes.extend_from_slice(&((count * 4) as u32).to_le_bytes());
        for sample in 0..count {
            let x = if sample < PER_FRAME {
                8192i16
            } else {
                16384i16
            };
            bytes.extend_from_slice(&x.to_le_bytes());
            bytes.extend_from_slice(&(-x).to_le_bytes());
        }
        let size = (bytes.len() - 8) as u32;
        bytes[4..8].copy_from_slice(&size.to_le_bytes());
        bytes
    }

    fn prepare(root: &Path, offset: u32) -> Result<std::path::PathBuf> {
        let bytes = wave(2);
        let hash = format!("{:x}", Sha256::digest(&bytes));
        let dir = root.join("assets");
        fs::create_dir_all(&dir)?;
        let file = dir.join(format!("{hash}.wav"));
        fs::write(&file, bytes)?;
        let spec = serde_json::json!({"show":"example","set":"set","hash":hash,
            "fps":30,"offsets":{"a":0,"b":offset}});
        fs::write(root.join("show-music.json"), serde_json::to_vec(&spec)?)?;
        Ok(file)
    }

    #[test]
    fn show_music_requires_regular_hashed_pcm_and_valid_offsets() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        assert!(Backing::open(root)?.is_none());
        prepare(root, 2)?;
        assert!(Backing::open(root).is_err());
        let file = prepare(root, 1)?;
        assert_eq!(Backing::open(root)?.unwrap().samples, 3200);
        fs::write(&file, wave(3))?;
        assert!(Backing::open(root).is_err());
        fs::rename(&file, root.join("other"))?;
        fs::write(root.join("other"), wave(2))?;
        symlink(root.join("other"), file)?;
        assert!(Backing::open(root).is_err());
        let mut data = wave(2);
        data[22] = 1;
        assert!(pcm_range(&data).is_err());
        data[22] = 2;
        assert!(pcm_range(&data[..data.len() - 1]).is_err());
        Ok(())
    }

    #[test]
    fn show_music_bridges_a_cut_but_never_leaks_before_a_manual_start() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        prepare(tmp.path(), 1)?;
        let track = Backing::open(tmp.path())?.unwrap();
        let duration = Time::new(1, 30)?;
        let mut pcm = [0.75; 4];
        let mut listen = [0.; 4];
        assert!(track.mix(1, -1, duration, true, &mut pcm, Some(&mut listen)));
        assert_eq!(listen, [0.25, -0.25, 0.5, -0.5]);
        assert_eq!(pcm, [1., 0.5, 1., 0.25]);
        pcm.fill(0.);
        assert!(track.mix(1, -1, duration, false, &mut pcm, None));
        assert_eq!(pcm, [0., 0., 0.5, -0.5]);
        assert!(!track.mix(1, 1600, duration, false, &mut pcm, None));
        assert!(!track.mix(0, -500, duration, false, &mut pcm, None));
        pcm.fill(0.);
        assert!(track.mix(0, 1599, duration, false, &mut pcm, None));
        assert_eq!(pcm, [0.25, -0.25, 0., 0.]);
        Ok(())
    }
}

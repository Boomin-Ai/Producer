//! Optional, local-only editing proxies. Original files remain authoritative
//! for output, package collection, and every exact render.
use super::{bounded, run_with_priority, Asset};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    process::Command,
};

const MIB: u64 = 1024 * 1024;
const RESERVE: u64 = 2 * 1024 * MIB;
const STUDIO_BYTES: u64 = if cfg!(windows) { 3072 } else { 768 } * MIB;
const FILE_BYTES: u64 = if cfg!(windows) { 1024 } else { 256 } * MIB;
const SMALL_FILE: &str = "preview-v1.mp4";
pub(in crate::nle) const INTRA_FILE: &str = "preview-i2.mp4";
pub(in crate::nle) const HD_FILE: &str = "preview-hd-i2.mp4";
const MONITOR_FILE: &str = "monitor-v1.wav";
const MONITOR_BYTES: u64 = 128 * MIB;
const MONITOR_STUDIO_BYTES: u64 = 256 * MIB;
const WAV_HEADER: u64 = 44;
const PCM_FRAME: u64 = 4;
const RATE: u64 = 48_000;

#[cfg(unix)]
pub(in crate::nle) fn free(dir: &Path) -> Option<u64> {
    use std::{ffi::CString, mem::MaybeUninit, os::unix::ffi::OsStrExt};
    let path = CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut info = MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: path is NUL terminated. statvfs initializes the whole result on success.
    let info = unsafe {
        if libc::statvfs(path.as_ptr(), info.as_mut_ptr()) != 0 {
            return None;
        }
        info.assume_init()
    };
    Some((info.f_bavail as u64).saturating_mul(info.f_frsize as u64))
}
#[cfg(windows)]
pub(in crate::nle) fn free(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(
            path: *const u16,
            available: *mut u64,
            total: *mut u64,
            free: *mut u64,
        ) -> i32;
    }
    let path: Vec<_> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut bytes = 0;
    // SAFETY: path and output pointer stay valid for this synchronous call.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut bytes,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(bytes)
}

fn estimate(asset: &Asset, fps: u32) -> Option<u64> {
    if !asset.video
        || asset.width.max(asset.height) < if cfg!(windows) {1920} else {3000}
        || asset.width.min(asset.height) < 2
        || !(1..=120).contains(&fps)
        || asset.frames == 0
    {
        return None;
    }
    // Include a full VBV burst, MP4 overhead, and rounding to whole seconds.
    let seconds = asset.frames.div_ceil(u64::from(fps));
    let need = seconds.checked_mul(255_000)?.checked_add(2 * MIB)?;
    (need <= 256 * MIB).then_some(need)
}

// Intra-only sizes depend on motion and picture complexity. This is an
// admission estimate, not a quota. A second hard limit checks actual bytes
// during encoding and before publication. Long sources retain the small tier.
fn intra_estimate(asset: &Asset, fps: u32, hd: bool) -> Option<u64> {
    estimate(asset, fps)?;
    // A four-minute 2K HEVC take can require 800 MiB for indexed HD.
    // Keep longer recordings on the bounded compact path.
    if asset.frames > u64::from(fps)*300 { return None; }
    let per_frame = if hd { 112 * 1024 } else { 36 * 1024 };
    let bytes = asset.frames.checked_mul(per_frame)?.checked_add(2 * MIB)?;
    (bytes <= FILE_BYTES).then_some(bytes)
}

fn monitor_size(asset: &Asset, fps: u32) -> Option<u64> {
    if !asset.audio || (!cfg!(windows) && asset.width.max(asset.height) < 3840) {
        return None;
    }
    estimate(asset, fps)?;
    let samples = asset.frames.checked_mul(RATE)?.div_ceil(u64::from(fps));
    let bytes = samples.checked_mul(PCM_FRAME)?.checked_add(WAV_HEADER)?;
    (bytes <= MONITOR_BYTES).then_some(bytes)
}

// The bitexact PCM mux below emits a canonical RIFF header with no metadata.
// Reject a truncated file, other codec, channel layout or source duration.
fn complete_monitor(path: &Path, need: u64) -> Option<()> {
    use std::io::Read;
    let mut file = File::open(path).ok()?;
    if file.metadata().ok()?.len() != need {
        return None;
    }
    let mut header = [0; WAV_HEADER as usize];
    file.read_exact(&mut header).ok()?;
    let int = |i: usize| u32::from_le_bytes(header[i..i + 4].try_into().unwrap()) as u64;
    (&header[..4] == b"RIFF"
        && int(4) == need - 8
        && &header[8..16] == b"WAVEfmt "
        && int(16) == 16
        && header[20..24] == [1, 0, 2, 0]
        && int(24) == RATE
        && int(28) == RATE * PCM_FRAME
        && header[32..36] == [4, 0, 16, 0]
        && &header[36..40] == b"data"
        && int(40) == need - WAV_HEADER)
        .then_some(())
}

fn used(root: &Path, name: &str) -> Option<u64> {
    let mut bytes = 0u64;
    for d in fs::read_dir(root).ok()? {
        let entry = d.ok()?;
        if !entry.file_type().ok()?.is_dir() {
            continue;
        }
        match entry.path().join(name).symlink_metadata() {
            Ok(meta) if meta.is_file() => bytes = bytes.saturating_add(meta.len()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => return None,
        }
    }
    Some(bytes)
}

fn fits(space: u64, occupied: u64, need: u64, budget: u64) -> bool {
    need <= space.saturating_sub(RESERVE) && need <= budget.saturating_sub(occupied)
}

// The bundled muxer emits a small, nonfragmented MP4. Skip the payload
// when checking the cache so no large reads precede a warm preview.
pub(in crate::nle) fn complete(path: &Path) -> Option<()> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    let mut offset = 0;
    let mut media = false;
    for _ in 0..16 {
        file.seek(SeekFrom::Start(offset)).ok()?;
        let mut data = [0; 8];
        file.read_exact(&mut data).ok()?;
        let size = u32::from_be_bytes(data[..4].try_into().ok()?) as u64;
        if size < 8 || offset + size > length || (offset == 0 && &data[4..] != b"ftyp") {
            return None;
        }
        offset += size;
        match &data[4..] {
            b"mdat" => media = size > 8,
            b"moov" => return (media && size > 8 && offset == length).then_some(()),
            _ => (),
        }
    }
    None
}

// Directories are keyed by the source digest and edit rate by Session.
// Publish only complete outputs. No eviction while a player may be reading.
pub(in crate::nle) fn obtain(
    ffmpeg: &Path,
    source: &Path,
    cache: &Path,
    asset: &Asset,
    fps: u32,
    active: &impl Fn() -> bool,
) -> Option<PathBuf> {
    prepare(
        ffmpeg,
        source,
        cache,
        asset,
        fps,
        active,
        Derivative::Intra(false),
    )
    .or_else(|| prepare(ffmpeg, source, cache, asset, fps, active, Derivative::Small))
}

pub(in crate::nle) fn obtain_hd(
    ffmpeg: &Path,
    source: &Path,
    cache: &Path,
    asset: &Asset,
    fps: u32,
    active: &impl Fn() -> bool,
) -> Option<PathBuf> {
    prepare(
        ffmpeg,
        source,
        cache,
        asset,
        fps,
        active,
        Derivative::Intra(true),
    )
}

pub(in crate::nle) fn monitor(
    ffmpeg: &Path,
    source: &Path,
    cache: &Path,
    asset: &Asset,
    fps: u32,
    active: &impl Fn() -> bool,
) -> Option<PathBuf> {
    prepare(
        ffmpeg,
        source,
        cache,
        asset,
        fps,
        active,
        Derivative::Monitor,
    )
}

#[derive(Clone, Copy)]
enum Derivative {
    Small,
    Intra(bool),
    Monitor,
}

// Surface existing copies immediately on the indexing lane. The low-priority
// transcode lane can take minutes to reach the last file in a batch.
pub(in crate::nle) fn cached_video(
    source: &Path,
    cache: &Path,
    asset: &Asset,
    fps: u32,
    hd: bool,
) -> Option<PathBuf> {
    if crate::nle::storage::still_codec(source).is_some() {
        return None;
    }
    estimate(asset, fps)?;
    let names = if hd {
        &[HD_FILE][..]
    } else {
        &[INTRA_FILE, SMALL_FILE][..]
    };
    for name in names {
        let file = cache.join(name);
        if reusable(source, cache, asset, fps, &file, FILE_BYTES) && complete(&file).is_some() {
            return Some(file);
        }
    }
    None
}

fn reusable(source: &Path, cache: &Path, asset: &Asset, fps: u32, file: &Path, limit: u64) -> bool {
    if file == source
        || !source.is_absolute()
        || !cache.is_absolute()
        || !cache.symlink_metadata().is_ok_and(|m| m.is_dir())
        || !cache
            .parent()
            .is_some_and(|d| d.symlink_metadata().is_ok_and(|m| m.is_dir()))
    {
        return false;
    }
    let Ok(meta) = file.symlink_metadata() else {
        return false;
    };
    if !meta.is_file() || meta.len() > limit {
        return false;
    }
    match source.symlink_metadata() {
        Ok(before) => {
            before.is_file()
                && matches!(
                    (meta.modified(), before.modified()), (Ok(copy), Ok(original)) if copy >= original
                )
        }
        // A disconnected card can still play already-verified digest-scoped
        // copies for private motion and still previews. Never use for delivery.
        Err(err) => {
            err.kind() == std::io::ErrorKind::NotFound
                && asset.hash.len() == 64
                && cache.file_name().and_then(|x| x.to_str())
                    == Some(&format!("{}-{fps}", asset.hash))
        }
    }
}

fn prepare(
    ffmpeg: &Path,
    source: &Path,
    cache: &Path,
    asset: &Asset,
    fps: u32,
    active: &impl Fn() -> bool,
    kind: Derivative,
) -> Option<PathBuf> {
    if crate::nle::storage::still_codec(source).is_some() {
        return None;
    }
    let (name, lock_name, need, budget, max_file) = match kind {
        Derivative::Intra(hd) => (
            if hd { HD_FILE } else { INTRA_FILE },
            "proxy.lock",
            intra_estimate(asset, fps, hd)?,
            STUDIO_BYTES,
            FILE_BYTES,
        ),
        Derivative::Small => (
            SMALL_FILE,
            "proxy.lock",
            estimate(asset, fps)?,
            STUDIO_BYTES,
            FILE_BYTES,
        ),
        Derivative::Monitor => (
            MONITOR_FILE,
            "monitor.lock",
            monitor_size(asset, fps)?,
            MONITOR_STUDIO_BYTES,
            MONITOR_BYTES,
        ),
    };
    let validate = |path: &Path| match kind {
        Derivative::Small | Derivative::Intra(_) => complete(path),
        Derivative::Monitor => complete_monitor(path, need),
    };
    if !active()
        || !cache.is_absolute()
        || !source.is_absolute()
        || !cache.symlink_metadata().ok()?.is_dir()
    {
        return None;
    }
    let root = cache.parent()?;
    if !root.symlink_metadata().ok()?.is_dir() {
        return None;
    }
    let dest = cache.join(name);
    if dest == source {
        return None;
    }
    if dest.symlink_metadata().is_ok() {
        if !reusable(source, cache, asset, fps, &dest, max_file) {
            return None;
        }
        validate(&dest)?;
        return Some(dest);
    }
    let before = source.symlink_metadata().ok()?;
    if !before.is_file() {
        return None;
    }
    // Avoid duplicate work or overspending the cache budget if another
    // instance of Studio opens this same document.
    let lock_path = root.join(lock_name);
    let mut options = File::options();
    options.read(true).write(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let lock = options.open(lock_path).ok()?;
    lock.try_lock().ok()?;
    let occupied = match kind {
        Derivative::Monitor => used(root, MONITOR_FILE)?,
        // Legacy compact and both all-I versions share the same bound.
        _ => used(root, SMALL_FILE)?
            .saturating_add(used(root, INTRA_FILE)?)
            .saturating_add(used(root, HD_FILE)?),
    };
    if !active() || !fits(free(root)?, occupied, need, budget) {
        return None;
    }
    let stage = tempfile::tempdir_in(cache).ok()?;
    let file = stage.path().join(name);
    let available = (budget - occupied).min(free(root)?.saturating_sub(RESERVE));
    // Decode a camera only once when both private copies fit. Independent
    // outputs still receive separate scales from the full source and keep
    // separate validation. Never transcode the HD copy from compact pixels.
    let pair = matches!(kind, Derivative::Intra(false))
        && !cache.join(HD_FILE).exists()
        && intra_estimate(asset, fps, true).is_some_and(|hd| need + hd <= available);
    let companion = stage.path().join(HD_FILE);
    let mut cmd = Command::new(ffmpeg);
    if matches!(kind, Derivative::Monitor) {
        // WAV starts at zero, so materialize any leading silence from the
        // source timebase before discarding packet timestamps. Pad a short
        // audio stream and stop exactly at the editorial asset's last sample.
        let samples = (need - WAV_HEADER) / PCM_FRAME;
        cmd.args(["-nostdin", "-v", "error", "-copyts", "-start_at_zero",
            "-protocol_whitelist", "file,pipe", "-threads", "1", "-filter_threads",
            "1", "-vn", "-sn", "-dn", "-i"])
            .arg(source)
            .args(["-map", "0:a:0", "-map_metadata", "-1", "-af"])
            .arg(format!("aresample={RATE}:first_pts=0:async=1,aformat=sample_fmts=fltp:channel_layouts=stereo,apad=whole_len={samples},atrim=end_sample={samples}"))
            .args(["-bitexact", "-ar", "48000", "-ac", "2", "-c:a", "pcm_s16le", "-f", "wav", "-n"])
            .arg(&file);
    } else {
        cmd.args([
            "-nostdin",
            "-v",
            "error",
            "-n",
            "-protocol_whitelist",
            "file,pipe",
            "-threads",
            "2",
            "-filter_threads",
            "1",
            "-i",
        ])
        .arg(source);
        let clock =
            crate::nle::render::picture_clock(fps, crate::nle::render::program_fragment(source));
        let mut output = |path: &Path, hd| {
            let edge = if hd { 1920 } else { 960 };
            cmd.args(["-map", "0:V:0", "-map_metadata", "-1", "-an", "-sn", "-dn", "-vf"])
                .arg(format!("{clock},scale={edge}:{edge}:force_original_aspect_ratio=decrease:force_divisible_by=2:flags=bicubic,setsar=1,tpad=stop_mode=clone:stop_duration=1,trim=end_frame={}", asset.frames))
                .args(["-threads", "2", "-pix_fmt", "yuv420p", "-bf", "0"]);
            if matches!(kind, Derivative::Intra(_)) {
                cmd.args(["-c:v", "mpeg4", "-g", "1", "-q:v", "7"]);
            } else {
                let gop = fps.div_ceil(4).clamp(1, 10).to_string();
                cmd.args([
                    "-c:v",
                    "libx264",
                    "-preset",
                    "veryfast",
                    "-crf",
                    "21",
                    "-maxrate",
                    "1900k",
                    "-bufsize",
                    "3800k",
                    "-g",
                    &gop,
                    "-sc_threshold",
                    "0",
                ]);
            }
            cmd.arg(path);
        };
        output(&file, matches!(kind, Derivative::Intra(true)));
        if pair {
            output(&companion, true);
        }
    }
    let current = || {
        let a = file.metadata().map_or(0, |m| m.len());
        let b = if pair {
            companion.metadata().map_or(0, |m| m.len())
        } else {
            0
        };
        active()
            && free(root).is_some_and(|n| n > RESERVE)
            && a <= max_file
            && b <= max_file
            && a + b <= available
    };
    run_with_priority(&mut cmd, 600, &current, |pipe| bounded(pipe, 0), true)?;
    let after = source.symlink_metadata().ok()?;
    if !current()
        || !after.is_file()
        || after.len() != before.len()
        || before.modified().ok()? != after.modified().ok()?
        || file.metadata().ok()?.len() == 0
    {
        return None;
    }
    validate(&file)?;
    // Hard-link only the newly encoded staging file. Never replace an
    // existing name or link to the source.
    fs::hard_link(file, &dest).ok()?;
    if pair && complete(&companion).is_some() && active() {
        let _ = fs::hard_link(companion, cache.join(HD_FILE));
    }
    Some(dest)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn budget_excludes_small_sources_overlong_takes_and_low_space() {
        let mut a = Asset {
            video: true,
            frames: 300,
            width: 1920,
            height: 1080,
            ..Asset::default()
        };
        assert_eq!(estimate(&a, 30).is_some(), cfg!(windows));
        std::mem::swap(&mut a.width, &mut a.height);
        assert_eq!(estimate(&a, 30).is_some(), cfg!(windows));
        a.height = 1280;
        assert_eq!(estimate(&a, 30), None);
        a.width = 2160;
        a.height = 3840;
        assert!(intra_estimate(&a, 30, true) > intra_estimate(&a, 30, false));
        let need = estimate(&a, 30).unwrap();
        assert!(fits(
            RESERVE + need,
            STUDIO_BYTES - need,
            need,
            STUDIO_BYTES
        ));
        assert!(!fits(RESERVE + need - 1, 0, need, STUDIO_BYTES));
        assert!(!fits(
            RESERVE + need,
            STUDIO_BYTES - need + 1,
            need,
            STUDIO_BYTES
        ));
        a.frames = 30 * 3600;
        assert_eq!(estimate(&a, 30), None);
    }

    #[cfg(windows)]
    #[test]
    fn windows_dci_2k_camera_fits_indexed_preview_budget() {
        let a=Asset{video:true,audio:true,width:2048,height:1080,frames:7416,..Default::default()};
        assert!(intra_estimate(&a,30,true).unwrap()+intra_estimate(&a,30,false).unwrap()<STUDIO_BYTES);
        assert!(monitor_size(&a,30).is_some());
    }

    #[test]
    fn monitor_caches_eligible_video_with_sound_within_its_own_budget() {
        let mut asset = Asset {
            video: true,
            frames: 300,
            width: 2160,
            height: 3840,
            ..Asset::default()
        };
        assert_eq!(monitor_size(&asset, 30), None);
        asset.audio = true;
        let bytes = monitor_size(&asset, 30).unwrap();
        assert_eq!(bytes, WAV_HEADER + 10 * RATE * PCM_FRAME);
        assert!(!fits(
            RESERVE + bytes,
            MONITOR_STUDIO_BYTES - bytes + 1,
            bytes,
            MONITOR_STUDIO_BYTES
        ));
        asset.height = 3200;
        assert_eq!(monitor_size(&asset, 30).is_some(), cfg!(windows));
        asset.height = 3840;
        asset.frames = 30 * 720;
        assert!(estimate(&asset, 30).is_some());
        assert!(intra_estimate(&asset, 30, false).is_none());
        assert!(intra_estimate(&asset, 30, true).is_none());
        assert_eq!(monitor_size(&asset, 30), None);
    }

    #[test]
    #[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG and 2 GiB free"]
    fn monitor_cache_preserves_delayed_track_and_rejects_damage() -> anyhow::Result<()> {
        use super::super::super::storage;
        let tmp = tempfile::tempdir()?;
        let original = tmp.path().join("offset.mov");
        let ffmpeg = PathBuf::from(std::env::var_os("LIVE_TEST_FFMPEG").unwrap());
        let ok = Command::new(&ffmpeg)
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=black:s=3840x2160:r=30:d=0.4",
                "-itsoffset",
                "0.125",
                "-f",
                "lavfi",
                "-i",
                "aevalsrc=0.25|0.25:s=48000:d=0.125",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-threads",
                "2",
                "-c:a",
                "pcm_s16le",
            ])
            .arg(&original)
            .status()?;
        assert!(ok.success());
        let asset = storage::probe(&ffmpeg, &original, 30)?;
        assert_eq!(asset.frames, 12);
        let cache = tmp.path().join(format!("{}-30", asset.hash));
        fs::create_dir(&cache)?;
        assert!(monitor(&ffmpeg, &original, &cache, &asset, 30, &|| false).is_none());
        let output = monitor(&ffmpeg, &original, &cache, &asset, 30, &|| true).unwrap();
        let bytes = fs::read(&output)?;
        assert_eq!(bytes.len(), 44 + 19_200 * 4);
        for (i, frame) in bytes[44..].chunks_exact(4).enumerate() {
            let level = if (6000..12000).contains(&i) {
                8192i16
            } else {
                0i16
            };
            assert_eq!(&frame[..2], &level.to_le_bytes(), "left sample {i}");
            assert_eq!(&frame[2..], &level.to_le_bytes(), "right sample {i}");
        }
        assert_eq!(
            monitor(&original, &original, &cache, &asset, 30, &|| true),
            Some(output.clone())
        );
        File::options()
            .write(true)
            .open(&output)?
            .set_len(bytes.len() as u64 - 1)?;
        assert!(monitor(&original, &original, &cache, &asset, 30, &|| true).is_none());
        assert_eq!(storage::probe(&ffmpeg, &original, 30)?, asset);
        Ok(())
    }

    #[test]
    #[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG and 2 GiB free"]
    fn creates_private_rotated_video_proxy_once_and_never_changes_original() -> anyhow::Result<()> {
        use super::super::super::storage;
        let tmp = tempfile::tempdir()?;
        let original = tmp.path().join("source.mp4");
        let ffmpeg = PathBuf::from(std::env::var_os("LIVE_TEST_FFMPEG").unwrap());
        let ok = Command::new(&ffmpeg)
            .args([
                "-v",
                "error",
                "-nostdin",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=2160x3840:r=24",
                "-f",
                "lavfi",
                "-i",
                "sine=f=440:r=48000",
                "-t",
                "0.5",
                "-threads",
                "2",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-c:a",
                "aac",
            ])
            .arg(&original)
            .status()?;
        assert!(ok.success());
        let asset = storage::probe(&ffmpeg, &original, 30)?;
        let cache = tmp.path().join(format!("{}-30", asset.hash));
        fs::create_dir(&cache)?;
        assert!(obtain(&ffmpeg, &original, &cache, &asset, 30, &|| false).is_none());
        let output = obtain(&ffmpeg, &original, &cache, &asset, 30, &|| true).unwrap();
        assert_eq!(output.file_name().unwrap(), INTRA_FILE);
        assert!(cache.join(HD_FILE).is_file(), "paired cache generation");
        let hd = obtain_hd(&ffmpeg, &original, &cache, &asset, 30, &|| true).unwrap();
        let high = storage::probe(&ffmpeg, &hd, 30)?;
        assert_eq!(
            (high.width, high.height, high.frames, high.audio),
            (1080, 1920, asset.frames, false)
        );
        let proxy = storage::probe(&ffmpeg, &output, 30)?;
        assert_eq!(
            (proxy.width, proxy.height, proxy.frames, proxy.audio),
            (540, 960, asset.frames, false)
        );
        assert_eq!(
            obtain(&original, &original, &cache, &asset, 30, &|| true),
            Some(output.clone())
        );
        let offline = tmp.path().join("disconnected.mp4");
        assert_eq!(cached_video(&offline, &cache, &asset, 30, true), Some(hd));
        assert_eq!(
            cached_video(&offline, &cache, &asset, 30, false),
            Some(output.clone())
        );
        assert!(cached_video(&offline, &cache, &asset, 24, false).is_none());
        let size = output.metadata()?.len();
        File::options()
            .write(true)
            .open(&output)?
            .set_len(size - 1)?;
        assert!(obtain(&original, &original, &cache, &asset, 30, &|| true).is_none());
        assert_eq!(storage::probe(&ffmpeg, &original, 30)?, asset);
        Ok(())
    }
}

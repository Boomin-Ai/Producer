//! Private, machine-local edit and source locations. Collected edits never
//! deserialize this envelope, and the assistant only receives editorial data.
use super::project;
use anyhow::{ensure, Context, Result};
use producer_production_contract::{
    editorial::{Asset, Edit, VERSION},
    ingress, DOCUMENT_BYTES,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
};

type Paths = BTreeMap<String, PathBuf>;
const MAX_SAVE: usize = DOCUMENT_BYTES + 4 * 1024 * 1024;
const MAX_REPORT: u64 = 512 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Local<T, P> {
    version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    project: Option<project::Meta>,
    edit: T,
    paths: P,
}

fn regular_file(path: &Path) -> Result<File> {
    ensure!(path.symlink_metadata()?.is_file(), "Choose a regular file");
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    ensure!(file.metadata()?.is_file(), "Choose a regular file");
    Ok(file)
}

fn local_path(path: &Path) -> Result<()> {
    let text = path.to_str().context("Invalid media path")?;
    ensure!(
        path.is_absolute()
            && path.file_name().is_some()
            && !path.components().any(|c| matches!(c, Component::ParentDir))
            && !text.starts_with("//")
            && !text.starts_with(r"\\")
            && !text.chars().any(char::is_control),
        "Expected a local, absolute media path"
    );
    match path.symlink_metadata() {
        Ok(meta) => ensure!(meta.is_file(), "Media source must be a regular file"),
        // Keep the location of disconnected media so it can be relinked.
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
    }
    Ok(())
}

pub fn save(root: &Path, edit: &Edit, paths: &Paths) -> Result<()> {
    save_project(root, edit, paths, None)
}
pub(super) fn save_project(
    root: &Path,
    edit: &Edit,
    paths: &Paths,
    project: Option<project::Meta>,
) -> Result<()> {
    if let Some(p) = &project {
        p.validate(edit)?;
    }
    let migrating = project.is_some();
    ensure!(!root.as_os_str().is_empty(), "No studio directory selected");
    edit.validate().map_err(anyhow::Error::msg)?;
    let mut linked = BTreeMap::new();
    for id in edit.assets.keys() {
        if let Some(path) = paths.get(id) {
            local_path(path)?;
            linked.insert(id, path);
        }
    }
    let bytes = serde_json::to_vec(&Local {
        version: if project.is_some() {
            project::VERSION
        } else {
            VERSION
        }
        .into(),
        project,
        edit,
        paths: linked,
    })?;
    ingress::check_envelope(&bytes, MAX_SAVE)?;
    let dir = root.join("Editorial");
    fs::create_dir_all(&dir)?;
    ensure!(dir.symlink_metadata()?.is_dir(), "Invalid edit directory");
    let path = dir.join("current.json");
    if let Ok(meta) = path.symlink_metadata() {
        ensure!(meta.is_file(), "Invalid autosave file");
    }
    if migrating && path.try_exists()? && !dir.join("previous.json").try_exists()? {
        let _ = load_project(root)?;
        fs::hard_link(&path, dir.join("previous.json"))?;
    }
    let mut temp = tempfile::NamedTempFile::new_in(&dir)?;
    temp.write_all(&bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path)
        .context("Could not replace the timeline autosave")?;
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    Ok(())
}

pub fn load(root: &Path) -> Result<Option<(Edit, Paths)>> {
    Ok(load_project(root)?.map(|(e, p, _)| (e, p)))
}
pub(super) fn load_project(root: &Path) -> Result<Option<project::Loaded>> {
    if root.as_os_str().is_empty() {
        return Ok(None);
    }
    let dir = root.join("Editorial");
    match dir.symlink_metadata() {
        Ok(meta) => ensure!(meta.is_dir(), "Invalid edit directory"),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    let path = dir.join("current.json");
    if path
        .symlink_metadata()
        .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
    {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    regular_file(&path)?
        .take(MAX_SAVE as u64 + 1)
        .read_to_end(&mut bytes)?;
    ingress::check_envelope(&bytes, MAX_SAVE)?;
    let Local {
        project,
        version,
        edit,
        paths,
    }: Local<Edit, Paths> = serde_json::from_slice(&bytes)?;
    ensure!(
        version
            == if project.is_some() {
                project::VERSION
            } else {
                VERSION
            },
        "This timeline requires a different version of Producer"
    );
    edit.validate().map_err(anyhow::Error::msg)?;
    for (id, path) in &paths {
        ensure!(edit.assets.contains_key(id), "Unknown media ID in autosave");
        local_path(path)?;
    }
    if let Some(p) = &project {
        p.validate(&edit)?;
    }
    Ok(Some((edit, paths, project)))
}

// Portable projects store media by SHA-256 with no file extension. Sniff
// the image header there too. Force a single-file demuxer even for broken
// images named e.g. "frame-%04d.png" so adjacent files are never opened.
pub(super) fn still_codec(path: &Path) -> Option<&'static str> {
    if let Some(ext) = path.extension().and_then(|v| v.to_str()) {
        if ext.eq_ignore_ascii_case("png") {
            return Some("png");
        }
        if ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg") {
            return Some("mjpeg");
        }
        // Don't add any disk I/O to ordinary video and proxy seeks.
        return None;
    }
    let mut head = [0; 8];
    regular_file(path).ok()?.read_exact(&mut head).ok()?;
    if head == *b"\x89PNG\r\n\x1a\n" {
        Some("png")
    } else if head.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("mjpeg")
    } else {
        None
    }
}

pub(super) fn still_input(cmd: &mut Command, source: &Path, fps: u32) -> bool {
    let Some(codec) = still_codec(source) else {
        return false;
    };
    cmd.args([
        "-f",
        "image2pipe",
        "-framerate",
        &fps.to_string(),
        "-c:v",
        codec,
        "-max_pixels",
        "67108864",
        "-i",
    ])
    .arg(source);
    true
}

// FFmpeg's uppercase V excludes album artwork and attached thumbnails.
// Still files need one successful decode. Video/audio need only metadata.
fn report(ffmpeg: &Path, source: &Path, fps: u32) -> Result<(String, bool)> {
    let mut cmd = Command::new(ffmpeg);
    cmd.args([
        "-nostdin",
        "-hide_banner",
        "-nostats",
        "-protocol_whitelist",
        "file",
    ]);
    let still = still_input(&mut cmd, source, fps);
    if still {
        cmd.args(["-xerror", "-frames:v", "1"]);
    } else {
        cmd.arg("-i").arg(source).args(["-c", "copy", "-t", "0"]);
    }
    let mut child = cmd
        .args([
            "-map",
            "0:V:0?",
            "-map",
            "0:a:0?",
            "-map_metadata",
            "-1",
            "-f",
            "null",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("Could not start the bundled media reader")?;
    let mut bytes = Vec::new();
    let read = child
        .stderr
        .take()
        .unwrap()
        .take(MAX_REPORT + 1)
        .read_to_end(&mut bytes);
    if read.is_err() || bytes.len() as u64 > MAX_REPORT {
        let _ = child.kill();
    }
    let status = child.wait()?;
    read?;
    ensure!(
        bytes.len() as u64 <= MAX_REPORT,
        "Media metadata exceeds the import limit"
    );
    ensure!(
        status.success(),
        "Could not read this image, audio or video file"
    );
    Ok((String::from_utf8_lossy(&bytes).into_owned(), still))
}

fn duration(s: &str) -> Option<f64> {
    let mut time = s.trim().split(':');
    let h = time.next()?.parse::<u32>().ok()?;
    let m = time.next()?.parse::<u32>().ok()?;
    let seconds = time.next()?.parse::<f64>().ok()?;
    if time.next().is_some() || m >= 60 || !(0.0..60.).contains(&seconds) {
        return None;
    }
    Some(f64::from(h) * 3600. + f64::from(m) * 60. + seconds)
}

fn streams(s: &str, fps: u32, still: bool) -> Result<Asset> {
    let (input, output) = s
        .split_once("Output #0, null,")
        .context("Could not inspect media streams")?;
    let seconds = if still {
        5.0
    } else {
        input
            .lines()
            .find_map(|line| duration(line.strip_prefix("  Duration: ")?.split(',').next()?))
            .context("Choose media with a known duration")?
    };
    ensure!(
        seconds > 0. && seconds <= 86400.,
        "Media must be between one frame and 24 hours"
    );
    let mut asset = Asset {
        frames: (seconds * f64::from(fps)).round().max(1.) as u64,
        ..Default::default()
    };
    for line in output
        .lines()
        .take_while(|line| !line.starts_with("Stream mapping:"))
    {
        if let Some(stream) = line.strip_prefix("  Stream #0:") {
            if let Some((_, description)) = stream.split_once(": Video: ") {
                let (w, h) = description
                    .split(',')
                    .find_map(|piece| {
                        let (w, h) = piece.split_whitespace().next()?.split_once('x')?;
                        Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?))
                    })
                    .context("Could not determine video dimensions")?;
                ensure!(
                    (1..=16384).contains(&w) && (1..=16384).contains(&h),
                    "Unsupported video dimensions"
                );
                asset.width = w;
                asset.height = h;
                asset.video = true;
            } else if stream.contains(": Audio: ") {
                asset.audio = true;
            }
        } else if let Some(rotation) = line.trim().strip_prefix("displaymatrix: rotation of ").or_else(||line.trim().strip_prefix("Display Matrix: rotation of ")) {
            let degrees = rotation
                .split_whitespace()
                .next()
                .and_then(|angle| angle.parse::<f64>().ok())
                .unwrap_or_default();
            if (degrees.rem_euclid(180.) - 90.).abs() < 0.01 {
                std::mem::swap(&mut asset.width, &mut asset.height);
            }
        }
    }
    ensure!(
        asset.video || asset.audio,
        "This file has no usable audio or video"
    );
    Ok(asset)
}

pub fn probe(ffmpeg: &Path, source: &Path, fps: u32) -> Result<Asset> {
    ensure!((1..=120).contains(&fps), "Unsupported edit frame rate");
    local_path(source)?;
    let mut file = regular_file(source)?;
    let before = file.metadata()?;
    let (metadata, still) = report(ffmpeg, source, fps)?;
    let mut asset = streams(&metadata, fps, still)?;
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash)?;
    let after = source.symlink_metadata()?;
    ensure!(
        after.is_file() && before.len() == after.len() && before.modified()? == after.modified()?,
        "Media changed during import. Try again"
    );
    asset.hash = format!("{:x}", hash.finalize());
    asset.id = format!("media-{}", &asset.hash[..40]);
    asset.name = source
        .file_name()
        .context("Choose a media file")?
        .to_string_lossy()
        .into_owned();
    Ok(asset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_edit_is_atomic_validated_and_can_reopen_offline() -> Result<()> {
        let root = tempfile::tempdir()?;
        let source = root.path().join("clip.mp4");
        fs::write(&source, b"media")?;
        let id = String::from("clip");
        let mut edit = Edit::default();
        edit.assets.insert(
            id.clone(),
            Asset {
                id: id.clone(),
                hash: "b".repeat(64),
                name: "Clip".into(),
                audio: true,
                frames: 30,
                ..Default::default()
            },
        );
        let paths = Paths::from([(id.clone(), source.clone())]);
        assert!(load(root.path())?.is_none());
        save(root.path(), &edit, &paths)?;
        let invalid = Paths::from([(id.clone(), PathBuf::from("../not-local"))]);
        assert!(save(root.path(), &edit, &invalid).is_err());
        fs::remove_file(&source)?;
        assert_eq!(load(root.path())?, Some((edit.clone(), paths.clone())));
        edit.name = "Second save".into();
        save(root.path(), &edit, &paths)?;
        assert_eq!(load(root.path())?, Some((edit, paths)));
        let path = root.path().join("Editorial/current.json");
        let mut data: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
        data["paths"]["clip"] = "https://example.invalid/video".into();
        fs::write(&path, serde_json::to_vec(&data)?)?;
        assert!(load(root.path()).is_err());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn autosave_symlink_is_never_followed() -> Result<()> {
        let root = tempfile::tempdir()?;
        let dir = root.path().join("Editorial");
        fs::create_dir(&dir)?;
        let target = root.path().join("keep");
        fs::write(&target, b"untouched")?;
        std::os::unix::fs::symlink(&target, dir.join("current.json"))?;
        assert!(save(root.path(), &Edit::default(), &Paths::new()).is_err());
        assert!(load(root.path()).is_err());
        assert_eq!(fs::read(&target)?, b"untouched");
        Ok(())
    }

    #[test]
    fn cover_art_does_not_become_a_video_lane() -> Result<()> {
        let info = "  Duration: 00:00:01.33, start: 0.0\n  Stream #0:1: Video: mjpeg, 320x320 (attached pic)\nOutput #0, null, to 'pipe:':\n  Stream #0:0: Audio: mp3, 44100 Hz\n";
        let audio = streams(info, 30, false)?;
        assert!(audio.audio && !audio.video);
        assert_eq!(audio.frames, 40);
        Ok(())
    }

    #[test]
    #[ignore = "requires packaged ffmpeg in LIVE_TEST_FFMPEG"]
    fn packaged_ffmpeg_reads_picture_sound_and_display_orientation() -> Result<()> {
        let ffmpeg =
            PathBuf::from(std::env::var_os("LIVE_TEST_FFMPEG").context("Set LIVE_TEST_FFMPEG")?);
        let dir = tempfile::tempdir()?;
        let video = dir.path().join("Demo 1.mp4");
        let portrait = dir.path().join("Portrait.mp4");
        let wav = dir.path().join("Sound.wav");
        ensure!(Command::new(&ffmpeg)
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x180:rate=30",
                "-f",
                "lavfi",
                "-i",
                "sine=f=440:r=48000",
                "-t",
                "2",
                "-c:v",
                "libx264",
                "-c:a",
                "aac"
            ])
            .arg(&video)
            .status()?
            .success());
        let asset = probe(&ffmpeg, &video, 30)?;
        assert_eq!(asset.frames, 60);
        assert_eq!(
            (asset.video, asset.audio, asset.width, asset.height),
            (true, true, 320, 180)
        );
        assert_eq!(
            asset.hash,
            format!("{:x}", Sha256::digest(fs::read(&video)?))
        );
        let copy = dir.path().join("Copy.mp4");
        fs::copy(&video, &copy)?;
        assert_eq!(probe(&ffmpeg, &copy, 24)?.id, asset.id);
        ensure!(Command::new(&ffmpeg)
            .args(["-nostdin", "-v", "error", "-display_rotation:v:0", "90", "-i"])
            .arg(&video)
            .args(["-an", "-c:v", "copy"])
            .arg(&portrait)
            .status()?
            .success());
        let upright = probe(&ffmpeg, &portrait, 30)?;
        assert_eq!(
            (upright.video, upright.audio, upright.width, upright.height),
            (true, false, 180, 320)
        );
        ensure!(Command::new(&ffmpeg)
            .args(["-nostdin", "-v", "error", "-i"])
            .arg(&video)
            .args(["-vn", "-t", "1"])
            .arg(&wav)
            .status()?
            .success());
        let sound = probe(&ffmpeg, &wav, 24)?;
        assert_eq!((sound.video, sound.audio, sound.frames), (false, true, 24));
        Ok(())
    }
}

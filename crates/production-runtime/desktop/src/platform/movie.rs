//! Bounded FFmpeg readers for imported local assets and take playback.
use super::{host_time, Frame};
use anyhow::{ensure, Context, Result};
use producer_native_media::boundary::BLOCK_SAMPLES;
use std::{
    io::Read,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
    sync::Arc,
};

const FPS: f64 = 30.;
const MAX_PICTURE: usize = 1280;

pub(crate) fn ffmpeg() -> Command {
    tool("ffmpeg.exe")
}

fn tool(name: &str) -> Command {
    let bundled = std::env::current_exe()
        .ok()
        .map(|path| path.with_file_name(name));
    let mut cmd = match bundled.filter(|path| path.is_file()) {
        Some(path) => Command::new(path),
        None => Command::new(name),
    };
    cmd.creation_flags(0x08000000);
    cmd
}

struct Reader {
    child: Child,
    pipe: ChildStdout,
    index: usize,
}
impl Drop for Reader {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Reader {
    fn open(path: &Path, at: f64, args: &[&str], index: usize) -> Result<Self> {
        let mut child = ffmpeg()
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostdin",
                "-protocol_whitelist",
                "file,pipe",
                "-ss",
            ])
            .arg(format!("{at:.6}"))
            .arg("-i")
            .arg(path)
            .args(args)
            .arg("pipe:1")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()?;
        let pipe = child
            .stdout
            .take()
            .context("Media decoder output is unavailable")?;
        Ok(Self { child, pipe, index })
    }
}

pub struct Movie {
    path: PathBuf,
    width: usize,
    height: usize,
    pub duration: f64,
    pub start: f64,
    has_audio: bool,
    reader: Option<Reader>,
    last: Option<(usize, Arc<Frame>)>,
}

impl Movie {
    pub fn open(path: &Path) -> Result<Self> {
        ensure!(path.is_file(), "Video file is missing");
        let data = tool("ffprobe.exe")
            .args([
                "-v",
                "error",
                "-protocol_whitelist",
                "file,pipe",
                "-show_entries",
                "stream=codec_type,width,height:format=duration",
                "-of",
                "json",
            ])
            .arg(path)
            .output()
            .context("Run FFprobe")?;
        ensure!(data.status.success(), "Could not inspect video");
        let v: serde_json::Value = serde_json::from_slice(&data.stdout)?;
        let streams = v["streams"].as_array().context("No media streams")?;
        let video = streams
            .iter()
            .find(|stream| stream["codec_type"] == "video")
            .context("No video track")?;
        let width = video["width"].as_u64().context("No video track")? as usize;
        let height = video["height"].as_u64().context("No video track")? as usize;
        ensure!(
            (1..=8192).contains(&width) && (1..=8192).contains(&height),
            "Invalid movie size"
        );
        let duration: f64 = v["format"]["duration"]
            .as_str()
            .context("Video duration is unavailable")?
            .parse()?;
        ensure!(
            duration.is_finite() && duration > 0.,
            "Invalid movie duration"
        );
        let scale = 1.0f64.min(MAX_PICTURE as f64 / width.max(height) as f64);
        let w = ((width as f64 * scale) as usize & !1).max(2);
        let h = ((height as f64 * scale) as usize & !1).max(2);
        Ok(Self {
            path: path.into(),
            width: w,
            height: h,
            duration,
            start: 0.,
            has_audio: streams.iter().any(|stream| stream["codec_type"] == "audio"),
            reader: None,
            last: None,
        })
    }

    pub fn audio(&self) -> Option<MovieAudio> {
        self.has_audio.then(|| MovieAudio::new(&self.path))
    }

    pub fn frame(&mut self, at: f64, generation: u64) -> Option<Arc<Frame>> {
        if !(0. ..self.duration).contains(&at) {
            return None;
        }
        let index = (at * FPS).floor() as usize;
        if let Some((i, frame)) = self.last.as_ref() {
            if *i == index && frame.generation == generation {
                return Some(frame.clone());
            }
        }
        if self
            .reader
            .as_ref()
            .is_none_or(|r| index < r.index || index - r.index > 12)
        {
            let scale = format!("fps=30,scale={}:{}", self.width, self.height);
            self.reader = Reader::open(
                &self.path,
                index as f64 / FPS,
                &[
                    "-map", "0:v:0", "-an", "-vf", &scale, "-pix_fmt", "bgra", "-threads", "1",
                    "-f", "rawvideo",
                ],
                index,
            )
            .ok();
        }
        let reader = self.reader.as_mut()?;
        let mut pixels = vec![0; self.width * self.height * 4];
        while reader.index <= index {
            if reader.pipe.read_exact(&mut pixels).is_err() {
                self.reader = None;
                return None;
            }
            reader.index += 1;
        }
        let frame = Arc::new(Frame::new(
            pixels,
            self.width,
            self.height,
            host_time(),
            generation,
        ));
        self.last = Some((index, frame.clone()));
        Some(frame)
    }

    pub fn cancel(&self) {
        // The reader stays on the Studio's media worker and exits if dropped.
    }
}

pub struct MovieAudio {
    path: PathBuf,
    pub start: f64,
    reader: Option<Reader>,
}

impl MovieAudio {
    fn new(path: &Path) -> Self {
        Self {
            path: path.into(),
            start: 0.,
            reader: None,
        }
    }

    pub fn open(path: &Path) -> Option<Self> {
        path.is_file().then(|| Self::new(path))
    }
    pub fn read(&mut self, at: f64, _: u64, samples: &mut [f32; BLOCK_SAMPLES]) -> usize {
        if !at.is_finite() || at < 0. {
            return 0;
        }
        let index = (at * 48_000.).round() as usize;
        if self.reader.as_ref().is_none_or(|r| {
            index.saturating_add(2) < r.index || index.saturating_sub(r.index) > 4800
        }) {
            self.reader = Reader::open(
                &self.path,
                at,
                &[
                    "-map", "0:a:0", "-vn", "-ac", "2", "-ar", "48000", "-threads", "1", "-f",
                    "f32le",
                ],
                index,
            )
            .ok();
        }
        let Some(reader) = self.reader.as_mut() else {
            return 0;
        };
        let mut raw = [0u8; BLOCK_SAMPLES * 4];
        // The mixer can skip some audio requests when its bounded mailbox is
        // full. For a small forward gap, advance the live decoder in place.
        let mut skip = index.saturating_sub(reader.index);
        if skip <= 2 {
            skip = 0;
        }
        while skip > 0 {
            let frames = skip.min(BLOCK_SAMPLES / 2);
            if reader.pipe.read_exact(&mut raw[..frames * 8]).is_err() {
                self.reader = None;
                return 0;
            }
            reader.index += frames;
            skip -= frames;
        }
        if reader.pipe.read_exact(&mut raw).is_err() {
            self.reader = None;
            return 0;
        }
        reader.index += BLOCK_SAMPLES / 2;
        for (value, bytes) in samples.iter_mut().zip(raw.chunks_exact(4)) {
            let decoded = f32::from_le_bytes(bytes.try_into().unwrap());
            *value = if decoded.is_finite() {
                decoded.clamp(-1., 1.)
            } else {
                0.
            };
        }
        BLOCK_SAMPLES / 2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_movie_decodes_picture_and_stereo_sound() {
        let scratch = tempfile::tempdir().unwrap();
        let file = scratch.path().join("probe.mp4");
        let status = ffmpeg()
            .args(["-loglevel", "error", "-nostdin", "-f", "lavfi", "-i",
                "color=red:size=64x48:rate=30", "-f", "lavfi", "-i",
                "sine=frequency=440:sample_rate=48000", "-t", "1",
                "-c:v", "mpeg4", "-c:a", "aac"])
            .arg(&file)
            .status()
            .unwrap();
        assert!(status.success());
        let mut movie = Movie::open(&file).unwrap();
        let frame = movie.frame(0., 1).expect("first decoded picture");
        assert_eq!((frame.width, frame.height), (64, 48));
        assert!(frame.bgra[2] > 180 && frame.bgra[0] < 50);
        let mut audio = movie.audio().expect("movie has audio");
        let mut samples = [0.; BLOCK_SAMPLES];
        assert_eq!(audio.read(0.25, 1, &mut samples), BLOCK_SAMPLES / 2);
        for channel in 0..2 {
            assert!(samples[channel..].iter().step_by(2).any(|sample| sample.abs() > 0.01));
        }
    }
}

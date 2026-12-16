//! A single 48 kHz program clock feeds both orientations. No network or decode on render threads.
use super::ReviewTiming;
use anyhow::{ensure, Result};
use std::{
    io::{Read, Write},
    os::windows::process::CommandExt,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
const W: usize = 480;
const H: usize = 854;
struct Player {
    id: u64,
    started: Instant,
    paused: bool,
    failed: bool,
    ended: bool,
    frame: Option<Arc<Vec<u8>>>,
    queue: std::collections::VecDeque<(Arc<Vec<u8>>, Vec<f32>)>,
    cursor: usize,
    metrics: ReviewTiming,
}
static NEXT: AtomicU64 = AtomicU64::new(1);
static CURRENT: Mutex<Option<Player>> = Mutex::new(None);
pub fn playing() -> bool {
    CURRENT.lock().unwrap().as_ref().is_some_and(|p| !p.ended)
}
pub fn failed() -> bool {
    CURRENT.lock().unwrap().as_ref().is_some_and(|p| p.failed)
}
pub fn paused() -> bool {
    CURRENT.lock().unwrap().as_ref().is_some_and(|p| p.paused)
}
pub fn toggle() {
    if let Some(p) = CURRENT.lock().unwrap().as_mut() {
        p.paused = !p.paused;
    }
}
pub fn close() {
    CURRENT.lock().unwrap().take();
}
pub fn timing() -> ReviewTiming {
    CURRENT
        .lock()
        .unwrap()
        .as_ref()
        .map(|p| p.metrics.clone())
        .unwrap_or_default()
}
fn begin() -> u64 {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    *CURRENT.lock().unwrap() = Some(Player {
        id,
        started: Instant::now(),
        paused: false,
        failed: false,
        ended: false,
        frame: None,
        queue: Default::default(),
        cursor: 0,
        metrics: ReviewTiming {
            selection: id,
            ..Default::default()
        },
    });
    id
}
pub fn open(url: String) -> bool {
    let id = begin();
    let spawned = std::thread::Builder::new()
        .name("Brand Review".into())
        .spawn(move || {
            let result = download(&url, id).and_then(|file| decode(file.path(), id));
            if let Some(p) = CURRENT.lock().unwrap().as_mut().filter(|p| p.id == id) {
                p.ended = true;
                p.failed = result.is_err();
            }
        });
    if spawned.is_err() {
        close();
        return false;
    }
    true
}
fn download(url: &str, id: u64) -> Result<tempfile::NamedTempFile> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .redirect(reqwest::redirect::Policy::none())
                .build()?;
            let mut url = reqwest::Url::parse(url)?;
            for _ in 0..5 {
                let host = url.host_str().unwrap_or_default();
                ensure!(
                    url.scheme() == "https"
                        && [".tiktok.com", ".tiktokcdn.com", ".tiktokcdn-us.com"]
                            .iter()
                            .any(|h| host.ends_with(h)),
                    "Unsupported media host"
                );
                let mut resp = client
                    .get(url.clone())
                    .header("Referer", "https://www.tiktok.com/")
                    .send()
                    .await?;
                if resp.status().is_redirection() {
                    url = url.join(
                        resp.headers()
                            .get("location")
                            .ok_or_else(|| anyhow::anyhow!("Missing location"))?
                            .to_str()?,
                    )?;
                    continue;
                }
                resp.error_for_status_ref()?;
                let mut file = tempfile::NamedTempFile::new()?;
                let mut bytes = 0;
                while let Some(chunk) = resp.chunk().await? {
                    bytes += chunk.len();
                    ensure!(
                        bytes <= 256 * 1024 * 1024
                            && CURRENT.lock().unwrap().as_ref().is_some_and(|p| p.id == id),
                        "Cancelled or oversized post"
                    );
                    file.write_all(&chunk)?;
                }
                file.flush()?;
                return Ok(file);
            }
            anyhow::bail!("Too many redirects")
        })
}
struct Decoder(Child);
impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn reader(file: &std::path::Path, args: &[&str]) -> Result<Decoder> {
    Ok(Decoder(
        Command::new(crate::nle::ffmpeg())
            .creation_flags(0x08000000)
            .args([
                "-nostdin",
                "-v",
                "error",
                "-threads",
                "2",
                "-protocol_whitelist",
                "file,pipe",
                "-f",
                "mov",
                "-i",
            ])
            .arg(file)
            .args(args)
            .arg("pipe:1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?,
    ))
}
fn decode(file: &std::path::Path, id: u64) -> Result<()> {
    let mut video=reader(file,&["-an","-vf","fps=30,scale=480:854:force_original_aspect_ratio=decrease,pad=480:854:(ow-iw)/2:(oh-ih)/2","-pix_fmt","bgra","-f","rawvideo"])?;
    let mut audio = reader(file, &["-vn", "-ac", "2", "-ar", "48000", "-f", "s16le"])?;
    let mut count = 0;
    loop {
        let mut frame = vec![0; W * H * 4];
        if video
            .0
            .stdout
            .as_mut()
            .unwrap()
            .read_exact(&mut frame)
            .is_err()
        {
            ensure!(count > 0 && video.0.wait()?.success(), "No playable video");
            break;
        }
        let mut bytes = [0; 6400];
        let _ = audio.0.stdout.as_mut().unwrap().read_exact(&mut bytes);
        let samples: Vec<f32> = bytes
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.)
            .collect();
        loop {
            {
                let mut current = CURRENT.lock().unwrap();
                let Some(p) = current.as_mut().filter(|p| p.id == id) else {
                    return Ok(());
                };
                if p.queue.len() < 8 {
                    p.queue.push_back((Arc::new(frame), samples));
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        count += 1;
    }
    while CURRENT
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|p| p.id == id && !p.queue.is_empty())
    {
        std::thread::sleep(Duration::from_millis(2));
    }
    Ok(())
}
pub fn mix(dest: &mut [f32]) {
    let Ok(mut slot) = CURRENT.try_lock() else {
        return;
    };
    let Some(p) = slot.as_mut().filter(|p| !p.paused && !p.ended) else {
        return;
    };
    let mut audible = false;
    let mut pos = 0;
    while pos < dest.len() {
        let Some((frame, samples)) = p.queue.front() else {
            break;
        };
        p.frame = Some(frame.clone());
        let n = (dest.len() - pos).min(samples.len() - p.cursor);
        for (d, v) in dest[pos..pos + n].iter_mut().zip(&samples[p.cursor..]) {
            *d = (*d + v).clamp(-1., 1.);
            audible |= v.abs() > 0.001;
        }
        p.cursor += n;
        pos += n;
        if p.cursor == samples.len() {
            p.cursor = 0;
            p.queue.pop_front();
        }
    }
    if audible {
        p.metrics.audible_blocks += 1;
    }
}
pub fn paint(output: usize, dst: &mut [u8], w: usize, h: usize, rect: [f32; 4]) {
    let frame = {
        let mut slot = CURRENT.lock().unwrap();
        let Some(p) = slot.as_mut() else { return };
        let Some(frame) = p.frame.clone() else { return };
        if p.metrics.rendered[output] == 0 {
            p.metrics.first_frame_micros[output] = p.started.elapsed().as_micros() as u64;
        }
        p.metrics.rendered[output] += 1;
        frame
    };
    let [x, y, pw, ph] = rect;
    let (x, y) = ((x * w as f32) as usize, (y * h as f32) as usize);
    let (pw, ph) = (
        ((pw * w as f32) as usize).min(w.saturating_sub(x)),
        ((ph * h as f32) as usize).min(h.saturating_sub(y)),
    );
    if pw == 0 || ph == 0 {
        return;
    }
    let scale = 0.93 * (pw as f32 / W as f32).min(ph as f32 / H as f32);
    let (vw, vh) = ((scale * W as f32) as usize, (scale * H as f32) as usize);
    for j in 0..ph {
        for i in 0..pw {
            let offset = ((j + y) * w + x + i) * 4;
            let pixel = &mut dst[offset..offset + 4];
            let u = i.wrapping_sub((pw - vw) / 2);
            let v = j.wrapping_sub((ph - vh) / 2);
            if u < vw && v < vh {
                let k = (v * H / vh * W + u * W / vw) * 4;
                pixel.copy_from_slice(&frame[k..k + 4]);
            } else {
                for c in &mut pixel[..3] {
                    *c = (*c as f32 * 0.22 + 5.) as u8;
                }
            }
        }
    }
}

#[test]
#[ignore = "Requires packaged FFmpeg"]
fn windows_review_play_pause_both_outputs() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("review.mp4");
    ensure!(Command::new(crate::nle::ffmpeg())
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=red:s=180x320:r=30",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=580:sample_rate=48000",
            "-t",
            "1",
            "-c:v",
            "libx264",
            "-c:a",
            "aac"
        ])
        .arg(&file)
        .status()?
        .success());
    let id = begin();
    let task = std::thread::spawn(move || decode(&file, id));
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut total = 0;
    while !task.is_finished() && Instant::now() < deadline {
        let mut samples = [0.; 960];
        mix(&mut samples);
        if samples.iter().any(|s| s.abs() > 0.01) {
            total += 1;
        }
        if total == 3 {
            toggle();
            let mut quiet = [0.; 960];
            mix(&mut quiet);
            assert_eq!(quiet, [0.; 960]);
            toggle();
            for (index, w, h) in [(0, 320, 180), (1, 180, 320)] {
                let mut out = vec![0; w * h * 4];
                paint(index, &mut out, w, h, [0., 0., 1., 1.]);
                assert!(out[(h / 2 * w + w / 2) * 4 + 2] > 220);
            }
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    let receipt = timing();
    close();
    task.join().unwrap()?;
    assert!(total >= 95 && receipt.rendered.iter().all(|v| *v > 0));
    Ok(())
}

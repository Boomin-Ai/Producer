//! Windows adapters for the shared Studio audio engine.
use anyhow::{bail, ensure, Context, Result};
use cpal::{
    traits::{DeviceTrait, HostTrait, StreamTrait},
    FromSample, Sample, SampleFormat, SizedSample,
};
use producer_native_media::boundary::{BLOCK_FRAMES, BLOCK_SAMPLES};
use std::{
    io::Read,
    path::Path,
    process::{Child, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        mpsc, Arc,
    },
    time::Duration,
};

struct Decoder(Child);
impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub fn decode(path: &Path, limit: usize) -> Result<Box<[f32]>> {
    ensure!(path.is_file(), "Audio file is missing");
    let mut decoder = Decoder(
        crate::platform::ffmpeg()
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostdin",
                "-protocol_whitelist",
                "file,pipe",
                "-i",
            ])
            .arg(path)
            .args([
                "-map", "0:a:0", "-vn", "-ac", "2", "-ar", "48000", "-threads", "1", "-f", "f32le",
                "pipe:1",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("Start FFmpeg audio decoder")?,
    );
    let pipe = decoder
        .0
        .stdout
        .take()
        .context("Audio decoder output is unavailable")?;
    let mut output = Vec::new();
    let mut reader = pipe.take((limit as u64 + 2) * 4);
    let mut bytes = [0u8; 32768];
    let mut tail = 0;
    loop {
        let count = reader.read(&mut bytes[tail..])?;
        if count == 0 {
            break;
        }
        let total = tail + count;
        let aligned = total - total % 8;
        ensure!(
            output.len() + aligned / 4 <= limit,
            "Audio exceeds the decoded sample limit"
        );
        output.try_reserve(aligned / 4)?;
        for sample in bytes[..aligned].chunks_exact(4) {
            let value = f32::from_le_bytes(sample.try_into().unwrap());
            output.push(if value.is_finite() {
                value.clamp(-1.0, 1.0)
            } else {
                0.0
            });
        }
        bytes.copy_within(aligned..total, 0);
        tail = total - aligned;
    }
    ensure!(tail == 0, "Audio decoder returned an incomplete frame");
    ensure!(decoder.0.wait()?.success(), "Could not decode audio file");
    Ok(output.into_boxed_slice())
}

pub(crate) struct Speaker {
    _stream: cpal::Stream,
    audio: rtrb::Producer<[f32; 2]>,
    failed: Arc<AtomicBool>,
}

impl Speaker {
    pub(crate) fn queued(&self) -> Result<usize> {
        ensure!(!self.failed.load(Relaxed), "Timeline speaker disconnected");
        Ok(BLOCK_FRAMES * 6 - self.audio.slots())
    }

    pub(crate) fn submit(&mut self, sample: [f32;2]) -> bool {
        self.audio.push(sample).is_ok()
    }

    pub(crate) fn open() -> Result<Self> {
        let device = cpal::default_host()
            .default_output_device()
            .context("No speaker available")?;
        let selected = device
            .supported_output_configs()?
            .filter(|range| {
                range.channels() == 2
                    && range.min_sample_rate() <= 48000
                    && range.max_sample_rate() >= 48000
            })
            .find(|range| {
                matches!(
                    range.sample_format(),
                    SampleFormat::F32 | SampleFormat::I16 | SampleFormat::I32 | SampleFormat::U16
                )
            })
            .context("Monitoring requires a stereo 48 kHz output device")?
            .with_sample_rate(48000);
        let (audio, receiver) = rtrb::RingBuffer::new(BLOCK_FRAMES * 6);
        let failed = Arc::new(AtomicBool::new(false));
        let config = selected.config();
        let err = failed.clone();
        let stream = match selected.sample_format() {
            SampleFormat::F32 => output::<f32>(&device, config, receiver, err),
            SampleFormat::I16 => output::<i16>(&device, config, receiver, err),
            SampleFormat::I32 => output::<i32>(&device, config, receiver, err),
            SampleFormat::U16 => output::<u16>(&device, config, receiver, err),
            _ => bail!("Unsupported speaker sample format"),
        }?;
        stream.play()?;
        Ok(Self {
            _stream: stream,
            audio,
            failed,
        })
    }

    fn send(&mut self, block: &[f32; BLOCK_SAMPLES]) -> bool {
        if self.audio.slots() < BLOCK_FRAMES {
            return false;
        }
        for frame in block.chunks_exact(2) {
            // The consumer can only increase the capacity after the check.
            let _ = self.audio.push([frame[0], frame[1]]);
        }
        true
    }
}

fn output<T: SizedSample + Sample + FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut audio: rtrb::Consumer<[f32; 2]>,
    failed: Arc<AtomicBool>,
) -> Result<cpal::Stream> {
    Ok(device.build_output_stream(
        config,
        move |out: &mut [T], _| {
            for frame in out.chunks_exact_mut(2) {
                let [left, right] = audio.pop().unwrap_or([0., 0.]);
                frame[0] = left.to_sample();
                frame[1] = right.to_sample();
            }
        },
        move |_| failed.store(true, Relaxed),
        Some(Duration::from_secs(3)),
    )?)
}

pub fn monitor_worker(
    queue: mpsc::Receiver<[f32; BLOCK_SAMPLES]>,
    failed: &AtomicBool,
    drops: &AtomicU64,
) {
    monitor(queue, failed, drops, || true);
}

fn monitor(
    queue: mpsc::Receiver<[f32; BLOCK_SAMPLES]>,
    failed: &AtomicBool,
    drops: &AtomicU64,
    active: impl Fn() -> bool,
) {
    let mut speaker: Option<Speaker> = None;
    let mut retry_at = std::time::Instant::now();
    while active() {
        match queue.recv_timeout(Duration::from_millis(300)) {
            Ok(block) => {
                if !active() {
                    break;
                }
                if speaker
                    .as_ref()
                    .is_some_and(|speaker| speaker.failed.load(Relaxed))
                {
                    speaker = None;
                }
                if speaker.is_none() && std::time::Instant::now() >= retry_at {
                    speaker = Speaker::open().ok();
                    retry_at = std::time::Instant::now() + Duration::from_secs(2);
                }
                failed.store(speaker.is_none(), Relaxed);
                if !speaker.as_mut().is_some_and(|speaker| speaker.send(&block)) {
                    drops.fetch_add(1, Relaxed);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                speaker = None;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}

use super::{host_time, Frame, InputShared, Shared};
use anyhow::{ensure, Context, Result};
use cpal::{
    traits::{DeviceTrait, HostTrait, StreamTrait},
    FromSample, SampleFormat, SizedSample,
};
use std::{
    io::Read,
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone)]
enum Sink {
    Primary(Arc<Shared>, usize),
    Additional(Arc<InputShared>),
}

impl Sink {
    fn status(&self, value: impl Into<String>) {
        match self {
            Self::Primary(s, index) => s.set_status(*index, value.into()),
            Self::Additional(s) => *s.status.lock().unwrap() = value.into(),
        }
    }

    fn video(&self, frame: Option<Frame>) {
        let frame = frame.map(Arc::new);
        match self {
            Self::Primary(s, index) => {
                if frame.is_some() {
                    s.counts[*index].fetch_add(1, Ordering::Relaxed);
                }
                *s.frames[*index].lock().unwrap() = frame;
            }
            Self::Additional(s) => {
                if frame.is_some() {
                    s.count.fetch_add(1, Ordering::Relaxed);
                }
                *s.frame.lock().unwrap() = frame;
            }
        }
    }

    fn audio(&self, block: &[f32; 960], at: f64) {
        // The sink owns the context through the synchronous audio-ring copy.
        match self {
            Self::Primary(s, _) => super::super::audio_callback(
                Arc::as_ptr(s).cast_mut().cast(),
                block.as_ptr(),
                480,
                at,
            ),
            Self::Additional(s) => super::super::input_audio_callback(
                Arc::as_ptr(s).cast_mut().cast(),
                block.as_ptr(),
                480,
                at,
            ),
        }
    }
}

pub(in crate::platform) struct Input {
    stopped: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Input {
    pub(in crate::platform) fn start(
        mic: bool,
        device: &str,
        shared: Arc<InputShared>,
    ) -> Result<Self> {
        Self::spawn(mic, device, Sink::Additional(shared))
    }

    pub(in crate::platform) fn is_finished(&self) -> bool {
        self.worker.as_ref().is_none_or(thread::JoinHandle::is_finished)
    }

    fn spawn(mic: bool, device: &str, sink: Sink) -> Result<Self> {
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = stopped.clone();
        let device = device.to_owned();
        let worker = thread::Builder::new()
            .name(
                if mic {
                    "windows-wasapi"
                } else {
                    "windows-camera"
                }
                .into(),
            )
            .spawn(move || {
                let result = if mic {
                    microphone(&device, &sink, &stop)
                } else {
                    camera(&device, &sink, &stop)
                };
                if !mic {
                    sink.video(None);
                }
                if let Err(error) = result {
                    sink.status(error.to_string());
                } else {
                    sink.status(if mic { "Microphone off" } else { "Camera off" });
                }
            })?;
        Ok(Self {
            stopped,
            worker: Some(worker),
        })
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub(super) struct Primary {
    shared: Arc<Shared>,
    screen: Option<Input>,
    ids: [String; 2],
    jobs: [Option<Input>; 2],
}

impl Primary {
    pub(super) fn new(shared: Arc<Shared>) -> Self {
        Self {
            shared,
            screen: None,
            ids: Default::default(),
            jobs: Default::default(),
        }
    }
    pub(super) fn device(&mut self, mic: bool, id: &str) -> Result<()> {
        let i = usize::from(mic);
        if self.ids[i] != id {
            self.ids[i] = id.into();
            if self.jobs[i].is_some() {
                self.replace(mic)?;
            }
        }
        Ok(())
    }
    pub(super) fn enable(&mut self, mic: bool) {
        let i = usize::from(mic);
        if self.jobs[i]
            .as_ref()
            .and_then(|j| j.worker.as_ref())
            .is_none_or(|j| j.is_finished())
        {
            if let Err(error) = self.replace(mic) {
                self.shared
                    .set_status(if mic { 3 } else { 0 }, error.to_string());
            }
        }
    }
    pub(super) fn screen(&mut self)->Result<()> {
        self.screen.take();
        let sink=Sink::Primary(self.shared.clone(),1);
        let stopped=Arc::new(AtomicBool::new(false));
        let stop=stopped.clone();
        let worker=thread::Builder::new().name("windows-screen".into()).spawn(move||{
            sink.status("Choose a screen or window");
            let result=video_helper("--screen-helper","",&sink,&stop,true);
            sink.video(None);
            sink.status(match result { Ok(())=>"Screen capture stopped".into(), Err(e)=>e.to_string() });
        })?;
        self.screen=Some(Input{stopped,worker:Some(worker)});
        Ok(())
    }
    pub(super) fn stop(&mut self, source: i32) {
        match source {
            0 => {
                self.jobs[0].take();
            }
            1 => { self.screen.take(); self.shared.set_status(1, "Screen capture stopped".into()); },
            3 => {
                self.jobs[1].take();
                self.shared.mic_peak.store(0, Ordering::Relaxed);
            }
            _ => {}
        }
    }
    pub(super) fn captured_camera_id(&self)->Option<String>{
        self.jobs[0].as_ref().filter(|j|!j.is_finished()).map(|_|self.ids[0].clone())
    }
    fn replace(&mut self, mic: bool) -> Result<()> {
        let i = usize::from(mic);
        self.jobs[i].take();
        let sink = Sink::Primary(self.shared.clone(), if mic { 3 } else { 0 });
        if !mic && self.ids[i].is_empty() {
            self.ids[i]=default_camera(&crate::camera_mf::list()?).context("No Windows camera connected")?.id.clone();
        }
        self.jobs[i] = Some(Input::spawn(mic, &self.ids[i], sink)?);
        Ok(())
    }
}

pub(super) fn default_camera(
    devices: &[crate::camera_mf::Device],
) -> Option<&crate::camera_mf::Device> {
    devices
        .iter()
        .find(|d| !d.label.to_lowercase().contains("virtual"))
        .or_else(|| devices.first())
}

fn camera(id: &str, sink: &Sink, stop: &AtomicBool) -> Result<()> {
    sink.status("Opening camera");
    let id = if id.is_empty() {
        let devices = crate::camera_mf::list()?;
        default_camera(&devices)
            .context("No Windows camera connected")?
            .id
            .clone()
    } else {
        id.to_owned()
    };
    video_helper("--camera-helper",&id,sink,stop,false)
}
fn video_helper(helper:&str,id:&str,sink:&Sink,stop:&AtomicBool,screen:bool)->Result<()> {
    let mut child = Command::new(std::env::current_exe()?)
        .arg(helper)
        .arg(id)
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut pipe = child.stdout.take().unwrap();
    let sink_reader = sink.clone();
    let last = Arc::new(std::sync::Mutex::new(Instant::now()));
    let seen = last.clone();
    let reader = thread::spawn(move || -> Result<()> {
        let mut previous = None;
        loop {
            let mut header = [0; 16];
            pipe.read_exact(&mut header)?;
            let w = u32::from_le_bytes(header[..4].try_into()?) as usize;
            let h = u32::from_le_bytes(header[4..8].try_into()?) as usize;
            let stamp = i64::from_le_bytes(header[8..].try_into()?);
            ensure!(
                w>0 && h>0 && if screen { w<=8192 && h<=8192 && w*h<=33_554_432 } else {w<=1280 && h<=720},
                "Capture sent invalid dimensions"
            );
            let mut bytes = vec![0; w * h * 4];
            pipe.read_exact(&mut bytes)?;
            if previous.is_some_and(|p| stamp <= p) {
                continue;
            }
            if previous.is_none() {
                sink_reader.status(if screen {"Screen capture active"} else {"Camera active"});
            }
            previous = Some(stamp);
            *seen.lock().unwrap() = Instant::now();
            sink_reader.video(Some(Frame::new(bytes, w, h, host_time(), 0)));
        }
    });
    let result = loop {
        if stop.load(Ordering::Acquire) {
            break Ok(());
        }
        if screen && child.try_wait()?.is_some() { break Ok(()); }
        if reader.is_finished() {
            break Err(anyhow::anyhow!(
                "Camera disconnected or could not be opened"
            ));
        }
        if !screen && last.lock().unwrap().elapsed() > Duration::from_secs(6) {
            break Err(anyhow::anyhow!("Camera stopped sending frames"));
        }
        thread::sleep(Duration::from_millis(20));
    };
    let _ = child.kill();
    let _ = child.wait();
    let _ = reader.join();
    result
}

pub(super) fn microphones() -> serde_json::Value {
    let host = cpal::default_host();
    let default = host.default_input_device().and_then(|d| d.id().ok());
    let devices: Vec<_> = host
        .input_devices()
        .ok()
        .into_iter()
        .flatten()
        .filter_map(|d| {
            let id = d.id().ok()?;
            Some(serde_json::json!({
                "id": id.to_string(),
                "name": d.description().ok()?.name(),
                "default": default.as_ref() == Some(&id),
            }))
        })
        .collect();
    serde_json::json!(devices)
}

fn microphone(id: &str, sink: &Sink, stop: &AtomicBool) -> Result<()> {
    sink.status("Opening microphone");
    let host = cpal::default_host();
    let device = if id.is_empty() {
        host.default_input_device()
    } else {
        host.input_devices()?
            .find(|d| d.id().is_ok_and(|candidate| candidate.to_string() == id))
    }
    .context("Microphone is disconnected")?;
    let config = device.default_input_config()?;
    let format = config.sample_format();
    let config = config.into();
    let failed = Arc::new(AtomicBool::new(false));
    let stream = match format {
        SampleFormat::F32 => input_stream::<f32>(&device, config, sink.clone(), failed.clone()),
        SampleFormat::I16 => input_stream::<i16>(&device, config, sink.clone(), failed.clone()),
        SampleFormat::I32 => input_stream::<i32>(&device, config, sink.clone(), failed.clone()),
        SampleFormat::U16 => input_stream::<u16>(&device, config, sink.clone(), failed.clone()),
        _ => anyhow::bail!("Microphone sample format is unsupported"),
    }?;
    stream.play()?;
    sink.status("Microphone active");
    while !stop.load(Ordering::Acquire) {
        ensure!(!failed.load(Ordering::Relaxed), "Microphone disconnected");
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

fn input_stream<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    sink: Sink,
    failed: Arc<AtomicBool>,
) -> Result<cpal::Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = config.channels as usize;
    let rate = config.sample_rate;
    ensure!(
        channels > 0 && (8_000..=192_000).contains(&rate),
        "Microphone format is unsupported"
    );
    let mut phase = 0;
    let mut block = [0.; 960];
    let mut len = 0;
    let mut stamp: Option<f64> = None;
    let mut previous: Option<f64> = None;
    Ok(device.build_input_stream(
        config,
        move |data: &[T], _| {
            let now = host_time();
            let duration = (data.len() / channels) as f64 / f64::from(rate);
            if previous.is_none_or(|v| now - v > duration + 0.1) {
                stamp = Some(now - duration);
                len = 0;
            }
            previous = Some(now);
            for frame in data.chunks_exact(channels) {
                let left: f32 = frame[0].to_sample();
                let right: f32 = frame[usize::from(channels > 1)].to_sample();
                phase += 48_000;
                while phase >= rate {
                    phase -= rate;
                    block[len] = left;
                    block[len + 1] = right;
                    len += 2;
                    if len == 960 {
                        let at = stamp.get_or_insert(now);
                        *at += 0.01;
                        sink.audio(&block, *at);
                        len = 0;
                    }
                }
            }
        },
        move |_| failed.store(true, Ordering::Relaxed),
        None,
    )?)
}

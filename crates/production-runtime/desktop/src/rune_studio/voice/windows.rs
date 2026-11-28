use anyhow::{anyhow, ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use cpal::{
    traits::{DeviceTrait, HostTrait, StreamTrait},
    FromSample, Sample, SizedSample,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    sync::{mpsc, Arc, Mutex},
    time::Duration,
};
use tokio::sync::{mpsc as channel, oneshot};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{client::IntoClientRequest, Message},
};

pub(super) struct Connection {
    commands: channel::Sender<Value>,
    events: mpsc::Receiver<Value>,
    close: Option<oneshot::Sender<()>>,
}

impl Connection {
    pub(super) fn open(config: Value) -> Option<Self> {
        let (commands, rx) = channel::channel(64);
        let (tx, events) = mpsc::channel();
        let (close, stop) = oneshot::channel();
        std::thread::Builder::new()
            .name("duce-voice".into())
            .spawn(move || {
                let result = (|| -> Result<()> {
                    let rt = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()?;
                    rt.block_on(async {
                        tokio::select! {_ = stop => Ok(()), r=session(config,rx,&tx)=>r}
                    })
                })();
                if let Err(error) = result {
                    let _ = tx.send(json!({"type":"failure","message":error.to_string()}));
                }
            })
            .ok()?;
        Some(Self {
            commands,
            events,
            close: Some(close),
        })
    }
    pub(super) fn send(&self, event: Value) {
        let _ = self.commands.try_send(event);
    }
    pub(super) fn next(&self) -> Option<Value> {
        self.events.try_recv().ok()
    }
}
impl Drop for Connection {
    fn drop(&mut self) {
        if let Some(tx) = self.close.take() {
            let _ = tx.send(());
        }
    }
}

#[cfg(target_os="linux")]
fn voice_key() -> Result<String> { Ok(String::from_utf8(crate::credentials::get_generic_password("ai.boomin.producer.voice","api-key")?)?) }
#[cfg(windows)]
fn voice_key() -> Result<String> {
    use ::windows::{
        core::w,
        Win32::Security::Credentials::{CredFree, CredReadW, CREDENTIALW, CRED_TYPE_GENERIC},
    };
    let mut raw: *mut CREDENTIALW = std::ptr::null_mut();
    unsafe {
        CredReadW(
            w!("ai.boomin.producer.voice"),
            CRED_TYPE_GENERIC,
            None,
            &mut raw,
        )
        .context(
            "Add the Duce OpenAI key to Windows Credential Manager as ai.boomin.producer.voice",
        )?;
        let cred = &*raw;
        let bytes = if cred.CredentialBlobSize == 0 {
            Vec::new()
        } else {
            std::slice::from_raw_parts(cred.CredentialBlob, cred.CredentialBlobSize as usize)
                .to_vec()
        };
        CredFree(raw.cast());
        let key = if bytes.contains(&0) {
            String::from_utf16(
                &bytes
                    .chunks_exact(2)
                    .map(|b| u16::from_le_bytes([b[0], b[1]]))
                    .collect::<Vec<_>>(),
            )?
        } else {
            String::from_utf8(bytes)?
        };
        ensure!(
            !key.trim_end_matches('\0').is_empty(),
            "Empty Duce voice credential"
        );
        Ok(key.trim_end_matches('\0').to_owned())
    }
}

type Playback = Arc<Mutex<VecDeque<i16>>>;
fn audio_streams(
    input: channel::Sender<Vec<u8>>,
    playback: Playback,
    errors: channel::Sender<String>,
) -> Result<Vec<cpal::Stream>> {
    let host = cpal::default_host();
    let mic = host
        .default_input_device()
        .context("Choose an available Windows microphone")?;
    let speaker = host
        .default_output_device()
        .context("Choose an available Windows speaker")?;
    let ic = mic.default_input_config()?;
    let oc = speaker.default_output_config()?;
    macro_rules! stream {
        ($c:ident,$f:ident,$device:ident,$arg:ident) => {
            match $c.sample_format() {
                cpal::SampleFormat::F32 => $f::<f32>(&$device, $c.into(), $arg, errors.clone()),
                cpal::SampleFormat::I16 => $f::<i16>(&$device, $c.into(), $arg, errors.clone()),
                cpal::SampleFormat::I32 => $f::<i32>(&$device, $c.into(), $arg, errors.clone()),
                cpal::SampleFormat::U16 => $f::<u16>(&$device, $c.into(), $arg, errors.clone()),
                fmt => Err(anyhow!("Unsupported Windows voice format {fmt}")),
            }
        };
    }
    let streams = vec![
        stream!(ic, capture, mic, input)?,
        stream!(oc, play, speaker, playback)?,
    ];
    for s in &streams {
        s.play()?;
    }
    Ok(streams)
}
fn capture<T: SizedSample>(
    dev: &cpal::Device,
    cfg: cpal::StreamConfig,
    tx: channel::Sender<Vec<u8>>,
    err: channel::Sender<String>,
) -> Result<cpal::Stream>
where
    f32: FromSample<T>,
{
    let (rate, ch) = (cfg.sample_rate, cfg.channels as usize);
    let mut phase = 0;
    let mut block = Vec::with_capacity(960);
    let overflow = err.clone();
    Ok(dev.build_input_stream(
        cfg,
        move |data: &[T], _| {
            for frame in data.chunks_exact(ch) {
                let mono = frame.iter().map(|s| s.to_sample::<f32>()).sum::<f32>() / ch as f32;
                phase += 24000;
                while phase >= rate {
                    phase -= rate;
                    block.extend_from_slice(&i16::from_sample(mono).to_le_bytes());
                    if block.len() == 960
                        && tx
                            .try_send(std::mem::replace(&mut block, Vec::with_capacity(960)))
                            .is_err()
                    {
                        let _ = overflow.try_send("Voice microphone queue full".into());
                    }
                }
            }
        },
        move |e| {
            let _ = err.try_send(e.to_string());
        },
        None,
    )?)
}
fn play<T: SizedSample + FromSample<i16>>(
    dev: &cpal::Device,
    cfg: cpal::StreamConfig,
    buf: Playback,
    err: channel::Sender<String>,
) -> Result<cpal::Stream> {
    let (rate, ch) = (cfg.sample_rate, cfg.channels as usize);
    let mut phase = rate;
    let mut current = 0;
    Ok(dev.build_output_stream(
        cfg,
        move |data: &mut [T], _| {
            let mut q = buf.lock().unwrap();
            for frame in data.chunks_exact_mut(ch) {
                while phase >= rate {
                    phase -= rate;
                    current = q.pop_front().unwrap_or(0);
                }
                frame.fill(T::from_sample(current));
                phase += 24000;
            }
        },
        move |e| {
            let _ = err.try_send(e.to_string());
        },
        None,
    )?)
}
async fn session(
    config: Value,
    mut commands: channel::Receiver<Value>,
    events: &mpsc::Sender<Value>,
) -> Result<()> {
    let mut req = "wss://api.openai.com/v1/live/sessions".into_client_request()?;
    req.headers_mut()
        .insert("Authorization", format!("Bearer {}", voice_key()?).parse()?);
    let (mut socket, _) = tokio::time::timeout(Duration::from_secs(20), connect_async(req))
        .await
        .context("Duce connection timed out")??;
    socket
        .send(Message::Text(
            json!({"type":"session.start","session":config})
                .to_string()
                .into(),
        ))
        .await?;
    let (mic, mut blocks) = channel::channel(32);
    let (err, mut errors) = channel::channel(1);
    let playback = Playback::default();
    let mut streams = None;
    let session_deadline = tokio::time::sleep(Duration::from_secs(20));
    tokio::pin!(session_deadline);
    loop {
        let outgoing = tokio::select! {
            _=&mut session_deadline,if streams.is_none()=>anyhow::bail!("Duce session startup timed out"),
            Some(error)=errors.recv()=>anyhow::bail!("{error}"),
            Some(block)=blocks.recv()=>Some(json!({"type":"session.input_audio.append","audio":STANDARD.encode(block)})),
            Some(command)=commands.recv()=>Some(command),
            message=socket.next()=>{
                let message=message.context("Voice session closed")??;
                if message.is_close(){anyhow::bail!("Voice session ended");}
                if message.is_text() || message.is_binary(){
                    let event:Value=serde_json::from_slice(&message.into_data())?;
                    match event["type"].as_str().unwrap_or_default(){
                        "session.started" if streams.is_none()=>{streams=Some(audio_streams(mic.clone(),playback.clone(),err.clone())?);events.send(json!({"type":"listening"}))?;}
                        "session.output_audio.delta"=>{let audio=STANDARD.decode(event["delta"].as_str().context("Missing voice audio")?)?;
                            let mut q=playback.lock().unwrap();ensure!(q.len()+audio.len()/2<=24000*30,"Voice playback queue full");
                            q.extend(audio.chunks_exact(2).map(|b|i16::from_le_bytes([b[0],b[1]])));}
                        "session.closed"|"error"=>anyhow::bail!("{}",event["error"]["message"].as_str().unwrap_or("Voice session ended")),
                        t if t.ends_with("transcript.delta") || t=="response.event"=>{events.send(event)?;}
                        _=>{}
                    }
                }
                None
            }
        };
        if let Some(event) = outgoing {
            socket.send(Message::Text(event.to_string().into())).await?;
        }
    }
}

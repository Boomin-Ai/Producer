//! Private timeline output. Count consumed stereo frames, never wall time or underrun silence.
use super::{meter::Envelope, pcm, Meter, BLOCK};
use crate::{
    audio_io::Speaker,
    nle::{playback::decoder::Process, render, Edit, Paths},
};
use anyhow::{ensure, Context, Result};
use std::{
    io::Read,
    process::Stdio,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

pub(in crate::nle) fn play(
    edit: &Edit,
    paths: &Paths,
    start: u64,
    active: impl Fn() -> bool,
    ready: impl Fn(u64) -> bool,
    position: impl Fn(u64),
    meter: &Meter,
) -> Result<()> {
    let mut speaker = Speaker::open()?;
    let mut envelope = Envelope::default();
    let mut sent = 0u64;
    let mut last = 0;
    let mut progress = Instant::now();
    let mut update = |speaker: &Speaker, sent: u64, envelope: &mut Envelope| -> Result<()> {
        let played = sent.saturating_sub(speaker.queued()? as u64);
        if played != last {
            envelope.played(played, meter);
            position(played);
            progress = Instant::now();
            last = played;
        }
        ensure!(
            progress.elapsed() < Duration::from_secs(15),
            "Timeline audio stalled"
        );
        Ok(())
    };
    let mut enqueue = |packet: Option<&[u8]>| -> Result<()> {
        update(&speaker, sent, &mut envelope)?;
        let Some(bytes) = packet else { return Ok(()) };
        while active() && !ready(sent) {
            update(&speaker, sent, &mut envelope)?;
            thread::sleep(Duration::from_millis(2));
        }
        envelope.submit(bytes);
        for f in bytes.chunks_exact(4) {
            let sample = [
                i16::from_le_bytes([f[0], f[1]]) as f32 / 32768.,
                i16::from_le_bytes([f[2], f[3]]) as f32 / 32768.,
            ];
            while !speaker.submit(sample) {
                if !active() {
                    return Ok(());
                }
                update(&speaker, sent, &mut envelope)?;
                thread::sleep(Duration::from_millis(2));
            }
            sent += 1;
        }
        Ok(())
    };
    if let Some(mix) = pcm::Mix::open(edit, paths, start, &active) {
        mix.pump(&active, &mut enqueue)?;
    } else if active() {
        let mut graph = render::command(
            edit,
            paths,
            start,
            edit.duration().saturating_sub(start),
            render::Target::Audio,
        )?;
        let mut child = Process::spawn(
            graph
                .cmd
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null()),
            &active,
        )?;
        let mut pipe = child.take_stdout().context("Missing timeline audio pipe")?;
        let (tx, rx) = mpsc::sync_channel(4);
        thread::Builder::new()
            .name("Timeline PCM".into())
            .spawn(move || loop {
                let mut block = [0; BLOCK];
                let mut n = 0;
                while n < BLOCK {
                    match pipe.read(&mut block[n..]) {
                        Ok(0) => break,
                        Ok(count) => n += count,
                        Err(e) => {
                            let _ = tx.send(Err(e));
                            return;
                        }
                    }
                }
                if n == 0 || tx.send(Ok((block, n))).is_err() {
                    break;
                }
            })?;
        while active() {
            match rx.recv_timeout(Duration::from_millis(4)) {
                Ok(packet) => {
                    let (block, n) = packet?;
                    enqueue(Some(&block[..n]))?;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => enqueue(None)?,
                Err(_) => {
                    if let Some(status) = child.try_wait()? {
                        ensure!(status.success(), "Timeline audio decode failed");
                        break;
                    }
                    enqueue(None)?;
                    thread::sleep(Duration::from_millis(2));
                }
            }
        }
    }
    while active() && speaker.queued()? > 0 {
        update(&speaker, sent, &mut envelope)?;
        thread::sleep(Duration::from_millis(2));
    }
    if active() {
        ensure!(sent > 0, "No sound decoded for timeline preview");
        update(&speaker, sent, &mut envelope)?;
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

//! Bounded, private monitoring of already-uncompressed audio. A long source
//! in-point is a byte seek, not a decode of all preceding camera packets.
use super::{BLOCK, FRAME_BYTES};
use crate::nle::{Edit, Paths};
use anyhow::Result;
use std::collections::BTreeMap;

#[path = "pcm_index.rs"]
mod pcm_index;
use pcm_index::Source;

// Work in integer sample frames. Never start an independent wall clock.
struct Span {
    input: usize,
    start: u64,
    end: u64,
    source: u64,
    fade_in: u64,
    fade_out: u64,
    gain: [f32; 2],
}

pub(super) struct Mix {
    inputs: Vec<Source>,
    spans: Vec<Span>,
    cursor: u64,
    end: u64,
}

impl Mix {
    pub(super) fn open(
        edit: &Edit,
        paths: &Paths,
        start: u64,
        active: &impl Fn() -> bool,
    ) -> Option<Self> {
        let fps = u64::from(edit.fps);
        if fps == 0 || 48000 % fps != 0 || edit.clips.len() > 256 {
            return None;
        }
        let samples = |frames: u64| frames * (48000 / fps);
        let end = edit.duration();
        let mut clips: Vec<_> = edit.clips.iter().filter(|c| edit.audible(c)).collect();
        clips.sort_by_key(|c| (c.lane, c.start));
        let mut ids = BTreeMap::new();
        let mut inputs = Vec::new();
        let mut spans = Vec::new();
        for original in clips {
            if !active() {
                return None;
            }
            let c = edit.linked_audio(original);
            if c.end() <= start || c.start >= end {
                continue;
            }
            // Keep the exact automation evaluator for keyframed audio.
            if c.transform.keys.iter().any(|k| k.property == "gainDb") {
                return None;
            }
            let input = if let Some(i) = ids.get(&original.asset) {
                *i
            } else {
                if inputs.len() >= 32 {
                    return None;
                }
                let i = inputs.len();
                inputs.push(Source::open(paths.get(&original.asset)?)?);
                ids.insert(&original.asset, i);
                i
            };
            let pan = c.transform.pan;
            let gain = 10_f64.powf(c.gain_db / 20.);
            spans.push(Span {
                input,
                start: samples(c.start),
                end: samples(c.end()),
                source: samples(c.source_in),
                fade_in: samples(c.fade_in),
                fade_out: samples(c.fade_out),
                gain: [
                    (gain * (1. - pan.max(0.))) as f32,
                    (gain * (1. + pan.min(0.))) as f32,
                ],
            });
        }
        Some(Self {
            inputs,
            spans,
            cursor: samples(start),
            end: samples(end),
        })
    }

    pub(super) fn pump(
        mut self,
        active: &impl Fn() -> bool,
        mut enqueue: impl FnMut(Option<&[u8]>) -> Result<()>,
    ) -> Result<()> {
        // 120 ms of disk I/O at a time, dispatched in the same 10 ms packets
        // as the FFmpeg path. Reuse both buffers across every cut and seek.
        const WINDOW: usize = BLOCK * 12;
        let mut bytes = vec![0; WINDOW];
        let mut mix = vec![[0f32; 2]; WINDOW / FRAME_BYTES];
        while self.cursor < self.end && active() {
            let until = self.end.min(self.cursor + mix.len() as u64);
            let frames = (until - self.cursor) as usize;
            mix[..frames].fill([0.; 2]);
            for span in &self.spans {
                let from = self.cursor.max(span.start);
                let to = until.min(span.end);
                if from >= to {
                    continue;
                }
                if !active() {
                    return Ok(());
                }
                let pcm = &mut bytes[..(to - from) as usize * FRAME_BYTES];
                self.inputs[span.input].read(span.source + (from - span.start), pcm)?;
                for (i, frame) in pcm.chunks_exact(FRAME_BYTES).enumerate() {
                    let at = from + i as u64;
                    let mut fade = 1.;
                    if at - span.start < span.fade_in {
                        fade *= (at - span.start) as f32 / span.fade_in as f32;
                    }
                    if span.end - at < span.fade_out {
                        fade *= (span.end - at) as f32 / span.fade_out as f32;
                    }
                    let out = &mut mix[(at - self.cursor) as usize];
                    for (channel, sample) in frame.chunks_exact(2).enumerate() {
                        let value = i16::from_le_bytes([sample[0], sample[1]]);
                        out[channel] += value as f32 * span.gain[channel] * fade;
                    }
                }
            }
            let output = &mut bytes[..frames * FRAME_BYTES];
            for (dest, v) in output
                .chunks_exact_mut(2)
                .zip(mix[..frames].iter().flatten())
            {
                // Sum all lanes before the saturating conversion.
                dest.copy_from_slice(&(v.round_ties_even() as i16).to_le_bytes());
            }
            for packet in output.chunks(BLOCK) {
                if !active() {
                    return Ok(());
                }
                enqueue(Some(packet))?;
            }
            self.cursor = until;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nle::Asset;
    use producer_production_contract::editorial::Clip;
    use std::path::PathBuf;

    fn fixture(path: PathBuf) -> (Edit, Paths) {
        let mut e = Edit {
            fps: 30,
            ..Default::default()
        };
        e.assets.insert(
            "a".into(),
            Asset {
                id: "a".into(),
                audio: true,
                frames: 240,
                ..Default::default()
            },
        );
        e.clips.push(Clip {
            id: "clip".into(),
            asset: "a".into(),
            lane: 1,
            start: 1,
            source_in: 2,
            duration: 5,
            ..Default::default()
        });
        (e, Paths::from([("a".into(), path)]))
    }
    fn collect(e: &Edit, paths: &Paths, at: u64) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        Mix::open(e, paths, at, &|| true)
            .unwrap()
            .pump(&|| true, |b| {
                out.extend_from_slice(b.unwrap());
                Ok(())
            })?;
        Ok(out)
    }
    fn wave() -> Vec<u8> {
        let size = 8u32 * 1600 * 4;
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + size).to_le_bytes());
        wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0\x80\xbb\0\0\x00\xee\x02\0\x04\0\x10\0data");
        wav.extend(size.to_le_bytes());
        for i in 0..8i16 {
            for _ in 0..1600 {
                wav.extend((i * 1000).to_le_bytes());
                wav.extend((-i * 1000).to_le_bytes());
            }
        }
        wav
    }

    #[test]
    fn monitor_mix_respects_position_gain_pan_fades_mute_and_cancel() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("monitor.wav");
        let wav = wave();
        std::fs::write(&path, &wav)?;
        let (mut e, paths) = fixture(path.clone());
        e.clips[0].transform.pan = 0.5;
        e.clips[0].gain_db = 20. * 0.5_f64.log10();
        e.clips[0].fade_in = 2;
        e.clips[0].fade_out = 1;
        let mut muted = e.clips[0].clone();
        muted.lane = 2;
        muted.id = "mute".into();
        muted.muted = true;
        e.clips.push(muted);
        let out = collect(&e, &paths, 0)?;
        assert_eq!(out.len(), 6 * 1600 * 4);
        assert_eq!(collect(&e, &paths, 2)?, out[2 * 1600 * 4..]);
        let left = |i: usize| i16::from_le_bytes([out[i * 4], out[i * 4 + 1]]);
        assert_eq!(left(0), 0);
        assert_eq!(left(1600), 0);
        assert_eq!(left(3200), 375);
        assert_eq!(left(4800), 1000);
        assert_eq!(&out[4800 * 4 + 2..4800 * 4 + 4], &(-2000i16).to_le_bytes());
        assert_eq!(left(8800), 750);
        let calls = std::cell::Cell::new(0);
        Mix::open(&e, &paths, 0, &|| true)
            .unwrap()
            .pump(&|| calls.get() < 1, |_| {
                calls.set(calls.get() + 1);
                Ok(())
            })?;
        assert_eq!(calls.get(), 1);
        std::fs::write(path, &wav[..100])?;
        assert!(Mix::open(&e, &paths, 0, &|| true).is_none());
        Ok(())
    }

    #[test]
    fn linked_crossfade_uses_both_source_handles_and_respects_solo() -> Result<()> {
        use producer_production_contract::editorial::{Keyframe, Transition, TransitionAlignment};
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("monitor.wav");
        std::fs::write(&path, wave())?;
        let (mut e, paths) = fixture(path);
        e.clips[0].duration = 3;
        e.clips[0].transform.pan = -1.;
        let mut incoming = e.clips[0].clone();
        incoming.id = "incoming".into();
        incoming.start = 4;
        incoming.transform.pan = 1.;
        incoming.transition = Some(Transition {
            kind: "dissolve".into(),
            frames: 2,
            alignment: TransitionAlignment::Center,
            audio_crossfade: true,
            ..Default::default()
        });
        e.clips.push(incoming);
        let mid = collect(&e, &paths, 4)?;
        // At the cut the left source is on frame 5 and the right is on 2.
        assert_eq!(&mid[..2], &2500i16.to_le_bytes());
        assert_eq!(&mid[2..4], &(-1000i16).to_le_bytes());
        assert_eq!(mid, collect(&e, &paths, 0)?[4 * 1600 * 4..]);
        e.lanes.entry(2).or_default().solo = true;
        assert!(collect(&e, &paths, 0)?.iter().all(|v| *v == 0));
        e.lanes.clear();
        e.clips[1].transform.keys.push(Keyframe {
            property: "gainDb".into(),
            at: 2,
            value: -3.,
            easing: "linear".into(),
        });
        assert!(Mix::open(&e, &paths, 0, &|| true).is_none());
        Ok(())
    }

    #[test]
    #[ignore = "requires PRODUCER_XAVC_FIXTURE and LIVE_TEST_FFMPEG"]
    fn camera_pcm_matches_ffmpeg_after_seek_and_cut() -> Result<()> {
        use crate::nle::render::{command, Target};
        let (mut e, paths) = fixture(std::env::var_os("PRODUCER_XAVC_FIXTURE").unwrap().into());
        e.clips[0].duration = 32;
        e.clips[0].fade_in = 8;
        e.clips[0].fade_out = 7;
        e.clips[0].transform.pan = -0.3;
        e.clips[0].gain_db = -2.;
        let mut second = e.clips[0].clone();
        second.id = "second".into();
        second.start = 33;
        second.source_in = 83;
        e.clips.push(second);
        // Use a single continuous render as the reference timeline. A new
        // FFmpeg input seek for every test would also change the reference.
        let reference = command(&e, &paths, 0, e.duration(), Target::Audio)?.output()?;
        assert!(
            reference.status.success(),
            "{}",
            String::from_utf8_lossy(&reference.stderr)
        );
        for seek in [0, 5, 32, 42] {
            let actual = collect(&e, &paths, seek)?;
            let first = seek * 48_000 / u64::from(e.fps);
            let expected = &reference.stdout[first as usize * FRAME_BYTES..];
            assert_eq!(expected.len(), actual.len());
            let partial = command(&e, &paths, seek, e.duration()-seek, Target::Audio)?.output()?;
            assert!(partial.status.success());
            assert_eq!(partial.stdout.len(), expected.len());
            assert!(partial.stdout.chunks_exact(2).zip(expected.chunks_exact(2)).all(|(a,b)|
                i16::from_le_bytes([a[0],a[1]]).abs_diff(i16::from_le_bytes([b[0],b[1]])) <= 1),
                "FFmpeg seek diverged from continuous render at frame {seek}");
            let samples = |b: &[u8]| i16::from_le_bytes([b[0], b[1]]);
            for (i, (a, b)) in actual
                .chunks_exact(2)
                .zip(expected.chunks_exact(2))
                .enumerate()
            {
                assert!(
                    samples(a).abs_diff(samples(b)) <= 1,
                    "seek {seek}, sample {}, channel {}: {} vs {}",
                    first + i as u64 / 2,
                    i % 2,
                    samples(a),
                    samples(b)
                );
            }
        }
        Ok(())
    }
}

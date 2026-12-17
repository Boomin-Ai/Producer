//! Bounded, private monitoring of already-uncompressed audio. A long source
//! in-point is a byte seek, not a decode of all preceding camera packets.
use super::{BLOCK, FRAME_BYTES};
use crate::nle::{Edit, Paths};
use anyhow::Result;
use producer_production_contract::editorial::{FadeCurve, Keyframe};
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
    in_curve: FadeCurve,
    out_curve: FadeCurve,
    gain: [f32; 2],
    envelope: Vec<Keyframe>,
}

impl Span {
    // The keys and source position are both counted in 48 kHz samples.
    // Hold end values just like editorial::Transform::sample and export.
    fn level(&self, at: u64) -> f32 {
        let i = self.envelope.partition_point(|k| k.at <= at);
        let db = if i == 0 {
            self.envelope[0].value
        } else if let Some(next) = self.envelope.get(i) {
            let prev = &self.envelope[i - 1];
            let t = (at - prev.at) as f64 / (next.at - prev.at) as f64;
            prev.value + (next.value - prev.value) * prev.interpolate(t)
        } else {
            self.envelope[i - 1].value
        };
        10f64.powf(db / 20.) as f32
    }
}

pub(super) struct Mix {
    inputs: Vec<Source>,
    spans: Vec<Span>,
    gain_step: u64,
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
        Self::open_until(edit, paths, start, edit.duration(), active)
    }

    pub(super) fn open_until(
        edit: &Edit,
        paths: &Paths,
        start: u64,
        end: u64,
        active: &impl Fn() -> bool,
    ) -> Option<Self> {
        let fps = u64::from(edit.fps);
        if fps == 0 || 48000 % fps != 0 || edit.clips.len() > 256 {
            return None;
        }
        let samples = |frames: u64| frames * (48000 / fps);
        let end = end.min(edit.duration());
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
            let mut envelope = c.transform.keys.iter()
                .filter(|k| k.property == "gainDb")
                .cloned().collect::<Vec<_>>();
            for point in &mut envelope {
                point.at = samples(point.at);
            }
            envelope.sort_unstable_by_key(|k| k.at);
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
            let gain = if envelope.is_empty() { 10_f64.powf(c.gain_db / 20.) } else { 1. };
            spans.push(Span {
                input,
                envelope,
                start: samples(c.start),
                end: samples(c.end()),
                source: samples(c.source_in),
                fade_in: samples(c.fade_in),
                fade_out: samples(c.fade_out),
                in_curve: c.transform.fade_in_curve,
                out_curve: c.transform.fade_out_curve,
                gain: [
                    (gain * (1. - pan.max(0.))) as f32,
                    (gain * (1. + pan.min(0.))) as f32,
                ],
            });
        }
        Some(Self {
            inputs,
            spans,
            gain_step: crate::nle::render::gain_step(edit.fps),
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
                let mut level = 1.;
                let mut next = if span.envelope.is_empty() { to } else { from };
                for (i, frame) in pcm.chunks_exact(FRAME_BYTES).enumerate() {
                    let at = from + i as u64;
                    if at == next {
                        let sample = span.source + at - span.start;
                        let phase = sample % self.gain_step;
                        level = span.level(sample - phase);
                        next = at + self.gain_step - phase;
                    }
                    let mut fade = level;
                    if at - span.start < span.fade_in {
                        fade *= span.in_curve.at((at - span.start) as f32 / span.fade_in as f32);
                    }
                    if span.end - at < span.fade_out {
                        fade *= span.out_curve.at((span.end - at) as f32 / span.fade_out as f32);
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
    fn short_scrub_mix_matches_the_playback_window_and_ignores_later_offline_media() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("scrub.wav");
        std::fs::write(&path, wave())?;
        let (mut doc, paths) = fixture(path);
        let playback = collect(&doc, &paths, 0)?;
        let mut missing = doc.assets["a"].clone();
        missing.id = "missing".into();
        doc.assets.insert("missing".into(), missing);
        doc.clips.push(Clip {
            id: "later".into(), asset: "missing".into(), lane: 1, start: 6, duration: 3,
            ..Default::default()
        });
        let mut sample = Vec::new();
        Mix::open_until(&doc, &paths, 2, 5, &|| true)
            .unwrap()
            .pump(&|| true, |block| {
                sample.extend_from_slice(block.unwrap());
                Ok(())
            })?;
        assert_eq!(sample, playback[2 * 1600 * 4..5 * 1600 * 4]);
        Ok(())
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
        use producer_production_contract::editorial::{Transition, TransitionAlignment};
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
        let keyed = collect(&e, &paths, 4)?;
        assert_eq!(&keyed[..2], &2500i16.to_le_bytes());
        assert_eq!(&keyed[2..4], &(-708i16).to_le_bytes());
        assert_eq!(keyed, collect(&e, &paths, 0)?[4 * 1600 * 4..]);
        Ok(())
    }

    #[test]
    fn cubic_gain_and_shaped_fades_are_stable_during_scrub() -> Result<()> {
        use producer_production_contract::editorial::put_key;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("envelope.wav");
        std::fs::write(&path, wave())?;
        let (mut e, paths) = fixture(path);
        let c = &mut e.clips[0];
        c.fade_in = 2;
        c.fade_out = 2;
        c.transform.fade_in_curve = FadeCurve::Power;
        c.transform.fade_out_curve = FadeCurve::Smooth;
        put_key(&mut c.transform.keys, "gainDb", 2, -12.);
        put_key(&mut c.transform.keys, "gainDb", 6, 0.);
        c.transform.keys[0].easing = "bezier-000-000".into();
        let mix = collect(&e, &paths, 0)?;
        for (at, level, db) in [(2usize, std::f64::consts::FRAC_1_SQRT_2, -11.8125),
                                (3, 1., -10.5), (5, 0.5, 0.)] {
            let start = at * 1600 * 4;
            let sample = i16::from_le_bytes([mix[start], mix[start+1]]);
            let expected = ((at+1) as f64 * 1000. * level * 10f64.powf(db/20.)).round() as i16;
            assert!((sample-expected).abs() <= 1);
            assert_eq!(collect(&e, &paths, at as u64)?, mix[start..]);
        }
        for fps in [24, 25, 30, 48, 50, 60] {
            let step = crate::nle::render::gain_step(fps);
            assert_eq!(48_000 / fps as u64 % step, 0);
        }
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

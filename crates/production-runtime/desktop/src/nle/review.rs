//! One-request visual evidence for Assistant. The provider cannot specify a
//! path or seek to an arbitrary source position. Never sample live surfaces.
use super::*;
use anyhow::{ensure, Context};
use base64::{engine::general_purpose::STANDARD, Engine};
use image::{codecs::jpeg::JpegEncoder, DynamicImage, Rgb, RgbImage};
use serde_json::{json, Value};
use std::{collections::BTreeSet, sync::atomic::AtomicBool};

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Approval {
    project: String,
    timeline: String,
    revision: u64,
    at: u64,
    source: Option<(String, u64)>,
}

impl Approval {
    pub fn capture(session: &Session) -> Self {
        let source = session
            .source_id()
            .map(|id| (id.to_owned(), session.position))
            .or_else(|| {
                let id = session.selected.as_ref()?;
                let clip = session.edit.clips.iter().find(|c| &c.id == id)?;
                let offset = session
                    .position
                    .saturating_sub(clip.start)
                    .min(clip.duration.saturating_sub(1));
                Some((clip.asset.clone(), clip.source_in + offset))
            });
        Self {
            project: session.project_id().to_owned(),
            timeline: session.timeline_id().to_owned(),
            revision: session.edit.revision,
            at: session
                .timeline_position()
                .min(session.edit.duration().saturating_sub(1)),
            source,
        }
    }

    pub fn label(&self) -> String {
        if self.source.is_some() {
            format!(
                "Timeline frame {} ±1 in both layouts, selected source thumbnail and matching draft frames",
                self.at
            )
        } else {
            format!(
                "Frame {} ±1 in both layouts and matching draft frames",
                self.at
            )
        }
    }
}

pub(crate) struct Frames {
    at: u64,
    paths: Arc<Paths>,
    source: Option<(String, u64, Arc<[u8]>)>,
    approved: BTreeSet<(String, u64)>,
    seen: [AtomicBool; 2],
}

fn range(edit: &Edit, at: u64) -> std::ops::Range<u64> {
    at.saturating_sub(1)..at.saturating_add(2).min(edit.duration())
}

fn inputs(edit: &Edit, at: u64) -> BTreeSet<(String, u64)> {
    let mut allowed = BTreeSet::new();
    for frame in range(edit, at) {
        for c in &edit.clips {
            if edit.visible(c)
                && c.picture_start() <= frame
                && frame < c.end() + render::tail(edit, c)
            {
                allowed.insert((c.asset.clone(), c.picture_source(frame)));
            }
        }
    }
    allowed
}

impl Session {
    pub(crate) fn review_frames(&self, approval: Approval) -> Option<Frames> {
        if approval != Approval::capture(self) || self.review.is_some() {
            return None;
        }
        let source = approval.source.and_then(|(id, frame)| {
            let map = self.thumbs.get(&id)?;
            let (&actual, data) = map
                .range(..=frame)
                .next_back()
                .or_else(|| map.first_key_value())?;
            Some((id, actual, data.clone()))
        });
        Some(Frames {
            at: approval.at,
            paths: self.paths.clone(),
            source,
            approved: inputs(&self.edit, approval.at),
            seen: Default::default(),
        })
    }

    pub(crate) fn timeline_diagnostics(&self) -> Value {
        let (meter, hold) = self.preview_meter();
        let read = |v: &AtomicU64| v.load(Ordering::Relaxed);
        let stats = &self.player.stats;
        json!({
            "currentPrivatePlayback":self.playing, "sourceAudition":self.source_preview(),
            "quality":self.preview_quality(), "levelDbfsLR":meter, "peakHoldDbfsLR":hold,
            "presentedFrames":read(&stats.presented),"skippedFrames":read(&stats.skipped),
            "lateFrames":read(&stats.late_frames),"renderMs":read(&stats.render_ms),
            "audioClock":stats.audio_clock.load(Ordering::Relaxed),
            "offlineAssets":self.edit.assets.keys().filter(|id| !self.paths.contains_key(*id)).take(64).collect::<Vec<_>>()
        })
    }
}

fn attach(parts: &mut Vec<Value>, tag: Value, picture: &DynamicImage) -> Result<()> {
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 82).encode_image(picture)?;
    ensure!(jpeg.len() <= 180_000, "Preview frame too large");
    parts.push(json!({"type":"input_text","text":tag.to_string()}));
    parts.push(json!({"type":"input_image","detail":"low",
        "image_url":format!("data:image/jpeg;base64,{}", STANDARD.encode(jpeg))}));
    Ok(())
}

// Review thumbnails use the same NV12 graph as private playback. This is a
// bounded visual check, never a source for color grading or export.
fn thumbnail(bytes: &[u8], w: usize, h: usize) -> (DynamicImage, bool) {
    let mut image = RgbImage::new((w / 2) as u32, (h / 2) as u32);
    let mut max_luma = 0;
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let i = y as usize * 2 * w + x as usize * 2;
        let j = w * h + y as usize * w + x as usize * 2;
        let lum = (u16::from(bytes[i])
            + u16::from(bytes[i + 1])
            + u16::from(bytes[i + w])
            + u16::from(bytes[i + w + 1])) as i32
            / 4;
        max_luma = max_luma.max(lum);
        let v = bytes[j + 1] as i32 - 128;
        let u = bytes[j] as i32 - 128;
        let y = 298 * (lum - 16);
        let channel = |v: i32| ((v + 128) >> 8).clamp(0, 255) as u8;
        *pixel = Rgb([
            channel(y + 459 * v),
            channel(y - 55 * u - 136 * v),
            channel(y + 541 * u),
        ]);
    }
    (DynamicImage::ImageRgb8(image), max_luma < 22)
}

impl Frames {
    pub fn anchor(&self) -> u64 {
        self.at
    }
    pub fn inspect(
        &self,
        edit: &Edit,
        draft: bool,
        active: impl Fn() -> bool,
    ) -> Result<Vec<Value>> {
        ensure!(
            inputs(edit, self.at).is_subset(&self.approved),
            "This edit changes the source frames at the approved time. Review it locally."
        );
        ensure!(
            !self.seen[usize::from(draft)].swap(true, Ordering::Relaxed),
            "The approved frames were already inspected this turn."
        );
        let mut parts = Vec::new();
        if !draft {
            if let Some((id, at, bytes)) = &self.source {
                if let Ok(image) = image::load_from_memory(bytes) {
                    attach(
                        &mut parts,
                        json!({"sourceThumbnail":id,"approximateSourceFrame":at}),
                        &image.thumbnail(320, 320),
                    )?;
                }
            }
        }
        let frames = range(edit, self.at);
        if !frames.is_empty() {
            for portrait in [false, true] {
                let (w, h) = render::size(portrait, false);
                let stride = w * h * 3 / 2;
                let count = frames.end - frames.start;
                let limit = stride * count as usize;
                let mut graph = render::command(
                    edit,
                    &self.paths,
                    frames.start,
                    count,
                    render::Target::Picture(portrait),
                )
                .map_err(|_| anyhow::anyhow!("Media unavailable for private frame review."))?;
                let raw = analysis::run(&mut graph, 10, &active, move |reader| {
                    analysis::bounded(reader, limit)
                })
                .filter(|v| v.len() == limit)
                .context("Could not render private frames, check media links.")?;
                for (index, bytes) in raw.chunks_exact(stride).enumerate() {
                    let (image, near_black) = thumbnail(bytes, w, h);
                    attach(
                        &mut parts,
                        json!({"timelineFrame":frames.start+index as u64,
                        "portrait":portrait,"draft":draft,"nearBlack":near_black}),
                        &image,
                    )?;
                }
            }
        }
        Ok(parts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use producer_production_contract::editorial::Clip;
    #[test]
    fn proposed_frames_cannot_expand_approval_by_slipping_or_inserting_media() {
        let mut e = Edit::default();
        e.assets.insert(
            "test".into(),
            Asset {
                id: "test".into(),
                video: true,
                ..Default::default()
            },
        );
        e.clips.push(Clip {
            id: "c".into(),
            lane: 1,
            asset: "test".into(),
            source_in: 80,
            start: 0,
            duration: 100,
            ..Default::default()
        });
        let approved = inputs(&e, 22);
        assert_eq!(approved.len(), 3);
        e.clips[0].grade.exposure = 1.;
        assert!(inputs(&e, 22).is_subset(&approved));
        e.clips[0].source_in += 1;
        assert!(!inputs(&e, 22).is_subset(&approved));
    }

    #[test]
    fn blank_detection_and_jpeg_exclude_media_paths() {
        let mut frame = vec![16; 16];
        frame.extend([128; 8]);
        let (image, black) = thumbnail(&frame, 4, 4);
        assert!(black);
        let mut out = Vec::new();
        attach(&mut out, json!({"timelineFrame":1}), &image).unwrap();
        assert!(out[1]["image_url"]
            .as_str()
            .unwrap()
            .starts_with("data:image/jpeg;base64,"));
        frame[0] = 234;
        assert!(!thumbnail(&frame, 4, 4).1);
    }
}

#[test]
#[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG, local synthetic footage only"]
fn private_frame_review_renders_three_frames_in_two_orientations() -> Result<()> {
    use producer_production_contract::editorial::Title;
    let mut session = Session::default();
    let mut edit = Edit::default();
    edit.titles.push(Title {
        id: "test-title".into(),
        text: "Frame review".into(),
        duration: 30,
        ..Default::default()
    });
    edit.validate().map_err(anyhow::Error::msg)?;
    session.edit = Arc::new(edit);
    session.position = 15;
    let frames = session.review_frames(Approval::capture(&session)).unwrap();
    for is_draft in [false, true] {
        let mut sample = (*session.edit).clone();
        if is_draft {
            sample.titles[0].text = "Edited title".into();
        }
        let parts = frames.inspect(&sample, is_draft, || true)?;
        assert_eq!(parts.len(), 12);
        for (i, pair) in parts.chunks_exact(2).enumerate() {
            let tag: Value = serde_json::from_str(pair[0]["text"].as_str().unwrap())?;
            assert_eq!(tag["timelineFrame"], 14 + i % 3);
            assert_eq!(tag["portrait"], i >= 3);
            assert_eq!(tag["draft"], is_draft);
            assert_eq!(tag["nearBlack"], false);
            assert!(pair[1]["image_url"]
                .as_str()
                .unwrap()
                .starts_with("data:image/jpeg;base64,"));
        }
    }
    Ok(())
}

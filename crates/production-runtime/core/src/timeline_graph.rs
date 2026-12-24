//! Immutable projection of a validated editorial tab. The document owns all
//! render and mix parameters. This index only compiles timing and routing.
//! Reuse the index across frames and unchanged fragments across transactions.
use crate::contract::{
    editorial::{property_registry, Edit, GraphId},
    Time,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, ops::Range, sync::Arc};

pub const SAMPLE_RATE: u64 = 48_000;

/// Floor a single absolute timestamp once. Never accumulate frame deltas.
pub fn samples(frame: u64, fps: u32) -> u64 {
    (u128::from(frame) * u128::from(SAMPLE_RATE) / u128::from(fps.max(1))).min(u128::from(u64::MAX))
        as u64
}

#[derive(Debug, PartialEq)]
enum Fragment {
    Block {
        segment: String,
        duration: u64,
        cues: Vec<(u64, u64)>,
    },
    Media {
        asset: String,
        source_in: u64,
        picture: Range<u64>,
        audio: Range<u64>,
    },
    Overlay {
        design: String,
        offset: i64,
        native: bool,
        inputs: Vec<String>,
        layers: Vec<GraphId>,
    },
}

struct Span {
    id: GraphId,
    start: u64,
    end: u64,
    part: Arc<Fragment>,
}
pub struct TimelineGraph {
    source: Arc<Edit>,
    blocks: Vec<Span>,
    layers: Vec<Span>,
    reused: usize,
    duration: u64,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Shot<'a> {
    pub index: usize,
    pub target: &'a GraphId,
    pub segment: &'a str,
    pub local: u64,
    pub ticks: u64,
    pub cue_ms: Option<u64>,
}
impl TimelineGraph {
    pub fn matches(&self, edit: &Arc<Edit>) -> bool {
        Arc::ptr_eq(edit, &self.source)
    }

    /// Snapshot identity fences tabs, unsaved changes and undo, even when two
    /// edits happen to carry the same revision number.
    pub fn current(cache: &mut Option<Self>, edit: &Arc<Edit>) {
        if cache.as_ref().is_none_or(|g| !g.matches(edit)) {
            *cache = Some(Self::compile(edit, cache.as_ref()));
        }
    }

    pub fn compile(edit: &Arc<Edit>, previous: Option<&Self>) -> Self {
        let previous = previous.filter(|old| old.source.fps == edit.fps);
        let old: BTreeMap<_, _> = previous
            .into_iter()
            .flat_map(|g| g.blocks.iter().chain(&g.layers))
            .map(|s| (&s.id, &s.part))
            .collect();
        let mut reused = 0;
        let mut bind = |id: GraphId, start: u64, end: u64, value: Fragment| {
            let part = if let Some(p) = old.get(&id).filter(|p| p.as_ref() == &value) {
                reused += 1;
                Arc::clone(p)
            } else {
                Arc::new(value)
            };
            Span {
                id,
                start,
                end,
                part,
            }
        };
        let mut blocks = vec![];
        if let Some(run) = &edit.show_run {
            let mut start = 0u64;
            for (b, id) in run.segments.iter().zip(run.occurrence_ids()) {
                let end = start.saturating_add(b.duration);
                blocks.push(bind(
                    GraphId::Occurrence(id),
                    start,
                    end,
                    Fragment::Block {
                        segment: b.segment.clone(),
                        duration: b.duration,
                        cues: b.cues.iter().map(|(&at, &ms)| (at, ms)).collect(),
                    },
                ));
                start = end;
            }
        }
        let mut layers = Vec::with_capacity(edit.clips.len() + edit.titles.len());
        // Index transitions once rather than searching every lane per clip.
        let incoming: BTreeMap<_, _> = edit
            .clips
            .iter()
            .filter_map(|c| c.transition.as_ref().map(|t| ((c.lane, c.start), t)))
            .collect();
        for clip in &edit.clips {
            let outgoing = incoming.get(&(clip.lane, clip.end())).copied();
            let linked = clip.linked_audio(outgoing);
            let picture = if edit.visible(clip) {
                clip.picture_start()..clip.end().saturating_add(outgoing.map_or(0, |t| t.after()))
            } else {
                0..0
            };
            let audio = if edit.audible(clip) {
                linked.start..linked.end()
            } else {
                0..0
            };
            layers.push(bind(
                GraphId::Clip(clip.id.clone()),
                clip.start,
                clip.end(),
                Fragment::Media {
                    asset: clip.asset.clone(),
                    source_in: clip.source_in,
                    picture,
                    audio,
                },
            ));
        }
        for t in &edit.titles {
            let m = t.style.motion.as_ref();
            let composition = m.and_then(|v| v.composition.as_ref());
            layers.push(bind(
                GraphId::Title(t.id.clone()),
                t.start,
                t.end(),
                Fragment::Overlay {
                    design: m.map_or(&t.kind, |v| &v.design).clone(),
                    offset: m.map_or(0, |v| v.offset),
                    native: composition.is_some(),
                    inputs: m.map(|v| v.inputs.clone()).unwrap_or_default(),
                    layers: composition
                        .into_iter()
                        .flat_map(|c| &c.layers)
                        .map(|l| GraphId::Layer {
                            title: t.id.clone(),
                            layer: l.id.clone(),
                        })
                        .collect(),
                },
            ));
        }
        Self {
            source: edit.clone(),
            blocks,
            layers,
            reused,
            duration: edit.duration(),
        }
    }
    pub fn duration(&self) -> u64 {
        self.duration
    }
    /// Inverse of the absolute frame-to-sample mapping. Program telemetry
    /// arrives as seconds derived from integer audio ticks.
    pub fn frame_from_seconds(&self, seconds: f64) -> u64 {
        let ticks = (seconds * SAMPLE_RATE as f64).round() as u64;
        (((u128::from(ticks) + 1) * u128::from(self.source.fps) - 1) / u128::from(SAMPLE_RATE))
            as u64
    }
    pub fn start(&self, index: usize) -> Option<u64> {
        self.blocks.get(index).map(|s| s.start)
    }
    pub fn shot(&self, frame: u64) -> Option<Shot<'_>> {
        let index = self.blocks.partition_point(|s| s.end <= frame);
        let span = self.blocks.get(index)?;
        let Fragment::Block { segment, cues, .. } = span.part.as_ref() else {
            return None;
        };
        let local = frame - span.start;
        let i = cues.partition_point(|&(at, _)| at <= local);
        Some(Shot {
            index,
            target: &span.id,
            segment,
            local,
            ticks: samples(local, self.source.fps),
            cue_ms: i.checked_sub(1).map(|n| cues[n].1),
        })
    }

    /// The private viewer routes a picture or title instead of the set when a
    /// covering source is active. A linked native stage owns its composition.
    pub fn covered(&self, frame: u64) -> bool {
        self.layers.iter().any(|s| match s.part.as_ref() {
            Fragment::Media { picture, .. } => picture.contains(&frame),
            Fragment::Overlay { native, .. } => {
                (!*native || !self.blocks.is_empty()) && (s.start..s.end).contains(&frame)
            }
            _ => false,
        })
    }

    /// On-demand inspection only. No serialization on the playback path.
    pub fn inspect(&self, frame: u64) -> Value {
        let edit = &self.source;
        let at = frame.min(self.duration.saturating_sub(1));
        let show = self.shot(at).map(|shot| {
            json!({"target":shot.target,"index":shot.index,
            "segment":shot.segment,"local":shot.local,"ticks":shot.ticks,"cueMs":shot.cue_ms})
        });
        let nodes:Vec<_>=self.blocks.iter().chain(&self.layers).map(|s|{
            let mut out=json!({"target":s.id,"start":s.start,"duration":s.end-s.start});
            match s.part.as_ref(){
                Fragment::Block{segment,..}=>out["segment"]=json!(segment),
                Fragment::Media{asset,source_in,picture,audio}=>{
                    out["asset"]=json!(asset);
                    if picture.contains(&at) || audio.contains(&at) {
                        let source=source_in.saturating_add(at).saturating_sub(s.start);
                        out["active"]=json!({"picture":picture.contains(&at),"audio":audio.contains(&at),
                            "sourceFrame":source,"sourceSample":samples(source,edit.fps)});
                    }
                }
                Fragment::Overlay{design,offset,inputs,layers,..}=>{
                    out["design"]=json!(design);
                    out["inputs"]=json!(inputs);
                    out["layers"]=json!(layers);
                    if (s.start..s.end).contains(&at) {
                        out["active"]=json!({"local":at-s.start,"sourceFrame":(at-s.start) as i64 + offset});
                    }
                }
            }
            out
        }).collect();
        json!({"registry":property_registry(),"nodes":nodes,"reusedTimingFragments":self.reused,
              "duration":self.duration,"fps":edit.fps,"frame":at,"sampleRate":SAMPLE_RATE,
              "time":Time::try_ratio(i128::from(at),i128::from(edit.fps)),
              "sample":samples(at,edit.fps),"shot":show,"covered":self.covered(at)})
    }
}

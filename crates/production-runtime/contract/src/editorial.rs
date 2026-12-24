//! Private, revisioned editing transactions. Authoring, monitoring and
//! adopting an edit on Program are separate operations.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

mod animation;
mod creative;
mod graph;
pub use graph::*;
mod composition;
mod plate;
mod transition;
pub use animation::*;
pub use creative::*;
pub use composition::*;
pub use plate::*;
pub use transition::*;

pub const VERSION: &str = "producer.editorial/1";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Edit {
    pub revision: u64,
    pub fps: u32,
    pub assets: BTreeMap<String, Asset>,
    pub clips: Vec<Clip>,
    /// Local show references. Timing is in editorial frames just like clips.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_run: Option<ShowRun>,
    #[serde(default)]
    pub titles: Vec<Title>,
    /// Disjoint linked selections. IDs refer to clips or timed overlays in this edit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<Vec<String>>,
    #[serde(default)]
    pub lanes: BTreeMap<i32, Lane>,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Asset {
    pub id: String,
    pub name: String,
    pub hash: String,
    pub frames: u64,
    pub video: bool,
    pub audio: bool,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub words: Vec<Word>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Word {
    pub text: String,
    pub start: u64,
    pub end: u64,
}

/// Independent, timed plain text. Coordinates specify the center in each
/// view. Size is a fraction of the output's height.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Title {
    #[schemars(regex(pattern = "^[a-z][a-z0-9-]{0,63}$"))]
    pub id: String,
    #[schemars(length(min = 1, max = 512))]
    pub text: String,
    pub start: u64,
    #[schemars(range(min = 1))]
    pub duration: u64,
    #[serde(default = "Title::kind")]
    #[schemars(extend("enum" = ["caption","title","adjustment"]))]
    pub kind: String,
    #[serde(default = "Title::x")]
    #[schemars(range(min = 0.0, max = 1.0))]
    pub x: f64,
    #[serde(default = "Title::y")]
    #[schemars(range(min = 0.0, max = 1.0))]
    pub y: f64,
    #[serde(default = "Title::size")]
    #[schemars(range(min = 0.01, max = 0.30))]
    pub size: f64,
    #[serde(default = "Title::color")]
    #[schemars(regex(pattern = "^#[0-9a-fA-F]{6}$"))]
    pub color: String,
    #[serde(default = "Title::background")]
    pub background: bool,
    #[serde(default, skip_serializing_if = "creative::is_default")]
    pub style: TextStyle,
}

impl Title {
    fn kind() -> String {
        "caption".into()
    }
    fn x() -> f64 {
        0.5
    }
    fn y() -> f64 {
        0.82
    }
    fn size() -> f64 {
        0.05
    }
    fn color() -> String {
        "#ffffff".into()
    }
    fn background() -> bool {
        true
    }

    pub fn end(&self) -> u64 {
        self.start.saturating_add(self.duration)
    }

    fn validate(&self, max_frames: u64) -> Result<(), String> {
        if self.duration == 0 || self.end() > max_frames {
            return Err(format!("Invalid title range for {}", self.id));
        }
        if self.style.motion.as_ref().is_some_and(|m|!m.valid_for(self)) {
            return Err(format!("Invalid Motion layers, keys, input bindings or camera in {}",self.id));
        }
        if !matches!(self.kind.as_str(), "caption" | "title" | "adjustment")
            || !self.style_valid()
            || self.text.len() > 512
            || self.text.split('\n').count() > 3
            || !self.text.split('\n').all(|line| label(line, 512))
        {
            return Err(format!(
                "Use one to three nonempty lines of plain text for {}",
                self.id
            ));
        }
        if !(0.0..=1.0).contains(&self.x)
            || !(0.0..=1.0).contains(&self.y)
            || !(0.01..=0.30).contains(&self.size)
            || !crate::validate::color(&self.color)
        {
            return Err(format!(
                "Invalid title placement, size or color for {}",
                self.id
            ));
        }
        Ok(())
    }
}

impl Default for Title {
    fn default() -> Self {
        Self {
            id: String::new(),
            text: String::new(),
            start: 0,
            duration: 0,
            kind: Self::kind(),
            x: Self::x(),
            y: Self::y(),
            size: Self::size(),
            color: Self::color(),
            background: Self::background(),
            style: TextStyle::default(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase", default)]
pub struct Clip {
    pub id: String,
    pub asset: String,
    pub start: u64,
    pub source_in: u64,
    pub duration: u64,
    pub lane: i32,
    pub muted: bool,
    pub gain_db: f64,
    pub fade_in: u64,
    pub fade_out: u64,
    pub video_in: u64,
    pub video_out: u64,
    pub crop: Crop,
    pub portrait: Option<Crop>,
    pub grade: Grade,
    #[serde(default, skip_serializing_if = "creative::is_default")]
    pub transform: Transform,
    pub transition: Option<Transition>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Crop {
    #[schemars(range(min = 0.0, max = 0.99))]
    pub x: f64,
    #[schemars(range(min = 0.0, max = 0.99))]
    pub y: f64,
    #[schemars(range(min = 0.01, max = 1.0))]
    pub w: f64,
    #[schemars(range(min = 0.01, max = 1.0))]
    pub h: f64,
}
impl Default for Crop {
    fn default() -> Self {
        Self {
            x: 0.,
            y: 0.,
            w: 1.,
            h: 1.,
        }
    }
}

/// Normalized input/output pairs. Empty channels are identity. Nonempty
/// channels run from x=0 to x=1 with strictly increasing input levels.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct Curves {
    #[schemars(length(max = 16))]
    pub luma: Vec<[f64; 2]>,
    #[schemars(length(max = 16))]
    pub red: Vec<[f64; 2]>,
    #[schemars(length(max = 16))]
    pub green: Vec<[f64; 2]>,
    #[schemars(length(max = 16))]
    pub blue: Vec<[f64; 2]>,
}
impl Curves {
    fn valid(&self) -> bool {
        [&self.luma, &self.red, &self.green, &self.blue].into_iter().all(|points| {
            points.is_empty() || ((2..=16).contains(&points.len())
                && points[0][0] == 0. && points.last().unwrap()[0] == 1.
                && points.iter().flatten().all(|x| (0.0..=1.0).contains(x))
                && points.windows(2).all(|p| p[1][0] - p[0][0] >= 1. / 1024.))
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase", default)]
pub struct Grade {
    #[serde(skip_serializing_if = "creative::is_default")]
    pub curves: Curves,
    #[schemars(range(min = -4.0, max = 4.0))]
    pub exposure: f64,
    #[schemars(range(min = -1.0, max = 1.0))]
    pub contrast: f64,
    #[schemars(range(min = -1.0, max = 1.0))]
    pub saturation: f64,
    #[schemars(range(min = -1.0, max = 1.0))]
    pub warmth: f64,
    #[schemars(range(min = -1.0, max = 1.0))]
    pub tint: f64,
    pub shadows: [f64; 3],
    pub midtones: [f64; 3],
    pub highlights: [f64; 3],
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Transition {
    #[serde(default, skip_serializing_if = "creative::is_default")]
    pub alignment: TransitionAlignment,
    #[serde(default, skip_serializing_if = "creative::is_default")]
    pub audio_crossfade: bool,
    #[serde(default, skip_serializing_if = "creative::is_default")]
    pub direction: WipeDirection,
    #[serde(default, skip_serializing_if = "creative::is_default")]
    pub curve: TransitionCurve,
    #[schemars(extend("enum" = ["dissolve","wipe","dip","slide","zoom","flash","blur"]))]
    pub kind: String,
    #[schemars(range(min = 1))]
    pub frames: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "op",
    deny_unknown_fields,
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Op {
    /// Address one named timeline object without replacing its other properties.
    Property { target: GraphId, change: GraphChange },
    /// Create or replace a timed title, caption or adjustment layer by ID.
    Title {
        value: Title,
    },
    /// Remove a timed graphic or adjustment layer, preserving source media and timings.
    DeleteTitle {
        id: String,
    },
    Rename {
        #[schemars(length(min = 1, max = 256))]
        name: String,
    },
    /// Delete the unlocked lane and its items as a single undoable edit.
    DeleteLane { lane: i32 },
    /// Replaces lane flags. Fields left out reset to false.
    Lane {
        lane: i32,
        value: Lane,
    },
    /// Move an adjacent pair's shared cut to the absolute timeline frame.
    Roll {
        left: String,
        right: String,
        at: u64,
    },
    /// Clear the independent portrait crop and inherit the common framing.
    LinkCrop {
        id: String,
    },
    /// Place registered media on V1..V8 (1..8) with linked sound or A1..A8 (-1..-8) for audio only.
    Insert {
        #[schemars(regex(pattern = "^[a-z][a-z0-9-]{0,63}$"))]
        id: String,
        asset: String,
        start: u64,
        #[serde(default)]
        source_in: u64,
        #[schemars(range(min = 1))]
        duration: u64,
        lane: i32,
    },
    /// At an interior absolute timeline frame. Give the tail a new clip ID.
    Split {
        id: String,
        at: u64,
        #[schemars(regex(pattern = "^[a-z][a-z0-9-]{0,63}$"))]
        right: String,
    },
    Trim {
        id: String,
        start: u64,
        source_in: u64,
        #[schemars(range(min = 1))]
        duration: u64,
    },
    Move {
        id: String,
        start: u64,
        lane: i32,
    },
    /// Ripple closes the gap only on the edited lane.
    Delete {
        id: String,
        #[serde(default)]
        ripple: bool,
    },
    /// Normalized source rectangle within the image. Set portrait true to override that view.
    Crop {
        id: String,
        value: Crop,
        #[serde(default)]
        portrait: bool,
    },
    /// Replace the full grade. Wheel values are RGB offsets from -1 to +1.
    /// Replace motion, source-relative curves, balance and the clip effect stack.
    Transform {
        id: String,
        value: Transform,
    },
    Grade {
        id: String,
        value: Grade,
    },
    Audio {
        id: String,
        #[schemars(range(min = -96.0, max = 24.0))]
        gain_db: f64,
        muted: bool,
    },
    /// Audio fadeIn/fadeOut and videoIn/videoOut count frames. Each pair must fit the clip.
    Fades {
        id: String,
        fade_in: u64,
        fade_out: u64,
        video_in: u64,
        video_out: u64,
    },
    /// Incoming clip ID. Requires contiguous outgoing media with spare tail frames. Null clears it.
    Transition {
        id: String,
        value: Option<Transition>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Transaction {
    pub expected: u64,
    #[schemars(length(min = 1, max = 64))]
    pub operations: Vec<Op>,
}

impl Default for Edit {
    fn default() -> Self {
        Self {
            revision: 0,
            fps: 30,
            assets: BTreeMap::new(),
            clips: Vec::new(),
            show_run: None,
            titles: Vec::new(),
            groups: Vec::new(),
            lanes: BTreeMap::new(),
            name: "Main".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ShowRun {
    pub set: String,
    pub show: String,
    pub segments: Vec<ShowBlock>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ShowBlock {
    /// Persistent identity of this occurrence, independent of segment or order.
    /// Legacy runs resolve missing identities without modifying the source file.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub occurrence: String,
    pub segment: String,
    pub duration: u64,
    /// Frame within this occurrence -> reusable set snapshot in source milliseconds.
    #[serde(default)]
    pub cues: BTreeMap<u64, u64>,
}

impl ShowRun {
    pub fn at(&self, frame: u64) -> Option<(usize, u64)> {
        let mut offset = frame;
        for (index, block) in self.segments.iter().enumerate() {
            if offset < block.duration { return Some((index, offset)); }
            offset -= block.duration;
        }
        None
    }
    pub fn duration(&self) -> u64 {
        self.segments.iter().fold(0u64, |t, b| t.saturating_add(b.duration))
    }
    fn validate(&self, max: u64) -> Result<(), String> {
        let mut ids = std::collections::BTreeSet::new();
        if !crate::validate::valid_id(&self.set) || !crate::validate::valid_id(&self.show)
            || self.segments.is_empty() || self.segments.len() > crate::NODES || self.duration() > max
            || self.segments.iter().any(|b| !crate::validate::valid_id(&b.segment)
                || (!b.occurrence.is_empty() && (!crate::validate::valid_id(&b.occurrence) || !ids.insert(&b.occurrence)))
                || b.duration == 0 || b.cues.len() > crate::NODES
                || b.cues.iter().any(|(&frame,&ms)| frame >= b.duration || ms > 86_400_000))
        {
            return Err("Invalid show reference, duration or cue position".into());
        }
        Ok(())
    }
}

impl Clip {
    pub fn end(&self) -> u64 {
        self.start.saturating_add(self.duration)
    }
}

impl Edit {
    pub fn duration(&self) -> u64 {
        self.clips
            .iter()
            .map(Clip::end)
            .chain(self.titles.iter().map(Title::end))
            .chain(self.show_run.iter().map(ShowRun::duration))
            .max()
            .unwrap_or_default()
    }
}

/// Schema for a revision-fenced batch, used by both human and machine clients.
pub fn schema() -> serde_json::Value {
    serde_json::to_value(schemars::schema_for!(Transaction)).unwrap()
}

pub fn operation_schema() -> serde_json::Value {
    serde_json::to_value(schemars::schema_for!(Op)).unwrap()
}

pub fn document_schema() -> serde_json::Value {
    serde_json::to_value(schemars::schema_for!(Edit)).unwrap()
}

impl Transaction {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        crate::ingress::check(bytes, crate::COMMAND_BYTES).map_err(|e| e.to_string())?;
        serde_json::from_slice(bytes).map_err(|e| e.to_string())
    }

    pub fn apply(&self, edit: &Edit) -> Result<Edit, String> {
        edit.apply(self.expected, &self.operations)
    }
}

fn label(text: &str, limit: usize) -> bool {
    !text.trim().is_empty() && text.len() <= limit && !text.chars().any(char::is_control)
}

impl Crop {
    fn valid(&self) -> bool {
        self.x >= 0.
            && self.y >= 0.
            && self.w >= 0.01
            && self.h >= 0.01
            && self.x + self.w <= 1. + 1e-12
            && self.y + self.h <= 1. + 1e-12
    }
}

impl Grade {
    pub fn valid(&self) -> bool {
        self.curves.valid() && (-4.0..=4.0).contains(&self.exposure)
            && [self.contrast, self.saturation, self.warmth, self.tint]
                .into_iter()
                .chain(self.shadows)
                .chain(self.midtones)
                .chain(self.highlights)
                .all(|v| (-1.0..=1.0).contains(&v))
    }
}

impl Asset {
    fn validate(&self, max_frames: u64) -> Result<(), String> {
        if !label(&self.name, 1024)
            || !crate::validate::valid_id(&self.id)
            || !crate::validate::hash(&self.hash)
        {
            return Err("Invalid media identity or SHA-256".into());
        }
        if self.frames == 0
            || self.frames > max_frames
            || !(self.audio || self.video)
            || (self.video
                && (self.width == 0
                    || self.height == 0
                    || self.width > 16384
                    || self.height > 16384))
        {
            return Err(format!("Invalid duration or streams for {}", self.id));
        }
        let mut previous = 0;
        for word in &self.words {
            if !self.audio
                || word.start < previous
                || word.end <= word.start
                || word.end > self.frames
                || !label(&word.text, 4096)
            {
                return Err(format!("Invalid source transcript for {}", self.id));
            }
            previous = word.start;
        }
        Ok(())
    }
}

fn valid_lane(lane: i32) -> bool {
    matches!(lane, -8..=-1 | 1..=8)
}

impl Clip {
    fn validate(&self, edit: &Edit) -> Result<(), String> {
        let media = edit
            .assets
            .get(&self.asset)
            .ok_or_else(|| format!("Missing media for {}", self.id))?;
        if !valid_lane(self.lane)
            || (self.lane < 0 && !media.audio)
        {
            return Err(format!(
                "Choose a compatible picture or audio lane for {}",
                self.id
            ));
        }
        if self.duration == 0
            || self.end() > edit.max_frames()
            || self.source_in.saturating_add(self.duration) > media.frames
        {
            return Err(format!("{} exceeds the media or sequence range", self.id));
        }
        if !self.crop.valid() || self.portrait.is_some_and(|p| !p.valid()) {
            return Err(format!("{} needs a crop inside the source image", self.id));
        }
        if !self.transform.valid(media.frames) || ((self.lane < 0 || !media.video) && !self.transform.animation.is_empty()) {
            return Err(format!(
                "Invalid transform, animation, effect or keyframe on {}",
                self.id
            ));
        }
        if !self.grade.valid() || !(-96.0..=24.0).contains(&self.gain_db) {
            return Err(format!("Invalid grade or gain on {}", self.id));
        }
        if self.fade_in.saturating_add(self.fade_out) > self.duration
            || self.video_in.saturating_add(self.video_out) > self.duration
        {
            return Err(format!("Shorten the fades on {} before trimming", self.id));
        }
        Ok(())
    }

    fn check_boundary(&self, previous: Option<&Clip>, edit: &Edit) -> Result<(), String> {
        if let Some(prev) = previous {
            if self.lane > 0 && edit.assets[&prev.asset].video != edit.assets[&self.asset].video {
                return Err("Place sound-only clips on an empty or audio lane".into());
            }
            if prev.end() > self.start {
                return Err(format!(
                    "{} and {} overlap on lane {}",
                    prev.id, self.id, self.lane
                ));
            }
        }
        if let Some(t) = &self.transition {
            if self.lane <= 0 || !edit.assets[&self.asset].video
                || Transition::kind_for(&t.kind) != Some(t.kind.as_str())
                || (!t.directional() && t.direction != WipeDirection::Right)
                || t.frames == 0
            {
                return Err(format!("Invalid transition into {}", self.id));
            }
            let prev = previous.filter(|p| p.end() == self.start).ok_or_else(|| {
                format!(
                    "Transition into {} needs an adjacent outgoing clip",
                    self.id
                )
            })?;
            if t.audio_crossfade && !edit.can_crossfade(prev, self) {
                return Err("Audio crossfade needs sound on both clips".into());
            }
            let handles = CutHandles::between(edit, prev, self);
            if t.frames > handles.limit(t.alignment) {
                return Err(format!(
                    "Transition into {} needs {} frames before and {} after the cut. Available {} before and {} after.",
                    self.id, t.before(), t.after(), handles.before, handles.after
                ));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase", default)]
pub struct Lane {
    /// Keep an explicitly added track even when its last item moves away.
    #[serde(skip_serializing_if = "creative::is_default")]
    pub reserved: bool,
    pub muted: bool,
    pub solo: bool,
    pub hidden: bool,
    pub locked: bool,
}

impl Edit {
    pub fn lane(&self, lane: i32) -> Lane {
        self.lanes.get(&lane).copied().unwrap_or_default()
    }

    /// Legacy negative lanes explicitly extract sound. A positive lane
    /// takes its type from its content, and becomes generic when emptied.
    pub fn audio_lane(&self, lane:i32) -> bool {
        lane < 0 || self.clips.iter().find(|c| c.lane == lane)
            .and_then(|c| self.assets.get(&c.asset)).is_some_and(|a| !a.video)
    }

    pub fn visible(&self, clip: &Clip) -> bool {
        clip.lane > 0
            && !self.lane(clip.lane).hidden
            && self.assets.get(&clip.asset).is_some_and(|a| a.video)
    }

    pub fn audible(&self, clip: &Clip) -> bool {
        let lane = self.lane(clip.lane);
        !clip.muted
            && !lane.muted
            && (lane.solo || !self.lanes.values().any(|l| l.solo))
            && self.assets.get(&clip.asset).is_some_and(|a| a.audio)
    }

    fn max_frames(&self) -> u64 {
        u64::from(self.fps) * 86_400
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        crate::ingress::check(bytes, crate::DOCUMENT_BYTES).map_err(|e| e.to_string())?;
        let edit: Self = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        edit.validate()?;
        Ok(edit)
    }

    pub fn validate(&self) -> Result<(), String> {
        if !(1..=120).contains(&self.fps)
            || !label(&self.name, 256)
            || self.revision > crate::SAFE_INTEGER as u64
        {
            return Err("Invalid timeline name, frame rate or revision".into());
        }
        if let Some(run) = &self.show_run { run.validate(self.max_frames())?; }
        if self.lanes.keys().any(|&lane| !valid_lane(lane)) {
            return Err("Invalid lane".into());
        }
        if self.clips.len() > crate::NODES
            || self.assets.len() > crate::NODES
            || self.titles.len() > crate::NODES
        {
            return Err("Too many clips, assets or titles in this edit".into());
        }
        for (id, asset) in &self.assets {
            if id != &asset.id {
                return Err("Mismatched asset ID".into());
            }
            asset.validate(self.max_frames())?;
        }
        let mut ids = std::collections::BTreeSet::new();
        for c in &self.clips {
            if !crate::validate::valid_id(&c.id) || !ids.insert(c.id.as_str()) {
                return Err(format!("Invalid or duplicate clip ID {}", c.id));
            }
            c.validate(self)?;
        }
        for title in &self.titles {
            if !crate::validate::valid_id(&title.id) || !ids.insert(title.id.as_str()) {
                return Err(format!("Invalid or duplicate title ID {}", title.id));
            }
            title.validate(self.max_frames())?;
            if let Some(m)=&title.style.motion {
                for id in &m.inputs {
                    if !self.assets.get(id).is_some_and(|a|a.video) {
                        return Err(format!("Missing screen video for {}",title.id));
                    }
                }
            }
        }
        let mut grouped = std::collections::BTreeSet::new();
        for group in &self.groups {
            if group.len() < 2 || group.iter().any(|id| !ids.contains(id.as_str()) || !grouped.insert(id.as_str())) {
                return Err("Groups require two or more distinct items in this timeline".into());
            }
        }
        let mut ordered: Vec<_> = self.clips.iter().collect();
        ordered.sort_unstable_by_key(|item| (item.lane, item.start));
        let mut previous = None;
        for clip in ordered {
            clip.check_boundary(previous.filter(|c: &&Clip| c.lane == clip.lane), self)?;
            previous = Some(clip);
        }
        crate::wire::Scratch::default()
            .serialize(self, crate::DOCUMENT_BYTES)
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn apply(&self, expected: u64, ops: &[Op]) -> Result<Edit, String> {
        if expected != self.revision {
            return Err(format!(
                "Timeline changed since revision {expected}. Review revision {} first.",
                self.revision
            ));
        }
        if ops.is_empty() || ops.len() > crate::OPERATIONS {
            return Err(format!(
                "Supply 1 to {} timeline operations",
                crate::OPERATIONS
            ));
        }
        crate::wire::Scratch::default()
            .serialize(ops, crate::COMMAND_BYTES)
            .map_err(|e| e.to_string())?;
        self.arrange(ops, None)
    }

    /// Local editing can touch many more items than the wire command limit.
    /// Use the same lock checks, boundary validation and single commit as apply.
    pub fn arrange(&self, ops: &[Op], groups: Option<Vec<Vec<String>>>) -> Result<Edit, String> {
        self.transaction(ops, groups, None)
    }

    /// Structural edits made by the studio after resolving the local show.
    /// Keep the commit, validation and revision fence shared with clip edits.
    pub fn arrange_show(&self, mut run: ShowRun) -> Result<Edit, String> {
        if !self.show_run.as_ref().is_some_and(|r| r.show == run.show && r.set == run.set) {
            return Err("The source show changed".into());
        }
        run.identify();
        self.transaction(&[], None, Some(run))
    }

    fn transaction(&self, ops: &[Op], groups: Option<Vec<Vec<String>>>, run: Option<ShowRun>) -> Result<Edit, String> {
        let mut next = self.clone();
        if let Some(run) = run {
            next.show_run = Some(run);
        }
        if let Some(groups) = groups {
            next.groups = groups;
        }
        next.revision = self.revision
            .checked_add(1)
            .ok_or("Timeline revision exhausted")?;
        for (index, op) in ops.iter().enumerate() {
            next.change(op)
                .map_err(|e| format!("Edit {}: {e}", index + 1))?;
        }
        if !next.groups.is_empty() {
            let live = next.clips.iter().map(|c| &c.id)
                .chain(next.titles.iter().map(|t| &t.id)).collect::<std::collections::BTreeSet<_>>();
            next.groups.retain_mut(|group| {
                group.retain(|id| live.contains(id));
                group.len() >= 2
            });
        }
        // A group move or roll may temporarily overlap. Validate the complete
        // proposal before any part of it becomes visible to playback or history.
        next.validate()?;
        Ok(next)
    }

    fn unlocked(&self, lane: i32) -> Result<(), String> {
        if self.lane(lane).locked {
            return Err(format!("Lane {lane} is locked"));
        }
        Ok(())
    }

    fn index(&self, id: &str) -> Result<usize, String> {
        let index = self
            .clips
            .iter()
            .position(|c| c.id == id)
            .ok_or_else(|| format!("Unknown clip {id}"))?;
        self.unlocked(self.clips[index].lane)?;
        Ok(index)
    }

    fn clip_mut(&mut self, id: &str) -> Result<&mut Clip, String> {
        let index = self.index(id)?;
        Ok(&mut self.clips[index])
    }

    fn add(&mut self, clip: Clip) -> Result<(), String> {
        self.unlocked(clip.lane)?;
        if self.clips.iter().any(|c| c.id == clip.id) {
            return Err(format!("Duplicate clip ID {}", clip.id));
        }
        self.clips.push(clip);
        Ok(())
    }

    fn change(&mut self, op: &Op) -> Result<(), String> {
        match op {
            Op::Property { target, change } => self.set_property(target, change)?,
            Op::Title { value } => {
                if let Some(current) = self.titles.iter_mut().find(|t| t.id == value.id) {
                    current.clone_from(value);
                } else {
                    self.titles.push(value.clone());
                }
            }
            Op::DeleteTitle { id } => {
                let index = self
                    .titles
                    .iter()
                    .position(|t| t.id == *id)
                    .ok_or_else(|| format!("Unknown title {id}"))?;
                self.titles.remove(index);
            }
            Op::Rename { name } => self.name.clone_from(name),
            Op::DeleteLane { lane } => {
                if !valid_lane(*lane) || (!self.lanes.contains_key(lane)
                    && !self.clips.iter().any(|c| c.lane == *lane)) {
                    return Err("Unknown lane".into());
                }
                self.unlocked(*lane)?;
                self.clips.retain(|c| c.lane != *lane);
                self.lanes.remove(lane);
            }
            Op::Lane { lane, value } => {
                if !valid_lane(*lane) {
                    return Err("Choose a lane from V1 to V8 or A1 to A8".into());
                }
                if *value == Lane::default() {
                    self.lanes.remove(lane);
                } else {
                    self.lanes.insert(*lane, *value);
                }
            }
            Op::Insert {
                id,
                asset,
                start,
                source_in,
                duration,
                lane,
            } => self.add(Clip {
                id: id.clone(),
                asset: asset.clone(),
                start: *start,
                source_in: *source_in,
                duration: *duration,
                lane: *lane,
                ..Clip::default()
            })?,
            Op::Split { id, at, right } => {
                let clip = self.clip_mut(id)?;
                if *at <= clip.start || *at >= clip.end() {
                    return Err("Split inside the selected clip".into());
                }
                let left_len = *at - clip.start;
                let right_len = clip.duration - left_len;
                if clip.fade_in.max(clip.video_in) > left_len
                    || clip.fade_out.max(clip.video_out) > right_len
                {
                    return Err("Split outside an existing fade or shorten it first".into());
                }
                let mut tail = clip.clone();
                tail.id = right.clone();
                tail.start = *at;
                tail.source_in = clip
                    .source_in
                    .checked_add(left_len)
                    .ok_or("Invalid source range")?;
                tail.duration = right_len;
                tail.transition = None;
                tail.transform.animation.enter = None;
                clip.transform.animation.exit = None;
                tail.fade_in = 0;
                tail.video_in = 0;
                clip.duration = left_len;
                clip.fade_out = 0;
                clip.video_out = 0;
                self.add(tail)?;
                if let Some(group) = self.groups.iter_mut().find(|group| group.contains(id)) {
                    group.push(right.clone());
                }
            }
            Op::Trim {
                id,
                start,
                source_in,
                duration,
            } => {
                let clip = self.clip_mut(id)?;
                clip.start = *start;
                clip.source_in = *source_in;
                clip.duration = *duration;
            }
            Op::Roll { left, right, at } => {
                let l = self.index(left)?;
                let r = self.index(right)?;
                let a = &self.clips[l];
                let b = &self.clips[r];
                if l == r
                    || a.lane != b.lane
                    || a.end() != b.start
                    || *at <= a.start
                    || *at >= b.end()
                {
                    return Err("Roll needs two adjacent clips and an interior edit point".into());
                }
                let new_in = u64::try_from(b.source_in as i128 + *at as i128 - b.start as i128)
                    .map_err(|_| "Insufficient incoming media")?;
                let left_len = *at - a.start;
                let right_len = b.end() - *at;
                self.clips[l].duration = left_len;
                self.clips[r].start = *at;
                self.clips[r].duration = right_len;
                self.clips[r].source_in = new_in;
            }
            Op::Move { id, start, lane } => {
                self.unlocked(*lane)?;
                let clip = self.clip_mut(id)?;
                clip.start = *start;
                clip.lane = *lane;
            }
            Op::Delete { id, ripple } => {
                let index = self.index(id)?;
                let clip = self.clips.remove(index);
                for next in self
                    .clips
                    .iter_mut()
                    .filter(|next| next.lane == clip.lane && next.start >= clip.end())
                {
                    // An incoming recipe refers to the removed outgoing source.
                    if next.start == clip.end() {
                        next.transition = None;
                    }
                    if *ripple {
                        next.start -= clip.duration;
                    }
                }
            }
            Op::Crop {
                id,
                value,
                portrait,
            } => {
                let clip = self.clip_mut(id)?;
                if *portrait {
                    clip.portrait = Some(*value);
                } else {
                    clip.crop = *value;
                }
            }
            Op::LinkCrop { id } => self.clip_mut(id)?.portrait = None,
            Op::Transform { id, value } => self.clip_mut(id)?.transform.clone_from(value),
            Op::Grade { id, value } => self.clip_mut(id)?.grade.clone_from(value),
            Op::Audio { id, gain_db, muted } => {
                let clip = self.clip_mut(id)?;
                clip.gain_db = *gain_db;
                clip.muted = *muted;
            }
            Op::Fades {
                id,
                fade_in,
                fade_out,
                video_in,
                video_out,
            } => {
                let clip = self.clip_mut(id)?;
                clip.fade_in = *fade_in;
                clip.fade_out = *fade_out;
                clip.video_in = *video_in;
                clip.video_out = *video_out;
            }
            Op::Transition { id, value } => self.clip_mut(id)?.transition = value.clone(),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Edit {
        let mut edit = Edit::default();
        let asset = Asset {
            id: "interview".into(),
            name: "Interview".into(),
            hash: "f".repeat(64),
            frames: 900,
            video: true,
            audio: true,
            width: 1920,
            height: 1080,
            words: vec![Word {
                text: "Hello".into(),
                start: 100,
                end: 110,
            }],
        };
        edit.assets.insert(asset.id.clone(), asset);
        edit
    }

    fn example() -> Edit {
        Transaction::parse(include_bytes!(
            "../../../../protocol/editorial/example.json"
        ))
        .unwrap()
        .apply(&base())
        .unwrap()
    }

    #[test]
    fn example_is_a_double_use_of_one_file_with_independent_trims() {
        let edit = example();
        assert_eq!(edit.duration(), 300);
        assert_eq!(edit.assets.len(), 1);
        assert_eq!(edit.revision, 1);
        assert_eq!(edit.clips[0].end(), edit.clips[1].start);
        assert_eq!(edit.clips[1].crop, Crop::default());
        assert_eq!(edit.clips[1].portrait.unwrap().w, 0.6);
        assert_eq!(edit.clips[1].grade.exposure, 0.25);
        assert_eq!(edit.clips[1].grade.shadows, [0.; 3]);
    }

    #[test]
    fn typed_transaction_and_document_round_trip_with_signed_lane_ids() {
        let mut edit = example();
        edit.lanes.insert(
            -1,
            Lane {
                muted: true,
                ..Lane::default()
            },
        );
        let bytes = serde_json::to_vec(&edit).unwrap();
        assert_eq!(Edit::parse(&bytes).unwrap(), edit);
        assert!(Transaction::parse(br#"{"expected":0,"expected":1,"operations":[]}"#).is_err());
        assert!(Transaction::parse(
            br#"{"expected":1,"operations":[{"op":"rename","name":"test","sendToOutput":true}]}"#
        )
        .is_err());
        assert!(schema()["properties"]["operations"].is_object());
        assert!(operation_schema()["oneOf"].is_array());
        assert!(document_schema()["properties"]["clips"].is_object());
    }

    #[test]
    fn split_respects_source_offset_and_keeps_only_exterior_effects() {
        let mut edit = example();
        let motion = |kind: &str| Some(Motion { kind: kind.to_owned(), frames: 15 });
        edit.clips[1].transform.animation = Animation {
            enter: motion("pop"),
            repeat: motion("float"),
            exit: motion("left"),
        };
        let split = |at| Op::Split {
            id: "answer".into(),
            at,
            right: "tail".into(),
        };
        let next = edit.apply(1, &[split(180)]).unwrap();
        let left = &next.clips[1];
        let right = &next.clips[2];
        assert_eq!(left.duration, 60);
        assert_eq!(left.end(), right.start);
        assert_eq!(right.source_in, 720);
        assert_eq!(right.duration, 120);
        assert_eq!(left.grade, right.grade);
        assert_eq!(left.portrait, right.portrait);
        assert_eq!((left.fade_in, left.fade_out, left.video_out), (2, 0, 0));
        assert_eq!((right.fade_in, right.fade_out, right.video_out), (0, 3, 12));
        assert!(left.transition.is_some());
        assert!(right.transition.is_none());
        let a = &left.transform.animation;
        let b = &right.transform.animation;
        assert_eq!((a.enter.clone(), a.exit.clone()), (motion("pop"), None));
        assert_eq!((b.enter.clone(), b.exit.clone()), (None, motion("left")));
        assert_eq!(a.repeat, motion("float"));
        assert_eq!(b.repeat, motion("float"));
        assert_eq!(next.duration(), edit.duration());
        for at in [120, 121, 125, 299, 300, u64::MAX] {
            assert!(edit.apply(1, &[split(at)]).is_err());
        }
    }

    #[test]
    fn revision_and_rollback_protect_the_original() {
        let edit = example();
        let rename = Op::Rename {
            name: "Candidate".into(),
        };
        assert!(edit.apply(0, std::slice::from_ref(&rename)).is_err());
        let error = edit.apply(
            1,
            &[
                rename,
                Op::Trim {
                    id: "answer".into(),
                    source_in: u64::MAX,
                    start: 120,
                    duration: 1,
                },
            ],
        );
        assert!(error.is_err());
        assert_eq!(edit, example());
    }

    #[test]
    fn roll_preserves_end_and_ripple_closes_only_the_requested_lane() {
        let edit = example();
        let rolled = edit
            .apply(
                1,
                &[
                    Op::Roll {
                        left: "opening".into(),
                        right: "answer".into(),
                        at: 150,
                    },
                    Op::Insert {
                        id: "music".into(),
                        asset: "interview".into(),
                        lane: -1,
                        start: 180,
                        source_in: 0,
                        duration: 120,
                    },
                ],
            )
            .unwrap();
        assert_eq!(rolled.duration(), 300);
        assert_eq!(rolled.clips[1].source_in, 690);
        let next = rolled
            .apply(
                2,
                &[Op::Delete {
                    id: "opening".into(),
                    ripple: true,
                }],
            )
            .unwrap();
        assert_eq!(next.clips[0].start, 0);
        assert!(next.clips[0].transition.is_none());
        assert_eq!(next.clips[1].start, 180);
    }

    #[test]
    fn rejects_collisions_insufficient_handles_and_unsupported_effects() {
        let edit = example();
        let shift = |start, source_in| Op::Trim {
            id: "opening".into(),
            start,
            source_in,
            duration: 120,
        };
        assert!(edit.apply(1, &[shift(1, 0)]).is_err());
        assert!(edit.apply(1, &[shift(0, 780)]).is_err());
        assert!(edit.apply(1, &[shift(0, 768)]).is_ok());
        let unknown = Transition {
            kind: "custom-effect".into(),
            frames: 12,
            ..Default::default()
        };
        assert!(edit
            .apply(
                1,
                &[Op::Transition {
                    id: "answer".into(),
                    value: Some(unknown)
                }]
            )
            .is_err());
        let grade = Grade {
            warmth: f64::NAN,
            ..Grade::default()
        };
        assert!(edit
            .apply(
                1,
                &[Op::Grade {
                    id: "answer".into(),
                    value: grade
                }]
            )
            .is_err());
        let crop = Crop {
            x: 0.1,
            ..Crop::default()
        };
        assert!(edit
            .apply(
                1,
                &[Op::Crop {
                    id: "answer".into(),
                    portrait: true,
                    value: crop
                }]
            )
            .is_err());
    }

    #[test]
    fn lane_lock_prevents_source_and_destination_mutation() {
        let edit = example();
        let locked = edit
            .apply(
                1,
                &[Op::Lane {
                    lane: 1,
                    value: Lane {
                        locked: true,
                        hidden: true,
                        muted: true,
                        solo: false,
                        reserved: false,
                    },
                }],
            )
            .unwrap();
        assert!(!locked.visible(&locked.clips[0]));
        assert!(!locked.audible(&locked.clips[0]));
        assert!(locked
            .apply(
                2,
                &[Op::Delete {
                    id: "opening".into(),
                    ripple: false
                }]
            )
            .is_err());
        assert!(locked
            .apply(
                2,
                &[Op::Insert {
                    id: "closing".into(),
                    asset: "interview".into(),
                    start: 300,
                    source_in: 120,
                    duration: 60,
                    lane: 1
                }]
            )
            .is_err());
    }

    #[test]
    fn audio_roles_transcript_ranges_and_ids_are_checked_before_acceptance() {
        let edit = base();
        let mut audio = edit.clone();
        let source = audio.assets.get_mut("interview").unwrap();
        source.video = false;
        source.words[0].end = 901;
        assert!(audio.validate().is_err());
        audio.assets.get_mut("interview").unwrap().words[0].end = 900;
        let place = |lane| Op::Insert {
            id: "sound".into(),
            asset: "interview".into(),
            lane,
            source_in: 10,
            start: 0,
            duration: 120,
        };
        let mut adaptive=audio.apply(0, &[place(1)]).unwrap();
        assert!(adaptive.audio_lane(1));
        assert!(adaptive.audible(&adaptive.clips[0]) && !adaptive.visible(&adaptive.clips[0]));
        let mut video=edit.assets["interview"].clone();
        video.id="picture".into();
        adaptive.assets.insert(video.id.clone(),video);
        let picture=Op::Insert{id:"shot".into(),asset:"picture".into(),lane:1,source_in:0,start:120,duration:30};
        assert!(adaptive.apply(1, std::slice::from_ref(&picture)).is_err());
        let empty=adaptive.apply(1,&[Op::DeleteLane{lane:1}]).unwrap();
        assert!(empty.clips.is_empty() && !empty.audio_lane(1));
        assert!(empty.apply(2,&[picture]).is_ok());
        let sound = audio.apply(0, &[place(-1)]).unwrap();
        assert!(sound.audible(&sound.clips[0]) && !sound.visible(&sound.clips[0]));
        let solo = sound
            .apply(
                1,
                &[Op::Lane {
                    lane: 1,
                    value: Lane {
                        solo: true,
                        ..Lane::default()
                    },
                }],
            )
            .unwrap();
        assert!(!solo.audible(&solo.clips[0]));
        assert!(edit
            .apply(
                0,
                &[Op::Lane {
                    lane: 0,
                    value: Lane::default()
                }]
            )
            .is_err());
        let mut source = audio.assets.remove("interview").unwrap();
        source.id = "../private-file".into();
        audio.assets.insert(source.id.clone(), source);
        assert!(audio.validate().is_err());
    }

    #[test]
    fn an_atomic_pair_can_swap_occupied_ranges_without_exposing_a_collision() {
        let edit = example();
        let swap = [
            Op::Transition {
                id: "answer".into(),
                value: None,
            },
            Op::Move {
                id: "answer".into(),
                start: 0,
                lane: 1,
            },
            Op::Move {
                id: "opening".into(),
                start: 180,
                lane: 1,
            },
        ];
        assert!(edit.apply(1, &swap[..2]).is_err());
        let next = edit.apply(1, &swap).unwrap();
        assert_eq!(next.revision, 2);
        assert_eq!(next.duration(), edit.duration());
        assert_eq!(next.clips[0].start, next.clips[1].end());
    }

    #[test]
    fn captions_are_editable_independent_spans_and_survive_save_load() {
        let original = example();
        let tx=Transaction::parse(br#"{"expected":1,"operations":[
            {"op":"title","value":{"id":"line-one","start":8,"duration":50,"text":"Welcome"}},
            {"op":"title","value":{"id":"outro","start":295,"duration":25,"text":"Thanks","kind":"title","background":false}}
        ]}"#).unwrap();
        let draft = tx.apply(&original).unwrap();
        assert_eq!(draft.duration(), 320);
        assert_eq!(draft.titles[0].kind, "caption");
        assert_eq!(draft.titles[0].x, 0.5);
        assert_eq!(draft.titles[0].color, "#ffffff");
        let mut line = draft.titles[0].clone();
        line.text = "Welcome\nto the show".into();
        let changed = draft
            .apply(
                2,
                &[
                    Op::Title {
                        value: line.clone(),
                    },
                    Op::DeleteTitle { id: "outro".into() },
                ],
            )
            .unwrap();
        assert_eq!(changed.duration(), 300);
        assert_eq!(changed.titles, [line]);
        assert_eq!(changed.clips, original.clips);
        assert_eq!(changed.assets, original.assets);
        assert_eq!(
            Edit::parse(&serde_json::to_vec(&changed).unwrap()).unwrap(),
            changed
        );
    }

    #[test]
    fn reject_invalid_overlay_values_and_id_collisions() {
        let edit = example();
        let valid = Title {
            id: "line".into(),
            text: "Plain text".into(),
            duration: 10,
            ..Title::default()
        };
        for value in [
            Title {
                id: "opening".into(),
                ..valid.clone()
            },
            Title {
                start: u64::MAX,
                ..valid.clone()
            },
            Title {
                text: "one\ntwo\nthree\nfour".into(),
                ..valid.clone()
            },
            Title {
                x: f64::INFINITY,
                ..valid.clone()
            },
            Title {
                size: 0.,
                ..valid.clone()
            },
            Title {
                color: "red:alpha=1".into(),
                ..valid.clone()
            },
            Title {
                duration: 0,
                ..valid
            },
        ] {
            assert!(edit.apply(1, &[Op::Title { value }]).is_err());
        }
        assert!(edit
            .apply(
                1,
                &[Op::DeleteTitle {
                    id: "opening".into()
                }]
            )
            .is_err());
    }

    #[test]
    fn source_motion_survives_split_and_roundtrips_without_mutating_defaults() {
        let base = example();
        let legacy = serde_json::to_string(&base).unwrap();
        assert!(!legacy.contains("transform"));
        assert_eq!(Edit::parse(legacy.as_bytes()).unwrap(), base);
        let mut t = Transform::default();
        put_key(&mut t.keys, "scale", 90, 1.);
        put_key(&mut t.keys, "scale", 190, 2.);
        t.keys[0].easing = "ease".into();
        t.effects.push(Effect::preset("Vivid").unwrap());
        let changed = base
            .apply(
                1,
                &[
                    Op::Transform {
                        id: "opening".into(),
                        value: t.clone(),
                    },
                    Op::Split {
                        id: "opening".into(),
                        right: "right".into(),
                        at: 50,
                    },
                ],
            )
            .unwrap();
        let tail = changed.clips.iter().find(|c| c.id == "right").unwrap();
        assert_eq!(tail.transform.sample("scale", tail.source_in), 1.5);
        assert_eq!(tail.transform, t);
        assert_eq!(
            Edit::parse(&serde_json::to_vec(&changed).unwrap()).unwrap(),
            changed
        );
        let mut changed = changed;
        changed.lanes.entry(1).or_default().locked = true;
        assert!(changed
            .apply(
                2,
                &[Op::Transform {
                    id: "right".into(),
                    value: Transform::default()
                }]
            )
            .is_err());
        assert_eq!(t.sample("scale", 190), 2.);
        t.set("scale", 140, 1.3);
        assert_eq!(t.keys.len(), 3);
        assert_eq!(t.sample("scale", 140), 1.3);
    }

    #[test]
    fn transform_validation_is_atomic_and_rejects_invalid_graph_inputs() {
        let edit = example();
        for bad in [
            serde_json::json!({"scale":0.0}),
            serde_json::json!({"pan":1.01}),
            serde_json::json!({"effects":[{"kind":"blur;movie","amount":0.25}]}),
            serde_json::json!({"effects":[{"kind":"vivid","amount":-0.1}]}),
            serde_json::json!({"keys":[{"property":"x","at":90,"value":1.2}]}),
            serde_json::json!({"keys":[{"property":"size","at":90,"value":0.1}]}),
            serde_json::json!({"keys":[{"property":"x","at":90,"value":0.0},{"property":"x","at":90,"value":0.1}]}),
            serde_json::json!({"keys":[{"property":"x","at":90,"value":0.0,"easing":"spline"}]}),
        ] {
            let value: Transform = serde_json::from_value(bad).unwrap();
            assert!(edit
                .apply(
                    1,
                    &[
                        Op::Rename { name: "Bad".into() },
                        Op::Transform {
                            id: "opening".into(),
                            value
                        }
                    ]
                )
                .is_err());
        }
        assert_ne!(edit.name, "Bad");
        let mut invalid = Title {
            id: "label".into(),
            text: "Test".into(),
            duration: 100,
            ..Title::default()
        };
        invalid.style.font = "file=/etc/passwd".into();
        assert!(edit.apply(1, &[Op::Title { value: invalid }]).is_err());
    }

    #[test]
    fn assistant_can_create_a_layer_and_animated_title_then_trim_it() {
        let base = example();
        let tx=Transaction::parse(br#"{"expected":1,"operations":[
            {"op":"title","value":{"id":"fx","text":"Warmth","kind":"adjustment","start":0,"duration":30,"style":{"effects":[{"kind":"warm","amount":0.2}]}}},
            {"op":"title","value":{"id":"name","text":"Name\nLocation","kind":"title","start":5,"duration":41,"style":{"align":"left","keys":[{"property":"x","at":0,"value":0},{"property":"x","at":40,"value":1}]}}},
            {"op":"transform","id":"answer","value":{"scale":1.05,"flipX":true}}
        ]}"#).unwrap();
        let result = tx.apply(&base).unwrap();
        assert!(
            result
                .clips
                .iter()
                .find(|c| c.id == "answer")
                .unwrap()
                .transform
                .flip_x
        );
        let mut title = result
            .titles
            .iter()
            .find(|t| t.id == "name")
            .unwrap()
            .clone();
        title.trim_to(15, 21);
        assert_eq!(title.sample("x", 0), 0.25);
        assert_eq!(title.sample("x", 20), 0.75);
        assert!(result.apply(2, &[Op::Title { value: title }]).is_ok());
    }
}

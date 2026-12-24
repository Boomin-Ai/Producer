//! Address the same objects from native gestures and revision-fenced clients.
//! A block references a reusable segment. Each occurrence has independent timing.
use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "kind",
    content = "id",
    rename_all = "camelCase",
    deny_unknown_fields
)]
pub enum GraphId {
    Clip(String),
    Title(String),
    Layer { title: String, layer: String },
    Occurrence(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "property",
    content = "value",
    rename_all = "camelCase",
    deny_unknown_fields
)]
pub enum GraphChange {
    Start(u64),
    Duration(u64),
    GainDb(f64),
    Muted(bool),
    Text(String),
    /// Final zero-based index after lifting the addressed block.
    Order(usize),
    /// Local frame offsets. Does not modify the source snapshot.
    Cue {
        from: u64,
        to: u64,
    },
    /// In layer-local frames. Replaces one point of the same name and time.
    Key(Keyframe),
}

impl ShowRun {
    /// For legacy runs reserve explicit IDs first, then assign in linear order.
    /// The first structural or cue edit persists these keys before moving anything.
    pub fn occurrence_ids(&self) -> Vec<String> {
        let mut used: BTreeSet<_> = self
            .segments
            .iter()
            .filter(|b| !b.occurrence.is_empty())
            .map(|b| b.occurrence.clone())
            .collect();
        let mut serial = 0;
        self.segments
            .iter()
            .map(|block| {
                if !block.occurrence.is_empty() {
                    return block.occurrence.clone();
                }
                loop {
                    serial += 1;
                    let id = format!("block-{serial}");
                    if used.insert(id.clone()) {
                        break id;
                    }
                }
            })
            .collect()
    }

    pub fn identify(&mut self) {
        if self.segments.iter().any(|b| b.occurrence.is_empty()) {
            let ids = self.occurrence_ids();
            for (b, id) in self.segments.iter_mut().zip(ids) {
                b.occurrence = id;
            }
        }
    }
}

impl GraphChange {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Start(_) => "start",
            Self::Duration(_) => "duration",
            Self::GainDb(_) => "gainDb",
            Self::Muted(_) => "muted",
            Self::Text(_) => "text",
            Self::Order(_) => "order",
            Self::Cue { .. } => "cue",
            Self::Key(_) => "key",
        }
    }
}

impl GraphId {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Clip(_) => "clip",
            Self::Title(_) => "title",
            Self::Layer { .. } => "layer",
            Self::Occurrence(_) => "occurrence",
        }
    }
    pub fn label(&self) -> String {
        match self {
            Self::Clip(id) | Self::Title(id) | Self::Occurrence(id) => id.clone(),
            Self::Layer { title, layer } => format!("{title}/{layer}"),
        }
    }
}

const PROPERTIES: &[(&str, &[&str])] = &[
    ("clip", &["start", "duration", "gainDb", "muted"]),
    ("title", &["start", "duration", "text"]),
    ("layer", &["key"]),
    ("occurrence", &["duration", "order", "cue"]),
];

/// Property names and limits used by the actual validator. In and out times are
/// half-open. All changes are validated as a batch before publishing the edit.
pub fn property_registry() -> serde_json::Value {
    let targets: BTreeMap<_, _> = PROPERTIES.iter().copied().collect();
    let layer: BTreeMap<_, _> = MOTION_PROPERTIES
        .iter()
        .map(|&k| (k, MotionLayer::bounds(k)))
        .collect();
    serde_json::json!({"targets":targets,"layerKeyBounds":layer,"timeUnit":"frame",
        "range":"half-open","orderBase":0,"maxOperations":crate::OPERATIONS,
        "maxBytes":crate::COMMAND_BYTES})
}

impl Edit {
    pub(super) fn set_property(
        &mut self,
        target: &GraphId,
        change: &GraphChange,
    ) -> Result<(), String> {
        use GraphChange::*;
        let invalid = || format!("Cannot change {} on {}", change.name(), target.kind());
        if !PROPERTIES
            .iter()
            .any(|(kind, props)| *kind == target.kind() && props.contains(&change.name()))
        {
            return Err(invalid());
        }
        match target {
            GraphId::Occurrence(id) => {
                let run = self.show_run.as_mut().ok_or("Open a show timeline")?;
                run.identify();
                let i = run
                    .segments
                    .iter()
                    .position(|b| b.occurrence == *id)
                    .ok_or("Unknown occurrence")?;
                let block = &mut run.segments[i];
                match *change {
                    Duration(frames) => {
                        block.duration = frames;
                        block.cues.retain(|&at, _| at < frames);
                    }
                    Order(index) => {
                        if index >= run.segments.len() {
                            return Err("Invalid occurrence index".into());
                        }
                        let b = run.segments.remove(i);
                        run.segments.insert(index, b);
                    }
                    Cue { from, to } => {
                        if from == 0
                            || to == 0
                            || to >= block.duration
                            || (from != to && block.cues.contains_key(&to))
                        {
                            return Err("Choose a free frame inside the occurrence".into());
                        }
                        let source = block.cues.remove(&from).ok_or("Unknown cue")?;
                        block.cues.insert(to, source);
                    }
                    _ => return Err(invalid()),
                }
            }
            GraphId::Clip(id) => {
                let clip = self.clip_mut(id)?;
                match *change {
                    Start(v) => clip.start = v,
                    Duration(v) => clip.duration = v,
                    Muted(v) => clip.muted = v,
                    GainDb(v) => clip.gain_db = v,
                    _ => return Err(invalid()),
                }
            }
            GraphId::Title(id) => {
                let title = self
                    .titles
                    .iter_mut()
                    .find(|t| t.id == *id)
                    .ok_or("Unknown title")?;
                match change {
                    Start(v) => title.start = *v,
                    Duration(v) if *v > 0 => title.trim_to(title.start, *v),
                    Text(v) => title.text.clone_from(v),
                    _ => return Err(invalid()),
                }
            }
            GraphId::Layer { title, layer } => {
                let layer = self
                    .titles
                    .iter_mut()
                    .find(|t| t.id == *title)
                    .and_then(|t| t.style.motion.as_mut())
                    .and_then(|m| m.composition.as_mut())
                    .and_then(|composition| composition.layers.iter_mut().find(|l| l.id == *layer))
                    .ok_or("Unknown motion layer")?;
                let Key(key) = change else {
                    return Err(invalid());
                };
                if let Some(old) = layer
                    .keys
                    .iter_mut()
                    .find(|k| k.property == key.property && k.at == key.at)
                {
                    old.clone_from(key);
                } else {
                    layer.keys.push(key.clone());
                    layer.keys.sort_by_key(|k| k.at);
                }
            }
        }
        Ok(())
    }
}

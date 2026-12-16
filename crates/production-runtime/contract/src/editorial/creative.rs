//! Clip motion is keyed in source frames so moving, rolling and splitting a
//! linked clip preserve the exact curve. Graphics have their own local clock.
use super::{Animation, Deserialize, JsonSchema, Serialize, Title};

pub(super) fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Effect {
    #[schemars(extend("enum" = ["mono","warm","cool","vivid","blur","sharpen","vignette","punch","fade","lift","noir","teal","dream"]))]
    pub kind: String,
    #[schemars(range(min = 0.0, max = 1.0))]
    pub amount: f64,
    #[serde(default)]
    pub bypass: bool,
}

impl Effect {
    pub const KINDS: [&'static str; 13] = [
        "Mono", "Warm", "Cool", "Vivid", "Blur", "Sharpen", "Vignette",
        "Punch","Fade","Lift","Noir","Teal","Dream",
    ];
    pub fn preset(name: &str) -> Option<Self> {
        let label = Self::KINDS.iter().find(|p| p.eq_ignore_ascii_case(name))?;
        Some(Self {
            kind: label.to_ascii_lowercase(),
            amount: if matches!(*label,"Mono"|"Noir") { 1.0 } else { 0.5 },
            bypass: false,
        })
    }
}

fn linear() -> String {
    "linear".into()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Keyframe {
    #[schemars(extend("enum" = ["x","y","scale","width","height","rotation","opacity","size","contrast","saturation","gainDb","angle","speed","detail"]))]
    pub property: String,
    pub at: u64,
    pub value: f64,
    /// Interpolation to the next point, with constant end values.
    #[serde(default = "linear")]
    #[schemars(extend("enum" = ["linear","hold","ease"]))]
    pub easing: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase", default)]
pub struct Transform {
    #[serde(skip_serializing_if = "Animation::is_empty")]
    pub animation: Animation,
    #[schemars(range(min = 0.0, max = 1.0))]
    pub x: f64,
    #[schemars(range(min = 0.0, max = 1.0))]
    pub y: f64,
    #[schemars(range(min = 0.1, max = 3.0))]
    pub scale: f64,
    #[schemars(range(min = 0.1, max = 2.0))]
    pub width: f64,
    #[schemars(range(min = 0.1, max = 2.0))]
    pub height: f64,
    /// Contain the cropped source. False uses center-fill.
    pub fit: bool,
    #[schemars(range(min = -360.0, max = 360.0))]
    pub rotation: f64,
    #[schemars(range(min = 0.0, max = 1.0))]
    pub opacity: f64,
    #[schemars(range(min = -1.0, max = 1.0))]
    pub pan: f64,
    pub flip_x: bool,
    pub flip_y: bool,
    #[schemars(length(max = 8))]
    pub effects: Vec<Effect>,
    #[schemars(length(max = 64))]
    pub keys: Vec<Keyframe>,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            animation: Animation::default(),
            x: 0.5,
            y: 0.5,
            scale: 1.,
            width: 1.,
            height: 1.,
            fit: false,
            rotation: 0.,
            opacity: 1.,
            pan: 0.,
            flip_x: false,
            flip_y: false,
            effects: vec![],
            keys: vec![],
        }
    }
}

/// Zero-based whitespace-delimited word in display order.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct WordStyle {
    pub index: usize,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub bold: Option<bool>,
    #[serde(default)]
    pub italic: Option<bool>,
    #[serde(default)]
    pub underline: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase", default)]
pub struct MotionScene {
    /// Bundled, seekable canvas composition. Projects contain data only.
    #[schemars(extend("enum" = ["wind", "orbit", "spoken", "composition"]))]
    pub design: String,
    #[serde(skip_serializing_if="Option::is_none")]
    pub composition: Option<super::Composition>,
    #[serde(skip_serializing_if="Option::is_none")]
    pub world: Option<crate::geometry::GeometryScene>,
    #[serde(skip_serializing_if="Vec::is_empty")]
    #[schemars(length(max=2))]
    pub inputs: Vec<String>,
    /// Preserve procedural time across non-destructive edge trims.
    #[serde(skip_serializing_if="is_default")]
    pub offset: i64,
    #[schemars(regex(pattern = "^#[0-9a-fA-F]{6}$"))]
    pub accent: String,
    #[schemars(length(max = 48))]
    pub label: String,
    /// Word onsets in local timeline frames. Empty uses even spacing.
    #[schemars(length(max = 64))]
    pub beats: Vec<u64>,
}
impl Default for MotionScene {
    fn default() -> Self {
        Self { composition: None, offset: 0, world:None, inputs:vec![], design: "spoken".into(), accent: "#FFCC65".into(), label: String::new(), beats: vec![] }
    }
}
impl MotionScene {
    pub fn valid_for(&self, t: &Title) -> bool {
        let count = t.text.split_whitespace().count();
        (match (&*self.design, &self.composition) {
            ("composition", Some(data)) => t.kind == "title" && self.beats.is_empty()
                && self.offset.unsigned_abs() < 100_000_000 && data.valid(t.duration)
                && match &self.world {
                    None => self.inputs.is_empty(),
                    Some(w) => self.inputs.len()<=2 && w.valid(self.inputs.len()) && w.environment.is_none()
                       && w.objects.iter().all(|o| matches!(o.mesh,crate::geometry::Mesh::Sphere | crate::geometry::Mesh::Torus | crate::geometry::Mesh::Panel | crate::geometry::Mesh::Disc)),
                },
            ("wind"|"orbit"|"spoken", None) => self.offset == 0 && self.inputs.is_empty() && self.world.is_none(),
            _ => false,
        })
            && crate::validate::color(&self.accent)
            && self.label.len() <= 48 && !self.label.chars().any(char::is_control)
            && (self.beats.is_empty() || (self.design == "spoken"
                && self.beats.len() == count && count <= 64
                && self.beats.windows(2).all(|p| p[0] <= p[1])
                && self.beats.last().is_some_and(|f| *f < t.duration)))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase", default)]
pub struct TextStyle {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub motion: Option<MotionScene>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub portrait: Option<super::TitlePlacement>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plate: Option<super::TitlePlate>,
    #[serde(skip_serializing_if = "Animation::is_empty")]
    pub animation: Animation,
    #[schemars(length(max = 64))]
    pub words: Vec<WordStyle>,
    #[schemars(extend("enum" = ["bold","sans","serif","mono","italic"]))]
    pub font: String,
    #[schemars(extend("enum" = ["left","center","right"]))]
    pub align: String,
    pub uppercase: bool,
    /// Additional line spacing as a multiple of the base type size.
    #[schemars(range(min = 0.0, max = 1.0))]
    pub line_spacing: f64,
    pub stroke: bool,
    pub shadow: bool,
    #[schemars(range(min = 0.0, max = 1.0))]
    pub opacity: f64,
    #[schemars(regex(pattern = "^#[0-9a-fA-F]{6}$"))]
    pub background_color: String,
    #[schemars(length(max = 64))]
    pub keys: Vec<Keyframe>,
    /// Adjustment layers grade the composite before graphics. Opacity is mix strength.
    #[serde(skip_serializing_if = "is_default")]
    pub grade: super::Grade,
    #[serde(skip_serializing_if = "is_default")]
    pub bypass: bool,
    /// Adjustment layers affect the composed picture below graphics.
    #[schemars(length(max = 8))]
    pub effects: Vec<Effect>,
}
impl Default for TextStyle {
    fn default() -> Self {
        Self {
            grade: Default::default(),
            bypass: false,
            motion: None,
            portrait: None,
            plate: None,
            animation: Animation::default(),
            words: Vec::new(),
            font: "bold".into(),
            align: "center".into(),
            uppercase: false,
            line_spacing: 0.,
            stroke: false,
            shadow: false,
            opacity: 1.,
            background_color: "#000000".into(),
            keys: vec![],
            effects: vec![],
        }
    }
}

fn effects_valid(stack: &[Effect]) -> bool {
    stack.len() <= 8
        && stack.iter().all(|fx| {
            Effect::KINDS
                .iter()
                .any(|label| label.to_ascii_lowercase() == fx.kind)
                && (0.0..=1.0).contains(&fx.amount)
        })
}

fn keys_valid(keys: &[Keyframe], frames: u64, graphic: bool) -> bool {
    let mut points = std::collections::BTreeSet::new();
    keys.len() <= 64
        && keys.iter().all(|k| {
            let bounds = match k.property.as_str() {
                "x" | "y" | "opacity" => 0.0..=1.0,
                "size" if graphic => 0.01..=0.30,
                "scale" if !graphic => 0.1..=3.,
                "width" | "height" if !graphic => 0.1..=2.,
                "rotation" if !graphic => -360.0..=360.,
                "contrast" | "saturation" if !graphic => -1.0..=1.,
                "gainDb" if !graphic => -96.0..=24.,
                _ => return false,
            };
            bounds.contains(&k.value)
                && k.at < frames
                && points.insert((&k.property, k.at))
                && matches!(k.easing.as_str(), "linear" | "hold" | "ease")
        })
}

/// A new key is opt-in. Once animated, adjusting a property records the
/// current frame, never silently overwriting the curve's other points.
pub fn put_key(keys: &mut Vec<Keyframe>, property: &str, at: u64, value: f64) {
    if let Some(k) = keys
        .iter_mut()
        .find(|k| k.property == property && k.at == at)
    {
        k.value = value;
    } else {
        keys.push(Keyframe {
            property: property.into(),
            at,
            value,
            easing: linear(),
        });
        keys.sort_by_key(|k| k.at);
    }
}

pub(super) fn sample(keys: &[Keyframe], property: &str, at: u64, default: f64) -> f64 {
    let points = keys.iter().filter(|k| k.property == property);
    let left = points.clone().filter(|k| k.at <= at).max_by_key(|k| k.at);
    let right = points.filter(|k| k.at > at).min_by_key(|k| k.at);
    match (left, right) {
        (Some(a), Some(b)) => {
            let t = (at - a.at) as f64 / (b.at - a.at) as f64;
            let mix = match a.easing.as_str() {
                "hold" => 0.,
                "ease" => t * t * (3. - 2. * t),
                _ => t,
            };
            a.value + (b.value - a.value) * mix
        }
        (Some(k), _) | (_, Some(k)) => k.value,
        _ => default,
    }
}

impl Transform {
    pub(super) fn valid(&self, source_frames: u64) -> bool {
        [self.x, self.y, self.opacity]
            .iter()
            .all(|v| (0.0..=1.0).contains(v))
            && (0.1..=3.0).contains(&self.scale)
            && (0.1..=2.0).contains(&self.width)
            && (0.1..=2.0).contains(&self.height)
            && (-360.0..=360.).contains(&self.rotation)
            && (-1.0..=1.0).contains(&self.pan)
            && self.animation.valid()
            && effects_valid(&self.effects)
            && keys_valid(&self.keys, source_frames, false)
    }
    pub fn sample(&self, property: &str, at: u64) -> f64 {
        let base = match property {
            "x" => self.x,
            "y" => self.y,
            "scale" => self.scale,
            "width" => self.width,
            "height" => self.height,
            "rotation" => self.rotation,
            "gainDb" | "contrast" | "saturation" => 0.,
            "opacity" => self.opacity,
            _ => return 0.,
        };
        sample(&self.keys, property, at, base)
    }
    pub fn set(&mut self, property: &str, at: u64, value: f64) {
        if self.keys.iter().any(|k| k.property == property) {
            put_key(&mut self.keys, property, at, value);
        } else {
            match property {
                "x" => self.x = value,
                "y" => self.y = value,
                "scale" => self.scale = value,
                "width" => self.width = value,
                "height" => self.height = value,
                "rotation" => self.rotation = value,
                "opacity" => self.opacity = value,
                _ => {}
            }
        }
    }
}

impl Title {
    pub(super) fn style_valid(&self) -> bool {
        let s = &self.style;
        if self.kind == "adjustment" {
            return s.grade.valid() && (0.0..=1.0).contains(&s.opacity)
                && effects_valid(&s.effects)
                && TextStyle {
                    grade: Default::default(), opacity: 1., bypass: false,
                    effects: vec![],
                    ..s.clone()
                } == TextStyle::default();
        }
        let mut assigned = std::collections::BTreeSet::new();
        let count = self.text.split_whitespace().count();
        s.effects.is_empty() && is_default(&s.grade) && !s.bypass
            && s.portrait.as_ref().is_none_or(|p| p.valid())
            && s.motion.as_ref().is_none_or(|m| m.valid_for(self) && s.plate.is_none())
            && s.plate.as_ref().is_none_or(|p| p.valid())
            && s.animation.valid()
            && s.words.len() <= 64
            && s.words.iter().all(|word| {
                word.index < count
                    && assigned.insert(word.index)
                    && word
                        .color
                        .as_ref()
                        .is_none_or(|color| crate::validate::color(color))
            })
            && matches!(
                s.font.as_str(),
                "bold" | "sans" | "serif" | "mono" | "italic"
            )
            && matches!(s.align.as_str(), "left" | "center" | "right")
            && crate::validate::color(&s.background_color)
            && (0.0..=1.0).contains(&s.opacity)
            && (0.0..=1.0).contains(&s.line_spacing)
            && keys_valid(&s.keys, self.duration, true)
    }
    pub fn sample(&self, property: &str, at: u64) -> f64 {
        let base = match property {
            "x" => self.x,
            "y" => self.y,
            "size" => self.size,
            "opacity" => self.style.opacity,
            _ => return 0.,
        };
        sample(&self.style.keys, property, at, base)
    }
    pub fn set(&mut self, property: &str, at: u64, value: f64) {
        if self.style.keys.iter().any(|k| k.property == property) {
            put_key(&mut self.style.keys, property, at, value);
        } else {
            match property {
                "x" => self.x = value,
                "y" => self.y = value,
                "size" => self.size = value,
                "opacity" => self.style.opacity = value,
                _ => {}
            }
        }
    }
}

impl Title {
    /// Keep the visible animation in place during an edge trim. Boundary
    /// samples stop an interior key from becoming the new starting value.
    pub fn trim_to(&mut self, start: u64, duration: u64) {
        let old_start = self.start;
        if let Some(scene) = &mut self.style.motion {
            if let Some(c) = &mut scene.composition {
                let delta = start as i128 - old_start as i128;
                scene.offset = (scene.offset as i128 + delta).clamp(-99_999_999,99_999_999) as i64;
                c.trim(old_start, start, duration);
            }
            for onset in &mut scene.beats {
                *onset = old_start.saturating_add(*onset).saturating_sub(start).min(duration.saturating_sub(1));
            }
        }
        let old_keys = std::mem::take(&mut self.style.keys);
        let end = start.saturating_add(duration);
        let mut keys = Vec::new();
        for property in ["x", "y", "size", "opacity"] {
            let mut points = old_keys
                .iter()
                .filter(|k| k.property == property)
                .collect::<Vec<_>>();
            if points.is_empty() {
                continue;
            }
            points.sort_by_key(|k| k.at);
            for k in &points {
                let at = old_start.saturating_add(k.at);
                if (start..end).contains(&at) {
                    keys.push(Keyframe {
                        at: at - start,
                        ..(**k).clone()
                    });
                }
            }
            for boundary in [start, end.saturating_sub(1)] {
                if !(start..end).contains(&boundary) {
                    continue;
                }
                let local = boundary.saturating_sub(old_start);
                let prev = points.iter().rev().find(|k| k.at < local);
                let next = points.iter().find(|k| k.at > local);
                let kept = keys.iter().any(|k| k.property == property);
                if (!kept || (prev.is_some() && next.is_some()))
                    && !keys
                        .iter()
                        .any(|k| k.property == property && k.at == boundary - start)
                {
                    keys.push(Keyframe {
                        at: boundary - start,
                        property: property.into(),
                        value: sample(&old_keys, property, local, 0.),
                        easing: prev.map_or_else(linear, |p| p.easing.clone()),
                    });
                }
            }
        }
        keys.sort_by_key(|k| k.at);
        self.style.keys = keys;
        self.start = start;
        self.duration = duration;
    }
}

impl super::Clip {
    /// Sample the clip's absolute gain envelope at an edit frame. Track
    /// mute, solo, clip fades and pan are applied separately.
    pub fn gain_at(&self, position: u64) -> f64 {
        let local = position
            .saturating_sub(self.start)
            .min(self.duration.saturating_sub(1));
        sample(
            &self.transform.keys,
            "gainDb",
            self.source_in + local,
            self.gain_db,
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum WipeDirection {
    #[default]
    Right,
    Left,
    Down,
    Up,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum TransitionCurve {
    #[default]
    Linear,
    Ease,
}

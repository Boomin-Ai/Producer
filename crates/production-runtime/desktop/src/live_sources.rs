//! Program framing and input color. The compositor publishes the rectangles it actually
//! drew (after contain/cover, solo, speaker tracking and authored transforms).
//! The monitor sends back numbers, never textures or a rebuilt scene.
use crate::platform::Draw;
use producer_native_media::boundary::OutputSize;
use producer_production_contract::editorial::Grade;
mod color;
mod stack;
pub(crate) use stack::Stack;
pub(crate) use color::{GradeTable, Uniform};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

/// Scene -> compiled Set/layout/node path + input -> transform.
/// A camera can appear twice in a shot and in both outputs independently.
/// The reserved key cannot collide with any legal scene id. Only color
/// follows the input across layouts and outputs. Framing stays local.
const INPUTS: &str = "@input-grades";
pub type Book = BTreeMap<String, BTreeMap<String, Transform>>;
pub fn empty(book: &Book) -> bool {
    book.is_empty()
}

pub fn remove_grade(book: &mut Book, source: &str) {
    remove(book, INPUTS, source);
}
fn remove(book: &mut Book, key: &str, path: &str) {
    if let Some(map) = book.get_mut(key) {
        map.remove(path);
        if map.is_empty() {
            book.remove(key);
        }
    }
}
fn neutral(grade: &Grade) -> bool {
    *grade == Grade::default()
}
fn off(enabled: &bool) -> bool {
    !enabled
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Transform {
    /// Normalized output coordinates. None follows the authored slot.
    pub rect: Option<[f32; 4]>,
    /// Absolute source UVs. Leave automatic fitting and show zoom alone until
    /// the operator explicitly crops or fits the source.
    pub uv: Option<[f32; 4]>,
    pub radius: Option<f32>,
    pub rotation: Option<f32>,
    #[serde(skip_serializing_if = "neutral")]
    pub grade: Grade,
    #[serde(skip_serializing_if = "off")]
    pub grade_bypass: bool,
    #[serde(skip_serializing_if = "off")]
    pub slog3: bool,
}
impl Transform {
    pub fn framing(&self) -> Self {
        Self {
            rect: self.rect,
            uv: self.uv,
            radius: self.radius,
            rotation: self.rotation,
            ..Default::default()
        }
    }
    fn color(&self) -> Self {
        Self {
            grade: self.grade.clone(),
            grade_bypass: self.grade_bypass,
            slog3: self.slog3,
            ..Default::default()
        }
    }
    fn assign_color(&mut self, color: &Self) {
        self.grade.clone_from(&color.grade);
        self.grade_bypass = color.grade_bypass;
        self.slog3 = color.slog3;
    }
    pub fn valid(&self) -> bool {
        self.rect.is_none_or(|[x, y, w, h]| {
            (-8.0..=1.).contains(&x)
                && (-8.0..=1.).contains(&y)
                && (0.0001..=8.).contains(&w)
                && (0.0001..=8.).contains(&h)
                && x + w > 0.
                && y + h > 0.
                && x < 1.
                && y < 1.
        }) && self.uv.is_none_or(|[x, y, w, h]| {
            x >= 0. && y >= 0. && w >= 0.0001 && h >= 0.0001 && x + w <= 1.00001 && y + h <= 1.00001
        }) && self
            .rotation
            .is_none_or(|v| v.is_finite() && v.abs() <= std::f32::consts::TAU)
            && self.radius.is_none_or(|v| (0.0..=16384.).contains(&v))
            && self.grade.valid()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub scene: Arc<str>,
    pub path: Arc<str>,
    pub revision: u64,
    pub output: usize,
}

impl Target {
    pub fn input(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or_default()
    }
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub target: Target,
    pub source: usize,
    pub rect: [f32; 4],
    pub uv: [f32; 4],
    pub radius: f32,
    pub angle: f32,
    pub aspect: f32,
    pub pixels: [f32; 2],
    pub value: Transform,
}
impl Hit {
    pub fn current(&self) -> [f32; 4] {
        self.value.rect.unwrap_or(self.rect)
    }
    pub fn crop(&self) -> [f32; 4] {
        self.value.uv.unwrap_or(self.uv)
    }
    pub fn rotation(&self) -> f32 {
        self.value.rotation.unwrap_or(self.angle)
    }
    pub fn max_radius(&self) -> f32 {
        let [_, _, w, h] = self.current();
        (w * self.pixels[0]).min(h * self.pixels[1]) * 0.5
    }
    pub fn rounding(&self) -> f32 {
        self.value
            .radius
            .unwrap_or(self.radius)
            .min(self.max_radius())
    }
}

#[derive(Clone, Debug)]
pub struct Change {
    pub target: Target,
    pub value: Transform,
    pub token: u64,
}

#[derive(Default, Clone)]
struct Values {
    book: Arc<Book>,
    draft: Option<Arc<Change>>,
}
impl Values {
    fn framing(&self, t: &Target) -> Transform {
        if let Some(d) = self.draft.as_ref().filter(|d| d.target == *t) {
            return d.value.framing();
        }
        self.book
            .get(t.scene.as_ref())
            .and_then(|m| m.get(t.path.as_ref()))
            .map(Transform::framing)
            .unwrap_or_default()
    }
    fn get(&self, t: &Target) -> Transform {
        let mut v = self.framing(t);
        if let Some(color) = self
            .draft
            .as_ref()
            .filter(|d| {
                d.target.input() == t.input()
                    && d.target.scene == t.scene
                    && d.target.revision == t.revision
            })
            .map(|d| &d.value)
            .or_else(|| self.book.get(INPUTS)?.get(t.input()))
        {
            v.assign_color(color);
        }
        v
    }
}

#[derive(Default)]
pub struct Controls {
    values: Mutex<Values>,
    visible: Mutex<Vec<Hit>>,
}

impl Controls {
    pub fn new(book: Arc<Book>) -> Self {
        Self {
            values: Mutex::new(Values { book, draft: None }),
            ..Default::default()
        }
    }
    pub fn visible(&self) -> Vec<Hit> {
        let mut hits = self.visible.lock().unwrap().clone();
        let values = self.values.lock().unwrap();
        for hit in &mut hits {
            hit.value = values.get(&hit.target);
        }
        hits
    }
    pub fn contains(&self, target: &Target) -> bool {
        self.visible
            .lock()
            .unwrap()
            .iter()
            .any(|h| &h.target == target)
    }
    pub fn preview(&self, change: Change) {
        if change.value.valid() {
            self.values.lock().unwrap().draft = Some(Arc::new(change));
        }
    }
    pub fn finish(&self, token: u64, saved: Option<Arc<Book>>) {
        let mut values = self.values.lock().unwrap();
        if let Some(book) = saved {
            values.book = book;
        }
        if values.draft.as_ref().is_some_and(|c| c.token == token) {
            values.draft = None;
        }
    }
    pub fn save(
        &self,
        change: &Change,
        state: &mut crate::engine::Snapshot,
        root: &std::path::Path,
    ) -> anyhow::Result<()> {
        let t = &change.target;
        anyhow::ensure!(
            change.value.valid()
                && state.program_revision == t.revision
                && state.project.active_scene == t.scene.as_ref()
                && !state.previewing
                && !state.edit_on_output
                && state.program_kind != "timeline"
                && self.contains(t),
            "Source changed. Select it again in Live program."
        );
        let mut next = state.project.clone();
        let book = Arc::make_mut(&mut next.live_sources);
        for (scope, key, value) in [
            (t.scene.as_ref(), t.path.as_ref(), change.value.framing()),
            (INPUTS, t.input(), change.value.color()),
        ] {
            if value == Transform::default() {
                remove(book, scope, key);
            } else {
                book.entry(scope.into())
                    .or_default()
                    .insert(key.into(), value);
            }
        }
        crate::engine::persist(root, &next)?;
        state.project = next;
        Ok(())
    }
}

/// Reused per render thread. Both orientations sample the same changes and
/// publish together. A busy UI can miss a hit-map refresh, never a video frame.
#[derive(Default)]
pub struct FrameEdits {
    scene: Arc<str>,
    revision: u64,
    values: Values,
    hits: Vec<Hit>,
    color: color::Cache,
}
impl FrameEdits {
    pub fn begin(&mut self, controls: &Controls, scene: &str, revision: u64) {
        if self.scene.as_ref() != scene {
            self.scene = scene.into();
        }
        self.revision = revision;
        self.hits.clear();
        if let Ok(values) = controls.values.try_lock() {
            self.values.clone_from(&values);
        }
    }
    pub fn publish(&mut self, controls: &Controls) {
        if let Ok(mut hits) = controls.visible.try_lock() {
            std::mem::swap(&mut *hits, &mut self.hits);
        }
    }
    pub fn apply(
        &mut self,
        output: usize,
        size: OutputSize,
        path: &Arc<str>,
        aspect: f32,
        d: &mut Draw,
    ) -> bool {
        let target = Target {
            scene: self.scene.clone(),
            path: path.clone(),
            output,
            revision: self.revision,
        };
        // Color travels once per input to Metal. Returning true for a
        // color-only change would lift the source above terminal Set shaders.
        let value = self.values.framing(&target);
        let edited = value != Transform::default();
        let pixels = [size.width as f32, size.height as f32];
        let hit = Hit {
            target,
            source: d.source as usize,
            rect: d.rect,
            uv: d.uv,
            radius: d.metrics[0],
            angle: d.surface[2],
            aspect,
            pixels,
            value,
        };
        if edited {
            d.rect = hit.current();
            d.surface[2] = hit.rotation();
            d.surface[3] = pixels[0] / pixels[1];
            d.uv = hit.crop();
            d.metrics[0] = hit.rounding();
            d.metrics[1] = d.rect[2] * pixels[0];
            d.metrics[2] = d.rect[3] * pixels[1];
        }
        if d.opacity > 0. && d.rect[2] > 0. && d.rect[3] > 0. {
            self.hits.push(hit);
        }
        edited
    }
}

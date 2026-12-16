//! A title is one editable object even when it carries its own graphic.
//! Both views share the edit clock and a single animation curve.
use super::Title;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TitlePlacement {
    #[schemars(range(min = 0.0, max = 1.0))]
    pub x: f64,
    #[schemars(range(min = 0.0, max = 1.0))]
    pub y: f64,
    #[schemars(range(min = 0.01, max = 0.3))]
    pub size: f64,
}
impl Default for TitlePlacement {
    fn default() -> Self {
        Self {
            x: 0.5,
            y: 0.75,
            size: 0.04,
        }
    }
}
impl TitlePlacement {
    pub(super) fn valid(&self) -> bool {
        (0.0..=1.0).contains(&self.x)
            && (0.0..=1.0).contains(&self.y)
            && (0.01..=0.30).contains(&self.size)
    }
}

/// A portable, bounded artwork graph. Layers composite in order over a
/// named starting design. No filenames, source reads or shader code.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase", default)]
pub struct OverlayGraph {
    pub design: OverlayDesign,
    /// Freeze the dial or locator without removing the title animation.
    pub still: bool,
    #[schemars(length(max = 16))]
    pub layers: Vec<OverlayLayer>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum OverlayDesign {
    #[default]
    Custom,
    Aerie,
    Meridian,
    Orbit,
    Beacon,
    Chapter,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum OverlayPaint {
    Fill,
    Accent,
    White,
    Black,
    Sky,
    Relief,
    Street,
    Rooftop,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum OverlayMask {
    #[default]
    Rect,
    Ellipse,
    Ring,
    Slash,
    FadeLeft,
    FadeRight,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct OverlayLayer {
    pub paint: OverlayPaint,
    #[serde(default)]
    pub mask: OverlayMask,
    /// Left, top, width and height, relative to the plate.
    pub rect: [f64; 4],
    #[schemars(range(min = 0.0, max = 1.0))]
    pub opacity: f64,
}

impl OverlayGraph {
    pub fn valid(&self) -> bool {
        (self.design != OverlayDesign::Custom || !self.layers.is_empty())
            && self.layers.len() <= 16
            && self.layers.iter().all(|layer| {
                let [x, y, w, h] = layer.rect;
                (0.0..=1.0).contains(&layer.opacity)
                    && x >= 0.
                    && y >= 0.
                    && w > 0.
                    && h > 0.
                    && x + w <= 1.000001
                    && y + h <= 1.000001
            })
    }
}

/// A solid band and accent or an editable layered graphic. Width and height are fractions of the view.
/// Vertical outputs widen the band for the narrower canvas.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase", default)]
pub struct TitlePlate {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub graph: Option<OverlayGraph>,
    #[schemars(regex(pattern = "^#[0-9a-fA-F]{6}$"))]
    pub fill: String,
    #[schemars(regex(pattern = "^#[0-9a-fA-F]{6}$"))]
    pub accent: String,
    #[schemars(range(min = 0.0, max = 1.0))]
    pub opacity: f64,
    #[schemars(range(min = 0.05, max = 1.0))]
    pub width: f64,
    #[schemars(range(min = 0.02, max = 1.0))]
    pub height: f64,
}
impl Default for TitlePlate {
    fn default() -> Self {
        Self {
            graph: None,
            fill: "#101A2E".into(),
            accent: "#76E0C2".into(),
            opacity: 0.94,
            width: 0.65,
            height: 0.115,
        }
    }
}
impl TitlePlate {
    pub(super) fn valid(&self) -> bool {
        self.graph.as_ref().is_none_or(OverlayGraph::valid)
            && crate::validate::color(&self.fill)
            && crate::validate::color(&self.accent)
            && (0.0..=1.0).contains(&self.opacity)
            && (0.05..=1.0).contains(&self.width)
            && (0.02..=1.0).contains(&self.height)
    }

    /// Position the band relative to the text anchor, including its inset.
    pub fn left(&self, x: f64, align: &str) -> f64 {
        let inset = 0.022_f64.min(self.width * 0.20);
        match align {
            "left" => x - inset,
            "right" => x - self.width + inset,
            _ => x - self.width * 0.5,
        }
    }
}

impl Title {
    /// Preserve keyed motion relative to each layout's own starting position.
    /// The result is for rendering and hit testing, never for persistence.
    pub fn projected(&self, portrait: bool) -> Cow<'_, Self> {
        if !portrait || (self.style.portrait.is_none() && self.style.plate.is_none()) {
            return Cow::Borrowed(self);
        }
        let mut view = self.clone();
        if let Some(layout) = view.style.portrait.take() {
            for key in &mut view.style.keys {
                key.value = match key.property.as_str() {
                    "x" => (key.value + (layout.x - self.x)).clamp(0., 1.),
                    "y" => (key.value + (layout.y - self.y)).clamp(0., 1.),
                    "size" => (key.value * layout.size / self.size.max(0.01)).clamp(0.01, 0.30),
                    _ => continue,
                };
            }
            view.x = layout.x;
            view.y = layout.y;
            view.size = layout.size;
        }
        if let Some(plate) = &mut view.style.plate {
            plate.width = (plate.width * 1.5).min(0.90).max(plate.width);
        }
        Cow::Owned(view)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{put_key, Edit, Op};
    use super::*;

    #[test]
    fn portrait_keeps_relative_curves_and_plate_validation_is_atomic() {
        let mut t = Title {
            id: "bar".into(),
            text: "Name".into(),
            duration: 40,
            x: 0.25,
            y: 0.6,
            size: 0.1,
            ..Default::default()
        };
        put_key(&mut t.style.keys, "x", 4, 0.5);
        put_key(&mut t.style.keys, "size", 4, 0.15);
        assert!(matches!(t.projected(true), Cow::Borrowed(_)));
        t.style.portrait = Some(TitlePlacement {
            x: 0.4,
            y: 0.75,
            size: 0.05,
        });
        t.style.plate = Some(TitlePlate::default());
        let portrait = t.projected(true);
        assert_eq!(portrait.y, 0.75);
        assert!((portrait.sample("x", 4) - 0.65).abs() < 0.000001);
        assert!((portrait.sample("size", 4) - 0.075).abs() < 0.000001);
        assert_eq!(portrait.style.plate.as_ref().unwrap().width, 0.9);
        assert_eq!(&*t.projected(false), &t);
        let edit = Edit::default();
        let apply = |t: &Title| edit.apply(edit.revision, &[Op::Title { value: t.clone() }]);
        let saved = apply(&t).unwrap();
        assert_eq!(
            Edit::parse(&serde_json::to_vec(&saved).unwrap()).unwrap(),
            saved
        );
        t.style.portrait.as_mut().unwrap().size = 0.;
        assert!(apply(&t).is_err());
        t.style.portrait = None;
        t.style.plate.as_mut().unwrap().fill = "cyan".into();
        assert!(apply(&t).is_err());
        t.style.plate.as_mut().unwrap().fill = "#123456".into();
        t.style.plate.as_mut().unwrap().width = 2.;
        assert!(apply(&t).is_err());
        assert!(edit.titles.is_empty());
    }
}

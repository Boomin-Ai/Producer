//! Relative visual motion is independent of keyed values. Durations and loop
//! periods are integral edit frames, shared across both output orientations.
use super::{Deserialize, JsonSchema, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Animation {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enter: Option<Motion>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit: Option<Motion>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeat: Option<Motion>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Motion {
    /// Enter/exit use EDGES. A repeating motion uses LOOPS only.
    #[schemars(extend("enum"=["fade","left","right","up","down","zoomIn","zoomOut","pop","spin","flip","swing","squash","drop","rise","pulse","float","breathe","blink"]))]
    pub kind: String,
    /// Enter/exit duration or repeat period. A loop needs at least three samples.
    #[schemars(range(min = 1, max = 3600))]
    pub frames: u64,
}

impl Animation {
    pub const EDGES: [&'static str; 14] = [
        "fade", "left", "right", "up", "down", "zoomIn", "zoomOut", "pop", "spin", "flip", "swing",
        "squash", "drop", "rise",
    ];
    pub const LOOPS: [&'static str; 6] = ["pulse", "float", "swing", "spin", "breathe", "blink"];

    pub fn is_empty(&self) -> bool {
        self.enter.is_none() && self.exit.is_none() && self.repeat.is_none()
    }

    pub fn valid(&self) -> bool {
        [&self.enter, &self.exit]
            .into_iter()
            .flatten()
            .all(|m| (1..=3600).contains(&m.frames) && Self::EDGES.contains(&m.kind.as_str()))
            && self.repeat.as_ref().is_none_or(|m| {
                (3..=3600).contains(&m.frames) && Self::LOOPS.contains(&m.kind.as_str())
            })
    }

    /// Short trims keep their settings. Fit the two ramps proportionally
    /// around at least one frame of the unmodified pose.
    pub fn edge_frames(&self, duration: u64) -> (u64, u64) {
        let a = self.enter.as_ref().map_or(0, |m| m.frames.min(3600));
        let b = self.exit.as_ref().map_or(0, |m| m.frames.min(3600));
        let max = duration.saturating_sub(1);
        if a + b <= max {
            return (a, b);
        }
        let first = (max * a + (a + b) / 2) / (a + b);
        (first, max - first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editorial::{TextStyle, Transform};
    fn motion(kind: &str, frames: u64) -> Option<Motion> {
        Some(Motion {
            kind: kind.into(),
            frames,
        })
    }

    #[test]
    fn animation_is_optional_bounded_and_typed_by_slot() {
        for v in [
            serde_json::to_value(Transform::default()).unwrap(),
            serde_json::to_value(TextStyle::default()).unwrap(),
        ] {
            assert!(v.get("animation").is_none());
        }
        let mut a = Animation {
            enter: motion("zoomIn", 24),
            exit: motion("fade", 12),
            repeat: motion("float", 60),
        };
        assert!(a.valid());
        assert_eq!(a.edge_frames(37), (24, 12));
        assert_eq!(a.edge_frames(10), (6, 3));
        assert_eq!(a.edge_frames(1), (0, 0));
        let encoded = serde_json::to_string(&a).unwrap();
        assert_eq!(serde_json::from_str::<Animation>(&encoded).unwrap(), a);
        for bad in [
            motion("pulse", 2),
            motion("fade", 60),
            motion("blink", 3601),
            motion("arbitrary", 24),
        ] {
            a.repeat = bad;
            assert!(!a.valid());
        }
        a.repeat = None;
        a.enter = motion("pulse", 25);
        assert!(!a.valid());
    }
}

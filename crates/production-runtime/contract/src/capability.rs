//! Operator capabilities backed by installed runtime adapters.
use crate::{Id, Rect, Set};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TikTokReview {
    #[serde(default = "review_version")]
    #[schemars(range(min = 1, max = 1))]
    pub version: u8,
    pub layouts: BTreeMap<Id, ReviewPlacement>,
    #[serde(default = "ReviewAction::all")]
    pub actions: BTreeSet<ReviewAction>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ReviewPlacement {
    /// Layout-local pixel bounds for the grid and optional playback overlay.
    pub grid: Rect,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<Rect>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum ReviewAction {
    LoadProfile,
    PageGrid,
    PlayPost,
    ClearGrid,
}

impl ReviewAction {
    pub fn all() -> BTreeSet<Self> {
        [Self::LoadProfile, Self::PageGrid, Self::PlayPost, Self::ClearGrid].into()
    }
}

fn review_version() -> u8 { 1 }

impl TikTokReview {
    pub fn check(&self, set: &Set) -> Result<(), String> {
        if self.version != 1 {
            return Err(format!("unsupported TikTok review version {}", self.version));
        }
        if self.layouts.is_empty() {
            return Err("TikTok review requires a target layout".into());
        }
        for (id, placement) in &self.layouts {
            let layout = set.layouts.get(id).ok_or_else(|| format!("unknown TikTok review layout {id}"))?;
            for rect in [Some(placement.grid), placement.player].into_iter().flatten() {
                if ![rect.x, rect.y, rect.width, rect.height].into_iter().all(f64::is_finite)
                    || rect.x < 0. || rect.y < 0. || rect.width <= 0. || rect.height <= 0.
                    || rect.x + rect.width > f64::from(layout.width)
                    || rect.y + rect.height > f64::from(layout.height)
                {
                    return Err(format!("TikTok review bounds fall outside layout {id}"));
                }
            }
        }
        Ok(())
    }
}

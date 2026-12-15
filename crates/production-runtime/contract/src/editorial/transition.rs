//! The incoming picture owns the transition. Linked audio uses a hard cut
//! unless opted into the same interval. Neither changes stored clip edits.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum TransitionAlignment {
    /// First transition frame is at the edit. Original document behaviour.
    #[default]
    Start,
    /// The extra frame of an odd-length transition follows the edit.
    Center,
    /// First fully incoming frame is at the edit.
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CutHandles {
    /// Available earlier frames on the incoming clip.
    pub before: u64,
    /// Available later frames on the outgoing clip.
    pub after: u64,
}

impl CutHandles {
    pub fn limit(self, align: TransitionAlignment) -> u64 {
        match align {
            TransitionAlignment::Start => self.after,
            TransitionAlignment::Center => self
                .before
                .saturating_mul(2)
                .saturating_add(1)
                .min(self.after.saturating_mul(2)),
            TransitionAlignment::End => self.before,
        }
    }

    /// Clip boundaries are hard limits. Don't let neighbouring transitions
    /// consume the same stretch of picture or silently shorten an edit.
    pub(super) fn between(edit: &Edit, prev: &Clip, incoming: &Clip) -> Self {
        let occupied = prev.transition.as_ref().map_or(0, Transition::after);
        let spare = edit.assets.get(&prev.asset).map_or(0, |a| {
            a.frames
                .saturating_sub(prev.source_in)
                .saturating_sub(prev.duration)
        });
        Self {
            before: incoming
                .source_in
                .min(prev.duration.saturating_sub(occupied)),
            after: spare.min(incoming.duration),
        }
    }
}

impl Edit {
    pub(super) fn can_crossfade(&self, prev: &Clip, incoming: &Clip) -> bool {
        [prev, incoming]
            .iter()
            .all(|c| self.assets.get(&c.asset).is_some_and(|a| a.audio))
    }

    pub fn audio_crossfade_available(&self, c: &Clip) -> bool {
        c.lane > 0
            && self.clips.iter().any(|prev| {
                prev.lane == c.lane && prev.end() == c.start && self.can_crossfade(prev, c)
            })
    }

    pub fn outgoing_transition(&self, c: &Clip) -> Option<&Transition> {
        if c.lane <= 0 {
            return None;
        }
        self.clips
            .iter()
            .find(|n| n.lane == c.lane && n.start == c.end())
            .and_then(|n| n.transition.as_ref())
    }

    pub fn linked_audio<'a>(&self, c: &'a Clip) -> std::borrow::Cow<'a, Clip> {
        c.linked_audio(self.outgoing_transition(c))
    }

    pub fn cut_handles(&self, c: &Clip) -> Option<CutHandles> {
        if c.lane <= 0 || !self.assets.get(&c.asset).is_some_and(|a|a.video) {
            return None;
        }
        let prev = self
            .clips
            .iter()
            .find(|p| p.lane == c.lane && p.end() == c.start && p.id != c.id)?;
        let mut handles = CutHandles::between(self, prev, c);
        if let Some(next) = self
            .clips
            .iter()
            .find(|p| p.lane == c.lane && p.start == c.end() && p.id != c.id)
        {
            handles.after = handles
                .after
                .min(next.picture_start().saturating_sub(c.start));
        }
        Some(handles)
    }
}

impl Transition {
    pub const KINDS: [&'static str; 7] =
        ["Dissolve", "Wipe", "Dip", "Slide", "Zoom", "Flash", "Blur"];
    pub fn kind_for(name: &str) -> Option<&'static str> {
        let name = name.trim();
        let name = name
            .rsplit_once(' ')
            .filter(|(_, suffix)| suffix.eq_ignore_ascii_case("transition"))
            .map_or(name, |(kind, _)| kind);
        ["dissolve", "wipe", "dip", "slide", "zoom", "flash", "blur"]
            .into_iter()
            .find(|kind| kind.eq_ignore_ascii_case(name))
    }
    pub fn directional(&self) -> bool {
        matches!(self.kind.as_str(), "wipe" | "slide")
    }
    pub fn before(&self) -> u64 {
        match self.alignment {
            TransitionAlignment::Start => 0,
            TransitionAlignment::Center => self.frames / 2,
            TransitionAlignment::End => self.frames,
        }
    }
    pub fn after(&self) -> u64 {
        self.frames - self.before()
    }
    pub fn range(&self, cut: u64) -> std::ops::Range<u64> {
        cut.saturating_sub(self.before())..cut.saturating_add(self.after())
    }
}

impl Clip {
    /// Compile complementary linear gain ramps for monitoring, waveform
    /// display and export. The original trim points and fades stay editable.
    pub fn linked_audio(&self, outgoing: Option<&Transition>) -> std::borrow::Cow<'_, Clip> {
        let incoming = self.transition.as_ref().filter(|t| t.audio_crossfade);
        let outgoing = outgoing.filter(|t| t.audio_crossfade);
        if incoming.is_none() && outgoing.is_none() {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut a = self.clone();
        if let Some(t) = incoming {
            // A pointer gesture can briefly move beyond valid handles.
            let head = t.before().min(self.start).min(self.source_in);
            a.start -= head;
            a.source_in -= head;
            a.duration += head;
            a.fade_in = t.frames;
        }
        if let Some(t) = outgoing {
            a.duration += t.after();
            a.fade_out = t.frames;
        }
        std::borrow::Cow::Owned(a)
    }

    pub fn picture_start(&self) -> u64 {
        self.start
            .saturating_sub(self.transition.as_ref().map_or(0, Transition::before))
    }
    pub fn picture_source(&self, frame: u64) -> u64 {
        self.source_in
            .saturating_add(frame)
            .saturating_sub(self.start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use TransitionAlignment::*;

    fn timeline() -> Edit {
        let mut e = Edit::default();
        e.assets.insert(
            "a".into(),
            Asset {
                id: "a".into(),
                hash: "b".repeat(64),
                name: "Original".into(),
                video: true,
                frames: 100,
                width: 320,
                height: 180,
                ..Default::default()
            },
        );
        for (i, source_in) in [48, 9, 25].into_iter().enumerate() {
            e.clips.push(Clip {
                id: format!("c{i}"),
                asset: "a".into(),
                lane: 1,
                source_in,
                start: i as u64 * 30,
                duration: 30,
                ..Default::default()
            });
        }
        e.validate().unwrap();
        e
    }

    #[test]
    fn handles_are_real_bounds_and_center_uses_both_sources() {
        let mut e = timeline();
        let h = e.cut_handles(&e.clips[1]).unwrap();
        assert_eq!((h.before, h.after), (9, 22));
        for (alignment, frames) in [(Start, 22), (Center, 19), (End, 9)] {
            assert_eq!(h.limit(alignment), frames);
            let value = Transition {
                kind: "slide".into(),
                alignment,
                frames,
                ..Default::default()
            };
            let range = value.range(30);
            assert_eq!(range.end - range.start, frames);
            e.clips[1].transition = Some(value.clone());
            assert_eq!(e.clips[1].picture_start(), range.start);
            assert_eq!(e.clips[1].picture_source(30), 9);
            assert_eq!(e.clips[1].picture_source(range.start), 9 - value.before());
            e.validate().unwrap();
            e.clips[1].transition.as_mut().unwrap().frames += 1;
            assert!(e.validate().is_err());
        }
        let legacy: Transition = serde_json::from_str(r#"{"kind":"wipe","frames":4}"#).unwrap();
        assert_eq!(legacy.alignment, Start);
        assert_eq!(legacy.range(40), 40..44);
        assert!(serde_json::to_value(legacy)
            .unwrap()
            .get("alignment")
            .is_none());
    }

    #[test]
    fn crossfading_is_opt_in_and_requires_two_audio_sources() {
        let mut e = timeline();
        let t: Transition = serde_json::from_str(r#"{"kind":"wipe","frames":6}"#).unwrap();
        assert!(!t.audio_crossfade);
        assert!(serde_json::to_value(&t)
            .unwrap()
            .get("audioCrossfade")
            .is_none());
        e.clips[1].transition = Some(Transition {
            audio_crossfade: true,
            ..t
        });
        assert!(!e.audio_crossfade_available(&e.clips[1]));
        assert!(e.validate().unwrap_err().contains("sound on both"));
        let mut b = e.assets["a"].clone();
        b.id = "b".into();
        b.hash = "a".repeat(64);
        b.audio = true;
        e.assets.insert(b.id.clone(), b);
        e.clips[1].asset = "b".into();
        assert!(e.validate().is_err());
        e.assets.get_mut("a").unwrap().audio = true;
        assert!(e.audio_crossfade_available(&e.clips[1]));
        e.validate().unwrap();
        assert_eq!(
            serde_json::to_value(&e.clips[1].transition).unwrap()["audioCrossfade"],
            true
        );
    }

    #[test]
    fn two_crossfades_extend_only_the_audible_interval() {
        let mut e = timeline();
        e.assets.get_mut("a").unwrap().audio = true;
        e.clips[1].fade_in = 2;
        e.clips[1].fade_out = 5;
        for c in &mut e.clips[1..] {
            c.transition = Some(Transition {
                kind: "dip".into(),
                frames: 9,
                alignment: Center,
                audio_crossfade: true,
                ..Default::default()
            });
        }
        e.validate().unwrap();
        let a = e.linked_audio(&e.clips[1]);
        assert_eq!((a.start, a.source_in, a.duration), (26, 5, 39));
        assert_eq!((a.fade_in, a.fade_out), (9, 9));
        assert_eq!(e.linked_audio(&e.clips[0]).end(), 35);
        assert_eq!(e.linked_audio(&e.clips[2]).start, 56);
        for c in &mut e.clips[1..] {
            c.transition.as_mut().unwrap().audio_crossfade = false;
        }
        assert_eq!(e.linked_audio(&e.clips[1]).as_ref(), &e.clips[1]);
        assert_eq!((e.clips[1].fade_in, e.clips[1].fade_out), (2, 5));
    }

    #[test]
    fn adjacent_transitions_cannot_overlap_and_invalid_assistant_batch_is_atomic() {
        let mut e = timeline();
        e.clips[2].transition = Some(Transition {
            kind: "blur".into(),
            frames: 23,
            alignment: End,
            ..Default::default()
        });
        assert_eq!(e.cut_handles(&e.clips[1]).unwrap().after, 7);
        let request = |frames| {
            Transaction::parse(format!(r#"{{"expected":0,"operations":[{{"op":"transition","id":"c1","value":{{"kind":"slide","frames":{frames},"alignment":"start","direction":"down","curve":"ease"}}}}]}}"#).as_bytes()).unwrap().apply(&e)
        };
        assert!(request(8).is_err());
        assert!(e.clips[1].transition.is_none());
        let next = request(7).unwrap();
        assert_eq!(
            next.clips[1].transition.as_ref().unwrap().direction,
            WipeDirection::Down
        );
        assert_eq!(next.cut_handles(&next.clips[2]).unwrap().before, 23);
        let mut invalid = next;
        invalid.clips[1].transition.as_mut().unwrap().frames = u64::MAX;
        assert!(invalid.validate().is_err());
    }
}

//! Source frames required by the edit, in playback priority order.
//! A trim never requires us to transcode the unused parts of a camera roll.
use super::*;

pub(super) const MAX_WINDOWS: usize = 24;
pub(super) const MAX_FRAMES: u64 = 900;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Window<'a> {
    pub id: &'a str,
    pub first: u64,
    pub end: u64,
}

impl Window<'_> {
    pub fn len(&self) -> u64 { self.end - self.first }
}

pub(super) struct Plan<'a> {
    pub windows: Vec<Window<'a>>,
    pub complete: bool,
}

// A photograph has one immutable sample even if several clips reference
// different ranges. The clip's own clock still drives transforms and fades.
pub(super) fn still(name: &str) -> bool {
    Path::new(name).extension().and_then(|v| v.to_str()).is_some_and(|ext|
        ["png","jpg","jpeg"].iter().any(|v|ext.eq_ignore_ascii_case(v)))
}

pub(super) fn plan(e: &Edit, position: u64) -> Plan<'_> {
    let position = position.min(e.duration().saturating_sub(1));
    let step = (u64::from(e.fps)*6).clamp(1,180);
    let mut requests = Vec::new();
    let mut complete = true;
    // Align each window to its clip, not the continuously changing playhead.
    // Bound the number of requests even for a multi-hour source.
    let mut add = |id, start:u64, duration:u64, offset:u64, hold:u64| {
        let Some(last) = e.assets.get(id).and_then(|a|a.frames.checked_sub(1)) else {
            complete=false;
            return;
        };
        if still(&e.assets[id].name) {
            let priority = if position < start {(1,start-position)}
                else if position >= start+duration {(2,position-(start+duration))} else {(0,0)};
            requests.push((priority,Window{id, first:0, end:1}));
            return;
        }
        let first = offset.min(last);
        let length = duration.saturating_sub(hold).max(1).min(last-first+1);
        let current = position.saturating_sub(start).saturating_sub(hold).min(length-1);
        let center = current / step * step;
        let lo = center.saturating_sub(MAX_FRAMES/step*step);
        let hi = length.min(center+MAX_FRAMES+step);
        complete &= lo==0 && hi==length;
        for i in (lo..hi).step_by(step as usize) {
            let n=step.min(length-i);
            let from=if i==0 {start} else {start+hold+i};
            let to=if i+n==length {start+duration} else {start+hold+i+n};
            let priority = if position < from {(1,from-position)}
                else if position>=to {(2,position-to)} else {(0,0)};
            requests.push((priority,Window{id,first:first+i,end:first+i+n}));
        }
    };
    for c in e.clips.iter().filter(|c| e.visible(c)) {
        let start=c.picture_start();
        add(c.asset.as_str(),start,c.end()+render::tail(e,c)-start,c.picture_source(start),0);
    }
    for t in &e.titles {
        if let Some(m)=&t.style.motion {
            for id in &m.inputs {
                add(id.as_str(),t.start,t.end()-t.start, m.offset.max(0) as u64,
                    m.offset.min(0).unsigned_abs());
            }
        }
    }
    requests.sort_by_key(|(priority,_)|*priority);
    let mut windows:Vec<Window<'_>>=Vec::new();
    let mut budget=MAX_FRAMES;
    for (_,w) in requests {
        if windows.iter().any(|v|v.id==w.id && v.first<=w.first && v.end>=w.end) {continue}
        // A short insert can occur before a longer use of the same take.
        // Extend that reader instead of spending a second slot for the overlap.
        if let Some(v)=windows.iter_mut().find(|v|v.id==w.id && v.first<w.end && w.first<v.end
            && v.end.max(w.end)-v.first.min(w.first)<=step) {
            let merged=Window{id:w.id,first:v.first.min(w.first),end:v.end.max(w.end)};
            let extra=merged.len()-v.len();
            if extra<=budget {
                budget-=extra;
                *v=merged;
                continue;
            }
        }
        if windows.len()>=MAX_WINDOWS || w.len()>budget {complete=false; continue}
        budget-=w.len();
        windows.push(w);
    }
    Plan{windows,complete}
}

#[cfg(test)]
mod tests {
    use super::*;
    use producer_production_contract::editorial::{Asset, Clip, Transition, TransitionAlignment};

    fn shots(count:u64,duration:u64) -> Edit {
        let mut e=Edit{fps:30,..Default::default()};
        for n in 0..count {
            let id=format!("roll-{n}");
            e.assets.insert(id.clone(), Asset{id:id.clone(),video:true,frames:108000,..Default::default()});
            e.clips.push(Clip{id:format!("c{n}"),asset:id,lane:1,start:n*duration,
                duration,source_in:1200,..Default::default()});
        }
        e
    }

    #[test]
    fn long_repeated_graphics_cost_one_sample() {
        let mut e=shots(3,2400);
        for c in &mut e.clips { c.asset="roll-0".into(); }
        e.assets.get_mut("roll-0").unwrap().name="Logo.PNG".into();
        let p=plan(&e,4000);
        assert!(p.complete);
        assert_eq!(p.windows, [Window{id:"roll-0",first:0,end:1}]);
    }

    #[test]
    fn twelve_shots_on_long_originals_use_only_the_visible_frames() {
        let e=shots(12,37);
        let p=plan(&e,90);
        assert!(p.complete);
        assert_eq!(p.windows.len(),12);
        assert_eq!(p.windows[0],Window{id:"roll-2",first:1200,end:1237});
        assert_eq!(p.windows.iter().map(Window::len).sum::<u64>(),444);
    }

    #[test]
    fn distant_cuts_share_an_original_without_decoding_the_gaps() {
        let mut e=shots(4,150);
        for (c,start) in e.clips.iter_mut().zip([90,1455,2810,90]) {
            c.asset="roll-0".into();
            c.source_in=start;
        }
        let p=plan(&e,310);
        assert!(p.complete);
        assert_eq!(p.windows.len(),3);
        assert_eq!(p.windows[0],Window{id:"roll-0",first:2810,end:2960});
        assert_eq!(p.windows.iter().map(Window::len).sum::<u64>(),450);
    }

    #[test]
    fn transitions_include_both_real_handles() {
        let mut e=shots(2,90);
        e.clips[1].transition=Some(Transition{kind:"dissolve".into(),frames:20,
            alignment:TransitionAlignment::Center,..Default::default()});
        let p=plan(&e,89);
        assert_eq!(p.windows[0],Window{id:"roll-0",first:1200,end:1300});
        assert_eq!(p.windows[1],Window{id:"roll-1",first:1190,end:1290});
    }

    #[test]
    fn earlier_insert_shares_the_reader_with_a_longer_take() {
        let mut e=shots(25,20);
        e.clips[0].source_in=1215;
        e.clips[1].asset="roll-0".into();
        let p=plan(&e,0);
        assert!(p.complete);
        assert_eq!(p.windows.len(),MAX_WINDOWS);
        assert_eq!(p.windows[0],Window{id:"roll-0",first:1200,end:1235});
    }

    #[test]
    fn long_edits_reprioritize_on_seek_without_unbounded_work() {
        for (e,at) in [(shots(1,100000),96001),(shots(200,15),2000)] {
            let p=plan(&e,at);
            assert!(!p.complete);
            let c=e.clips.iter().find(|c|c.start<=at && at<c.end()).unwrap();
            assert_eq!(p.windows[0].id,c.asset);
            assert!((p.windows[0].first..p.windows[0].end).contains(&c.picture_source(at)));
            assert!(p.windows.len()<=MAX_WINDOWS);
            assert!(p.windows.iter().map(Window::len).sum::<u64>()<=MAX_FRAMES);
        }
    }
}

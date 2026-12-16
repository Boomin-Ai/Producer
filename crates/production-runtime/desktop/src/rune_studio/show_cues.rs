use super::*;
use producer_production_contract::{Action, ControlScope, Set};

pub(super) fn rows(owner: &str, set: &Set, on_output: bool, snapshot: &crate::engine::Snapshot) -> Option<El> {
    let mut list = col().gap(4.);
    let mut found = false;
    for control in &set.controls {
        if !matches!(control.scope, ControlScope::EntireSet) { continue; }
        let Some([Action::EmitCue { cue }]) = set.actions.get(&control.action).map(Vec::as_slice) else { continue };
        let Some(default) = crate::global_cues::default_visibility(set, cue) else { continue };
        let shown = snapshot.global_cues.get(owner).and_then(|values| values.get(cue)).copied().unwrap_or(default);
        let waiting = on_output && snapshot.cue_media_status.as_ref().is_some_and(|(id, status)| id == owner && status.get(cue) == Some(&false));
        let cue_id = cue.clone();
        let set_id = owner.to_owned();
        let take = button(format!("show-cue-{}", control.id), if shown { "Clear" } else { "Show" }, shown, move |s| {
            s.send(RoomCommand::GlobalCue { set: set_id.clone(), cue: cue_id.clone(), visible: !shown });
        }).disabled(!on_output || (!shown && waiting));
        list = list.child(row().items_center().gap(5.)
            .child(title(control.label.clone(), 12., 550., if shown { MINT } else { TEXT }).min_w(0.).grow(1.))
            .child(if waiting && !shown { title("Waiting for media", 11., 500., MUTED) } else { el() }).child(take));
        found = true;
    }
    found.then_some(list)
}

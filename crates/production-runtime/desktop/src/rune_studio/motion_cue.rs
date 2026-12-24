//! Explicit local output action. Timeline changes never trigger a live cue.
use super::*;
use crate::engine::motion_output::Status;
use producer_production_contract::editorial::Title;

fn clear(s: &mut Studio) {
    if let Some(live) = &s.live {
        live.handle.motion.clear();
    }
}

pub(super) fn monitor(s: &Studio) -> Option<El> {
    let bus = &s.live.as_ref()?.handle.motion;
    let (label, help) = match bus.status(None) {
        Status::Playing(name) => ("Clear Motion", format!("Remove {name} from both outputs")),
        Status::Preparing => ("Cancel Motion", "Cancel preparing the live overlay".into()),
        _ => return None,
    };
    Some(
        button("monitor-clear-motion", label, true, clear)
            .h(24.)
            .help(help),
    )
}

pub(super) fn controls(s: &Studio, t: &Title) -> El {
    actions(s, t, "motion")
}

// Keep only the local choice. Always resolve the current title so that edits,
// undo and timeline switches cannot leave a stale copy in a set.
pub(super) fn picker(s: &Studio, set: &str) -> Option<El> {
    let chosen = s.motion_pickers.get(set);
    let mut cues: Vec<_> = s.nle.edit.titles.iter().filter(|t|
        t.style.motion.as_ref().is_some_and(|m| m.composition.is_some() && m.world.is_none())
    ).collect();
    if cues.is_empty() { return None }
    let owner = set.to_owned();
    let open = chosen.is_some();
    let mut body = col().min_w(0.).gap(4.).child(super::panels::set_accordion_header(
        "set-motion-toggle", "Motion cues", &cues.len().to_string(), open, move |s| {
            if open { s.motion_pickers.remove(&owner); }
            else { s.motion_pickers.insert(owner.clone(), String::new()); }
        }
    ));
    let Some(chosen) = chosen else { return Some(body) };
    cues.sort_by_key(|t| t.start);
    let current = cues.iter().position(|t| &t.id == chosen).unwrap_or(0);
    let cue = cues[current];
    let mut header = row().items_center().gap(4.).min_w(0.);
    let select = |index: usize, label: &'static str, key: &'static str| {
        let id = cues[index].id.clone();
        let owner = set.to_owned();
        button(key, label, false, move |s| {
            s.motion_pickers.insert(owner.clone(), id.clone());
        }).w(28.)
    };
    if cues.len() > 1 {
        header = header.child(select((current+cues.len()-1)%cues.len(), "‹", "set-motion-prev").help("Previous cue"));
    }
    header = header.child(title(&cue.text,12.,620.,TEXT).min_w(0.).w(0.).grow(1.).help_when_truncated(cue.text.clone()));
    if cues.len() > 1 {
        header = header.child(select((current+1)%cues.len(), "›", "set-motion-next").help("Next cue"));
    }
    Some(body.child(header).child(title(format!("Timeline · {} of {} · {:.1}s",current+1,cues.len(),cue.duration as f64 / s.nle.edit.fps.max(1) as f64),11.,500.,MUTED))
        .child(actions(s, cue, "set-motion")))
}

fn actions(s: &Studio, t: &Title, prefix: &str) -> El {
    let Some(live) = &s.live else { return row() };
    let bus = &live.handle.motion;
    let mut body = col().w_full().gap(4.);
    let status = bus.status(Some(t));
    let confirm = matches!(status, Status::Armed);
    match status {
        Status::Preparing => {
            return button(format!("{prefix}-cancel"), "Preparing Motion · Cancel", true, clear).w_full()
        }
        Status::Playing(name) => {
            return body
                .child(title(format!("On output · {name}"), 11., 650., MINT))
                .child(button(format!("{prefix}-clear"), "Clear Motion", true, clear).w_full())
        }
        Status::Failed(msg) => body = body.child(title(msg, 11., 500., MUTED).wrap()),
        _ => {}
    }
    if t.style.motion.as_ref().is_some_and(|m| m.world.is_some()) {
        return body.child(
            title("Use Set controls for live 3D.", 11., 500., MUTED)
                .help("Camera moves and screen video play in timeline preview and export."),
        );
    }
    let revision = live.snapshot.program_revision;
    let fps = s.nle.edit.fps;
    let draft = t.clone();
    let mut line = row().w_full().gap(4.).items_center();
    if confirm {
        body = body.child(title("Show this overlay on both outputs?", 11., 600., MINT).wrap());
        line = line.child(button(format!("{prefix}-disarm"), "Cancel", false, clear));
    }
    let action=button(
        if confirm{format!("{prefix}-confirm")}else{format!("{prefix}-show")},
        if confirm{"Confirm show"}else{"Show on output…"},
        confirm, move |s|{
            let Some(live)=&s.live else{return};
            if live.snapshot.program_revision != revision
                || s.nle.edit.fps!=fps
                || s.nle.inspector_preview().is_some()
                || !s.nle.edit.titles.contains(&draft) { return }
            if confirm {
                live.handle.motion.confirm(&draft,fps,revision);
            }else{
                live.handle.motion.arm(&draft,fps,revision);
            }
        }
    ).disabled(s.nle.inspector_preview().is_some()).grow(1.)
        .help("Play once over Program, starting at the beginning of this composition. Live audio stays unchanged.");
    body.child(line.child(action))
}

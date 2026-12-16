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
    let Some(live) = &s.live else { return row() };
    let bus = &live.handle.motion;
    let mut body = col().w_full().gap(4.);
    let status = bus.status(Some(t));
    let confirm = matches!(status, Status::Armed);
    match status {
        Status::Preparing => {
            return button("motion-cancel", "Preparing Motion · Cancel", true, clear).w_full()
        }
        Status::Playing(name) => {
            return body
                .child(title(format!("On output · {name}"), 11., 650., MINT))
                .child(button("motion-clear", "Clear Motion", true, clear).w_full())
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
        line = line.child(button("motion-disarm", "Cancel", false, clear));
    }
    let action=button(
        if confirm{"motion-confirm"}else{"motion-show"},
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

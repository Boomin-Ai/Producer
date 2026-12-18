//! Motion and text keys live on the title’s local clock.
use super::*;

fn move_key(keys: &mut [Keyframe], property: &str, at: u64, dest: u64, duration: u64) -> bool {
    if dest >= duration || keys.iter().any(|k| k.property == property && k.at == dest) {
        return false;
    }
    let Some(key) = keys
        .iter_mut()
        .find(|k| k.property == property && k.at == at)
    else {
        return false;
    };
    key.at = dest;
    keys.sort_by_key(|k| k.at);
    true
}

pub(super) fn controls(
    s: &Studio,
    target: &Target,
    name: &'static str,
    timing: Timing,
    at: u64,
) -> El {
    let mut target = target.clone();
    let range = 0..timing.duration;
    let available = |dest: &u64| {
        range.contains(dest)
            && !target
                .keys()
                .iter()
                .any(|k| k.property == name && k.at == *dest)
    };
    let mut available = available;
    let left = at.checked_sub(1).filter(&mut available);
    let right = at.checked_add(1).filter(&mut available);
    let state = &s.nle.ui.title.as_ref().unwrap().motion;
    let editor = state
        .time_input
        .as_ref()
        .filter(|(p, f, _)| *p == name && *f == at);
    let exact = editor
        .and_then(|(_, _, input)| input.text.trim().parse().ok())
        .filter(available);
    let rev = s.nle.edit.revision;
    let timeline = s.nle.timeline_id().to_owned();
    let move_to = move |s: &mut Studio, dest: Option<u64>| {
        let Some(dest) = dest else { return };
        let mut next = target.clone();
        let Some(selected) = titles::selected(s) else {
            return;
        };
        let id = match &next {
            Target::Graphic(t) | Target::Layer(t, _) => &t.id,
            _ => return,
        };
        if &selected.id != id
            || s.nle.edit.revision != rev
            || s.nle.timeline_id() != timeline
            || s.nle.reviewed().is_some()
            || s.nle.position != timing.start + at
            || !move_key(next.keys(), name, at, dest, timing.duration)
        {
            return;
        }
        s.nle.ui.title.as_mut().unwrap().motion.time_input = None;
        s.nle.apply(vec![next.op()]);
        if s.nle.edit.revision != rev {
            s.nle.seek(timing.start + dest);
        }
    };
    let line = row().w_full().gap(3.).items_center();
    if let Some((_, _, input)) = editor {
        let save = move_to.clone();
        return line
            .child(
                text_input(input, TextStyle::new(11., 550.))
                    .key(format!("frame-entry-{name}"))
                    .label("Keyframe time")
                    .help(format!(
                        "Enter a free frame from 0 to {}",
                        timing.duration - 1
                    ))
                    .w(0.)
                    .grow(1.)
                    .h(24.)
                    .px(4.)
                    .radius(4.)
                    .fill(color(BG))
                    .color(color(WHITE))
                    .border(1., color(if exact.is_some() { MINT } else { LINE }))
                    .on_edit(|s: &mut Studio| {
                        &mut s
                            .nle
                            .ui
                            .title
                            .as_mut()
                            .unwrap()
                            .motion
                            .time_input
                            .as_mut()
                            .unwrap()
                            .2
                    })
                    .on_submit(move |s: &mut Studio, _| save(s, exact)),
            )
            .child(
                chip(&format!("frame-set-{name}"), "Move", true, move |s| {
                    move_to(s, exact)
                })
                .disabled(exact.is_none()),
            )
            .child(chip(
                &format!("frame-cancel-{name}"),
                "Cancel",
                false,
                |s| {
                    if let Some(ui) = s.nle.ui.title.as_mut() {
                        ui.motion.time_input = None;
                    }
                },
            ));
    }
    let backward = move_to.clone();
    line.child(
        chip(&format!("key-prev-{name}"), "−1f", false, move |s| {
            backward(s, left)
        })
        .disabled(left.is_none())
        .help("Move key one frame earlier"),
    )
    .child(
        chip(
            &format!("key-time-{name}"),
            &format!("Frame {at}"),
            false,
            |_| {},
        )
        .grow(1.)
        .help("Move key to an exact local frame")
        .on_press_tx(move |s: &mut Studio, tx| {
            if let Some(ui) = s.nle.ui.title.as_mut() {
                let mut edit = TextEdit::new(at.to_string());
                edit.set_selection(0, edit.text.len());
                ui.motion.time_input = Some((name, at, edit));
                tx.focus(&format!("frame-entry-{name}"), false);
            }
        }),
    )
    .child(
        chip(&format!("key-next-{name}"), "+1f", false, move |s| {
            move_to(s, right)
        })
        .disabled(right.is_none())
        .help("Move key one frame later"),
    )
}

#[test]
fn retime_key_preserves_easing_and_other_tracks() {
    let mut keys = vec![];
    put_key(&mut keys, "x", 7, 0.2);
    put_key(&mut keys, "y", 4, 0.1);
    put_key(&mut keys, "x", 1, 0.5);
    keys[2].easing = "bezier-321-678".into();
    let before = keys.clone();
    assert!(!move_key(&mut keys, "x", 7, 1, 10));
    assert!(!move_key(&mut keys, "x", 7, 10, 10));
    assert_eq!(keys, before);
    assert!(move_key(&mut keys, "x", 7, 0, 10));
    assert_eq!(keys[0].easing, "bezier-321-678");
    assert_eq!(keys[0].value, 0.2);
    assert_eq!(keys[1..], before[..2]);
    assert!(move_key(&mut keys, "x", 0, 4, 10));
}

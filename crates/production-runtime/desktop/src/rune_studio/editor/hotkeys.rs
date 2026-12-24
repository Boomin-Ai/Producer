//! Edit the draft just like any other Set property. Save and Discard own persistence.
use super::*;
use producer_production_contract::CameraHotkey::{self, *};

const ACTIONS: [(CameraHotkey, &str, &str); 15] = [
    (FlyForward, "Fly forward", "w"),
    (FlyBack, "Fly back", "s"),
    (TruckLeft, "Truck left", "a"),
    (TruckRight, "Truck right", "d"),
    (Raise, "Rise", "e"),
    (Lower, "Descend", "q"),
    (LookLeft, "Look left", "left"),
    (LookRight, "Look right", "right"),
    (LookUp, "Look up", "up"),
    (LookDown, "Look down", "down"),
    (OrbitLeft, "Orbit left", "j"),
    (OrbitRight, "Orbit right", "l"),
    (OrbitUp, "Orbit up", "i"),
    (OrbitDown, "Orbit down", "k"),
    (Reset, "Reset camera", "r"),
];

fn label(key: &str) -> String {
    match key {
        "left" => "←".into(),
        "right" => "→".into(),
        "up" => "↑".into(),
        "down" => "↓".into(),
        "off" => "Off".into(),
        _ => key.to_ascii_uppercase(),
    }
}

fn assign(e: &mut Editor, action: CameraHotkey, key: &str) {
    let bindings = &mut e.draft.camera_hotkeys;
    if !matches!(key, "off") && !CameraHotkey::valid_key(key) {
        return;
    }
    if bindings.get(key) == Some(&action) {
        return;
    }
    bindings.retain(|_, a| *a != action);
    if key != "off" {
        bindings.insert(key.into(), action);
    }
    e.changed();
}

pub(super) fn view(e: &Editor) -> El {
    let mut content = col().padding(10.).gap(6.)
        .child(title("Camera hotkeys", 14., 640., TEXT))
        .child(title("On Program, hold to move. Shift moves faster. Keys apply to every camera layout in this Set.", 11., 500., MUTED).wrap())
        .child(row().gap(5.)
            .child(button("camera-key-defaults", "Use defaults", false, |s| {
                if let Some(e) = &mut s.editor {
                    e.draft.camera_hotkeys = ACTIONS.iter().map(|&(a,_,k)| (k.into(),a)).collect();
                    e.changed();
                }
            }).grow(1.))
            .child(button("camera-key-clear", "Clear all", false, |s| {
                if let Some(e) = &mut s.editor {
                    e.draft.camera_hotkeys.clear();
                    e.changed();
                }
            }).disabled(e.draft.camera_hotkeys.is_empty())));
    if !e.pair.supports_set_camera(&e.draft) {
        content =
            content.child(title("This layout has no movable camera.", 11., 500., MUTED).wrap());
    }
    for (action, name, _) in ACTIONS {
        let id = format!("camera-key-{action:?}");
        let selected = e
            .draft
            .camera_hotkeys
            .iter()
            .find_map(|(key, a)| (*a == action).then_some(key.as_str()))
            .unwrap_or("off");
        let current = label(selected);
        let selected = selected.to_owned();
        let bindings = e.draft.camera_hotkeys.clone();
        let owner = e.id.clone();
        let picker = el()
            .key(id.clone())
            .role("button")
            .focusable(true)
            .label(format!("{name} · {current}"))
            .focus_ring(2., 1., color(MINT))
            .w(69.)
            .h(25.)
            .radius(5.)
            .fill(color(SURFACE))
            .hover_fill(color(theme::GRIP_HOVER))
            .child(
                row()
                    .w_full()
                    .h_full()
                    .px(6.)
                    .items_center()
                    .child(title(current, 12., 630., TEXT).grow(1.))
                    .child(panels::glyph("more", 14., MUTED)),
            )
            .on_press_tx(move |_: &mut Studio, tx| {
                let keys = ["off", "left", "right", "up", "down"]
                    .map(str::to_owned)
                    .into_iter()
                    .chain(('a'..='z').map(|c| c.to_string()));
                let items = keys.map(|key| {
                    let mut text = label(&key);
                    if let Some(a) = bindings.get(&key).filter(|&&a| a != action) {
                        if let Some((_, used, _)) = ACTIONS.iter().find(|(other, _, _)| other == a)
                        {
                            text.push_str(&format!("   ·   Reassign from {used}"));
                        }
                    }
                    (key, text)
                });
                let menu = rune::PopupMenu::picker(items, &selected);
                let owner = owner.clone();
                tx.popup_menu(menu, id.as_str(), move |s: &mut Studio, choice, _| {
                    if let (Some(e), Some(key)) = (s.editor.as_mut(), choice) {
                        if e.id == owner && !e.saving {
                            assign(e, action, key);
                        }
                    }
                });
            });
        content = content.child(
            row()
                .w_full()
                .items_center()
                .child(title(name, 12., 530., TEXT).grow(1.))
                .child(picker),
        );
    }
    content
}

#[test]
fn camera_hotkeys_edit_only_the_draft_and_reassign_conflicts() {
    let p = crate::model::RoomProject::demo();
    let set = p.production.sets["studio"].clone();
    assert!(set.camera_hotkeys.is_empty());
    let mut e = Editor::new("studio".into(), set.clone(), set, SetLayoutPair::default());
    assign(&mut e, FlyForward, "w");
    assign(&mut e, FlyForward, "up");
    assert!(!e.draft.camera_hotkeys.contains_key("w"));
    assign(&mut e, Raise, "up");
    assert_eq!(e.draft.camera_hotkeys["up"], Raise);
    assert!(e.saved.camera_hotkeys.is_empty());
    assign(&mut e, Raise, "off");
    assert_eq!(e.draft, e.saved);
}

#[test]
fn camera_hotkeys_picker_defaults_reassign_and_clear_in_a_narrow_inspector() {
    let root = tempfile::tempdir().unwrap();
    let mut state = Studio::new(root.path().into());
    let room = crate::model::RoomProject::demo();
    let set = room.production.sets["studio"].clone();
    state.editor = Some(Editor::new(
        "studio".into(),
        set.clone(),
        set,
        SetLayoutPair::default(),
    ));
    let mut rt = rune::Runtime::new(
        state,
        |s, _| view(s.editor.as_ref().unwrap()).w_full(),
        (226., 850.),
        rune::Env::default(),
    );
    rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
    rt.frame(0.);
    let click = |rt: &mut rune::Runtime<Studio>, name: &str| {
        let (x, y) = rt.find(name).unwrap();
        assert!((0. ..226.).contains(&x) && y < 850.);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.02);
    };
    click(&mut rt, "camera-key-defaults");
    assert_eq!(
        rt.state.editor.as_ref().unwrap().draft.camera_hotkeys.len(),
        ACTIONS.len()
    );
    click(&mut rt, "camera-key-FlyForward");
    rt.resolve_popup(Some("up")).unwrap();
    rt.frame(0.02);
    let bindings = &rt.state.editor.as_ref().unwrap().draft.camera_hotkeys;
    assert!(!bindings.contains_key("w"));
    assert_eq!(bindings["up"], FlyForward);
    click(&mut rt, "camera-key-clear");
    assert!(rt
        .state
        .editor
        .as_ref()
        .unwrap()
        .draft
        .camera_hotkeys
        .is_empty());
}

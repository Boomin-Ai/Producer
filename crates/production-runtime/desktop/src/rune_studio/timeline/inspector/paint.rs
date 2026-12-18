//! Exact color input alongside the existing title and word swatches.
use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Paint {
    Ink(Option<usize>),
    Background,
    Accent,
}

fn parse(text: &str) -> Option<String> {
    let value = text.trim();
    let hex = value.strip_prefix('#').unwrap_or(value);
    (hex.len() == 6 && hex.bytes().all(|c| c.is_ascii_hexdigit()))
        .then(|| format!("#{}", hex.to_ascii_uppercase()))
}

pub(super) fn controls(t: &Title, state: &State, channel: Paint) -> El {
    let (name, current) = match channel {
        Paint::Ink(word) => (
            "Text color",
            word.and_then(|i| t.style.words.iter().find(|w| w.index == i))
                .and_then(|w| w.color.as_ref())
                .unwrap_or(&t.color),
        ),
        Paint::Background => ("Background color", &t.style.background_color),
        Paint::Accent => ("Motion accent", &t.style.motion.as_ref().unwrap().accent),
    };
    let key = format!("custom-{name}");
    let Some((_, input)) = state
        .custom
        .as_ref()
        .filter(|(target, _)| *target == channel)
    else {
        let initial = current.clone();
        return row()
            .key(key)
            .role("button")
            .focusable(true)
            .label(format!("{name} {current}"))
            .help("Enter a custom hex color")
            .w_full()
            .items_center()
            .h(24.)
            .radius(5.)
            .px(6.)
            .gap(5.)
            .fill(color(SURFACE))
            .hover_fill(color(theme::ROW))
            .child(title(name, 11., 500., GRAY).grow(1.))
            .child(el().size(12., 12.).radius(3.).fill(color(
                u32::from_str_radix(current.trim_start_matches('#'), 16).unwrap_or(WHITE),
            )))
            .child(title(current.clone(), 11., 550., WHITE))
            .on_press_tx(move |s: &mut Studio, tx| {
                if let Some(ui) = s.nle.ui.title.as_mut() {
                    let mut entry = TextEdit::new(initial.clone());
                    entry.set_selection(0, entry.text.len());
                    ui.custom = Some((channel, entry));
                    tx.focus(name, false);
                }
            });
    };
    let mut next = t.clone();
    let hex = parse(&input.text);
    let valid = hex
        .as_ref()
        .is_some_and(|c| !current.eq_ignore_ascii_case(c));
    if let Some(hex) = hex {
        match channel {
            Paint::Ink(Some(index)) => word_style(&mut next, index).color = Some(hex),
            Paint::Ink(None) => next.color = hex,
            Paint::Background => next.style.background_color = hex,
            Paint::Accent => next.style.motion.as_mut().unwrap().accent = hex,
        }
    }
    row()
        .w_full()
        .items_center()
        .gap(3.)
        .child(
            field(name, input, |s| {
                &mut s.nle.ui.title.as_mut().unwrap().custom.as_mut().unwrap().1
            })
            .w(0.)
            .grow(1.)
            .h(25.)
            .placeholder("#RRGGBB", color(GRAY)),
        )
        .child(
            chip(&format!("{key}-apply"), "Apply", true, move |s| {
                if let Some(ui) = s.nle.ui.title.as_mut() {
                    ui.custom = None;
                }
                s.nle.apply(vec![Op::Title {
                    value: next.clone(),
                }]);
            })
            .disabled(!valid),
        )
        .child(chip(&format!("{key}-cancel"), "Cancel", false, |s| {
            if let Some(ui) = s.nle.ui.title.as_mut() {
                ui.custom = None;
            }
        }))
}

#[test]
fn motion_precision_hex_input() {
    assert_eq!(parse(" #78ff03 ").as_deref(), Some("#78FF03"));
    assert_eq!(parse("xyzabc"), None);
    assert_eq!(parse("##dcdeff"), None);
}

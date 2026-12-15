//! The same grading surface serves the dock and the lightweight live popover.
//! Live writes are targeted to the selected Program source only.
use super::*;
use crate::live_sources::Transform;

fn section(s: &Studio, panel: El, index: u8, name: &str, body: impl FnOnce() -> El) -> El {
    let mask = 1 << index;
    let folded = s.source_tools.folds & mask != 0;
    let panel = panel.child(el().w_full().h(1.).fill(color(LINE))).child(
        row()
            .key(format!("live-section-{index}"))
            .role("button")
            .focusable(true)
            .label(name.to_owned())
            .w_full()
            .h(24.)
            .gap(6.)
            .items_center()
            .radius(4.)
            .hover_fill(color(SURFACE))
            .child(glyph(
                if folded { "chevron-down" } else { "chevron-up" },
                12.,
                GRAY,
            ))
            .child(title(name.to_uppercase(), 10., 650., GRAY))
            .on_press(move |s: &mut Studio| s.source_tools.folds ^= mask),
    );
    if folded {
        panel
    } else {
        panel.child(body())
    }
}

pub(in crate::rune_studio) fn live_panel(s: &Studio, h: &Hit, width: f32, popup: bool) -> El {
    let source = source_tools::id(h);
    let has_input = s.live.as_ref().is_some_and(|l| {
        l.snapshot
            .project
            .lanes
            .iter()
            .any(|lane| lane.source == source)
    });
    let input = has_input && s.source_tools.input;
    let mut name = row()
        .w_full()
        .items_center()
        .gap(6.)
        .child(
            title(source_tools::name(s, h), 13., 650., WHITE)
                .grow(1.)
                .w(0.),
        )
        .child(title("On Program", 10., 600., MINT));
    if popup {
        name = name.child(
            button("close-live-inspector", "×", false, |s| {
                s.source_tools.popup = false
            })
            .label("Close live Inspector")
            .size(22., 22.)
            .px(2.),
        );
    }
    let mut panel = col()
        .key("live-inspector")
        .instant_changes()
        .w_full()
        .h_full()
        .min_w(0.)
        .padding(8.)
        .gap(5.)
        .child(name);
    if has_input {
        let key = source.to_owned();
        panel = panel.child(
            tabs()
                .child(tab("live-adjust", "Adjust", !input, |s| {
                    s.source_tools.input = false
                }))
                .child(tab("live-device", "Input", input, move |s| {
                    panels::load_camera_info(s, &key);
                    s.source_tools.input = true;
                })),
        );
    }
    let mut list = col()
        .key("live-inspector-scroll")
        .w_full()
        .grow(1.)
        .h(0.)
        .gap(4.);
    if input {
        list = list.child(panels::source_settings(s, source, false));
    } else {
        let subject = Subject::Live(h);
        let a = h.clone();
        let b = h.clone();
        let bypass = h.clone();
        let mode = if h.target.output == 0 {
            "Frame · Landscape"
        } else {
            "Frame · Portrait"
        };
        list = section(s, list, 0, mode, || {
            source_tools::frame_controls(s, h, width)
        });
        list = list
            .child(el().w_full().h(1.).fill(color(LINE)))
            .child(
                row()
                    .w_full()
                    .items_center()
                    .child(title("Input color", 11., 550., GRAY).grow(1.))
                    .child(
                        chip("live-bypass", "Bypass", h.value.grade_bypass, move |s| {
                            source_tools::apply(
                                s,
                                &bypass,
                                Transform {
                                    grade_bypass: !bypass.value.grade_bypass,
                                    ..bypass.value.clone()
                                },
                            );
                        })
                        .help("Compare with the source before input conversion and grading"),
                    ),
            )
            .child(
                tabs()
                    .child(tab("live-standard", "Standard", !h.value.slog3, move |s| {
                        source_tools::apply(
                            s,
                            &a,
                            Transform {
                                slog3: false,
                                ..a.value.clone()
                            },
                        );
                    }))
                    .child(
                        tab("live-slog3", "S-Log3", h.value.slog3, move |s| {
                            source_tools::apply(
                                s,
                                &b,
                                Transform {
                                    slog3: true,
                                    ..b.value.clone()
                                },
                            );
                        })
                        .help("Sony S-Log3 / S-Gamut3.Cine → Rec. 709"),
                    ),
            );
        if h.value.grade_bypass {
            list = list.child(title(
                "Color bypassed · Tap Bypass to restore",
                11.,
                550.,
                0xffbc5c,
            ));
        } else if h.value.slog3 {
            list = list.child(title("S-Gamut3.Cine → Rec. 709", 11., 550., MINT));
        }
        list = section(s, list, 1, "Grade", || grade(s, subject, width));
        list = section(s, list, 2, "Curves", || curves::panel(s, subject, width));
    }
    panel.child(list.scroll(Default::default()))
}

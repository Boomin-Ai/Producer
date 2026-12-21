//! The same grading surface serves the dock and the lightweight live popover.
//! Source adjustments target the selected Program source. Resonance edits the mounted set.
use super::*;
use crate::rune_studio::panel_frame as frame;
use crate::live_sources::Transform;

pub(super) fn section(s: &Studio, panel: El, index: u8, name: &str, body: impl FnOnce() -> El) -> El {
    let mask = 1 << index;
    use crate::workspace::PanelView::*;
    let view=s.panel_view(PanelId::Inspector);
    let folded=match view {
        Compact=>s.nle.ui.compact_live_groups & mask == 0,
        Focus=>s.nle.ui.focus_live_groups & mask == 0,
        Expanded=>s.nle.ui.expanded_live_folds & mask != 0,
        _=>s.source_tools.folds & mask != 0,
    };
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
            .radius(frame::CONTROL)
            .hover_fill(color(SURFACE))
            .child(glyph(
                if folded { "chevron-down" } else { "chevron-up" },
                12.,
                GRAY,
            ))
            .child(title(name.to_uppercase(), 10., 650., GRAY))
            .on_press(move |s: &mut Studio| {
                match view {
                    Compact=>s.nle.ui.compact_live_groups ^= mask,
                    Focus=>s.nle.ui.focus_live_groups=if folded{mask}else{0},
                    Expanded=>s.nle.ui.expanded_live_folds ^= mask,
                    _=>s.source_tools.folds ^= mask,
                }
            }),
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
    let values = source_tools::resonance_values(s);
    let set = values.is_some() && s.source_tools.resonance;
    let input = !set && has_input && s.source_tools.input;
    let icon = match source { "movie" | "take" => "image", "screen" => "screen", _ => "camera" };
    let mut name = row()
        .w_full()
        .items_center()
        .gap(frame::GAP)
        .h(24.)
        .child(glyph(icon, 15., MUTED))
        .child(
            title(source_tools::name(s, h), 13., 650., WHITE)
                .grow(1.)
                .w(0.),
        )
        .child(frame::status("Program", true));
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
        .padding(frame::INSET)
        .gap(frame::GAP)
        .child(name);
    if has_input || values.is_some() {
        let mut pages = tabs().child(tab("live-adjust", "Adjust", !input && !set, |s| {
            s.source_tools.resonance = false;
            s.source_tools.input = false;
        }));
        if has_input {
            let key = source.to_owned();
            pages = pages.child(tab("live-device", "Input", input, move |s| {
                panels::load_camera_info(s, &key);
                s.source_tools.resonance = false;
                s.source_tools.input = true;
            }));
        }
        if values.is_some() {
            let label = if width < 215. { "Set" } else if values.is_some_and(|v| v["world"].is_object()) { "World" } else { "Resonance" };
            pages = pages.child(tab("live-resonance", label, set, |s| {
                s.source_tools.resonance = true;
            }).help("Adjust the live set"));
        }
        panel = panel.child(pages);
    }
    if let Some(values) = values.filter(|_| set) {
        return panel.child(resonance::controls(s, values, width));
    }
    let wide = !popup && width >= 580.;
    let width = if wide { (width - frame::INSET) * 0.5 } else { width };
    let mut list = col()
        .key("live-inspector-scroll")
        .w_full()
        .grow(1.)
        .h(0.)
        .gap(4.);
    if input {
        list = list.child(panels::source_settings(s, source, false).max_w(520.));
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
        if wide {
            let grade_panel = section(s, list, 1, "Grade", || grade(s, subject, width));
            let curves_panel = section(s, col().w(0.).grow(1.).min_w(0.).gap(frame::GAP), 2,
                "Curves", || curves::panel(s, subject, width));
            return panel.child(row().w_full().h(0.).grow(1.).min_h(0.).gap(12.)
                .child(grade_panel.w(0.).grow(1.).h_full().scroll(Default::default()))
                .child(el().w(1.).h_full().fill(color(LINE)))
                .child(curves_panel.h_full().scroll(Default::default())));
        }
        list = section(s, list, 1, "Grade", || grade(s, subject, width));
        list = section(s, list, 2, "Curves", || curves::panel(s, subject, width));
    }
    panel.child(list.scroll(Default::default()))
}

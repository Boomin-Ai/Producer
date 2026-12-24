//! Timeline navigation is independent of the room's panel tabs.
use super::*;

pub(super) fn tabs(s: &Studio) -> El {
    let n = &s.nle;
    let rail = if theme::current() == crate::workspace::DeskTheme::Walnut {
        theme::bar_surface(row())
    } else {
        row().fill(color(theme::ROW))
    };
    let mut line = rail
        .key("sequence-tabs")
        .h(29.)
        .w_full()
        .items_center()
        .px(6.)
        .gap(4.)
        .scroll_x();
    for (key, name, hidden) in n.tabs() {
        if hidden || n.run_for_tab(key).is_some_and(|run| key != n.timeline_id() && s.live.as_ref()
            .and_then(|l|crate::nle::show_run::mounted(&l.snapshot.project)) != Some((run.set.as_str(),run.show.as_str()))) {
            continue;
        }
        let id = key.to_owned();
        let active = n.timeline_id() == key;
        let tab = chip(&format!("timeline-{key}"), name, false, move |s| {
            s.nle.switch_tab(&id)
        })
        .help(format!("Switch to {name}"));
        let id = key.to_owned();
        let open = active && s.desk_ui.monitor_menu == Some("tabs");
        let options_key = if active {
            "sequence-menu".into()
        } else {
            format!("sequence-menu-{key}")
        };
        let options = chip(&options_key, "⋯", open, move |s| {
            s.nle.switch_tab(&id);
            if s.nle.timeline_id() == id {
                s.nle.ui.confirm_delete = false;
                s.nle.ui.rename = TextEdit::default();
                s.desk_ui.monitor_menu = Some("tabs");
            }
        })
        .px(3.)
        .w(21.)
        .label(format!("Manage {name}"))
        .help(format!("Timeline options · {name}"))
        .group_opacity(if open { 1. } else { 0. }, 1.);
        line = line.child(
            row()
                .items_center()
                .radius(5.)
                .hover_group()
                .fill(if active {
                    color(theme::TOOL_SELECTED)
                } else {
                    Color::TRANSPARENT
                })
                .hover_fill(color(theme::GRIP_HOVER))
                .child(tab)
                .child(options),
        );
    }
    line.child(
        chip("add-timeline", "+ ", false, |s| s.nle.new_edit())
            .label("Add timeline")
            .help("Create a timeline with the same source library"),
    )
    .child(if n.save_state().starts_with("Save failed") {
        title("Save failed · Save as…", 11., 600., 0xff896f)
    } else {
        el().size(0., 0.)
    })
}
pub(super) fn actions(s: &Studio) -> El {
    let n = &s.nle;
    let mut line = col()
        .key("manage-timelines")
        .w_full()
        .gap(7.)
        .child(title("Timelines", 13., 650., TEXT))
        .child(
            row()
                .items_center()
                .gap(4.)
                .child(
                    field("timeline-name", &n.ui.rename, |s| &mut s.nle.ui.rename)
                        .placeholder("Timeline name", color(GRAY))
                        .w(185.)
                        .h(28.),
                )
                .child(
                    chip("rename-tab", "Rename", false, |s| {
                        let name = s.nle.ui.rename.text.trim().to_owned();
                        s.nle.apply(vec![Op::Rename { name }]);
                        s.nle.ui.rename = TextEdit::default();
                        s.desk_ui.monitor_menu = None;
                    })
                    .disabled(n.ui.rename.text.trim().is_empty()),
                ),
        )
        .child(
            row()
                .gap(4.)
                .child(chip("move-tab-left", "← Move left", false, |s| {
                    s.nle.move_tab(false)
                }))
                .child(chip("move-tab-right", "Move right →", false, |s| {
                    s.nle.move_tab(true)
                })),
        )
        .child(chip("duplicate-tab", "Duplicate", false, |s| {
            s.desk_ui.monitor_menu = None;
            s.nle.add_tab(true)
        }))
        .child(chip("hide-tab", "Close tab", false, |s| {
            s.desk_ui.monitor_menu = None;
            s.nle.close_tab(false)
        }));
    if let Some(p) = s.live.as_ref().map(|l| &l.snapshot.project) {
        if crate::nle::show_run::mounted(p).is_some() {
            line = line.child(chip("new-show-run", "New show run", false, |s| {
                s.desk_ui.monitor_menu=None;
                if let Some(live)=&s.live {s.nle.new_run(&live.snapshot.project,false);}
            }).help("Start with 30 seconds of the opening. Add segments in the Show lane."));
        } else if let Some(set)=&p.mounted_set {
            let layout = p.mounted_layout.clone().unwrap_or_else(||p.default_set_selection(set));
            let set=set.clone();
            line=line.child(chip("create-show","Create show",false,move |s|{
                s.desk_ui.monitor_menu=None;
                s.send(RoomCommand::CreateShow {set:set.clone(),layout:layout.clone()});
            }));
        }
    }
    for (id, name, closed) in n.tabs() {
        if closed {
            let id = id.to_owned();
            line = line.child(chip(
                &format!("restore-{id}"),
                &format!("Reopen {name}"),
                false,
                move |s| s.nle.switch_tab(&id),
            ));
        }
    }
    if n.can_restore_tab() {
        line = line.child(chip("restore-tab", "Undo delete", false, |s| {
            s.nle.restore_tab()
        }));
    }
    line.child(
        chip(
            "delete-tab",
            if n.ui.confirm_delete {
                "Confirm delete timeline"
            } else {
                "Delete timeline…"
            },
            false,
            |s| {
                if s.nle.ui.confirm_delete {
                    s.desk_ui.monitor_menu = None;
                    s.nle.close_tab(true)
                } else {
                    s.nle.ui.confirm_delete = true
                }
            },
        )
        .disabled(n.tabs().iter().filter(|t| !t.2).count() < 2),
    )
}
pub(super) fn files(s: &Studio) -> El {
    let n = &s.nle;
    let mut line = col()
        .key("edit-project")
        .w_full()
        .gap(6.)
        .child(title(n.project_name().to_owned(), 14., 650., TEXT).wrap())
        .child(title(
            format!(
                "{} · {:.0} MB linked",
                n.save_state(),
                n.collection_bytes() as f64 / 1e6
            ),
            11.,
            500.,
            GRAY,
        ))
        .child(button("open-edit", "Open project…", false, |s| {
            s.desk_ui.monitor_menu = None;
            s.nle.open()
        }))
        .child(button("save-edit", "Save as…", false, |s| {
            s.desk_ui.monitor_menu = None;
            s.nle.save_as()
        }))
        .child(button(
            "reveal-current",
            "Reveal project in Finder",
            false,
            |s| {
                s.desk_ui.monitor_menu = None;
                s.nle.reveal(None)
            },
        ))
        .child(button("new-edit", "New timeline", false, |s| {
            s.desk_ui.monitor_menu = None;
            s.nle.new_edit()
        }))
        .child(button("edit-add", "Import media…", false, |s| {
            s.desk_ui.monitor_menu = None;
            s.nle.import()
        }))
        .child(
            button("project-export", "Export timeline…", false, |s| {
                s.desk_ui.monitor_menu = None;
                s.nle.export()
            })
            .disabled(n.edit.duration() == 0),
        )
        .child(el().w_full().h(1.).fill(color(LINE)))
        .child(if n.preparing_output() {
            button("cancel-edit-output", "Cancel preparing output", true, |s| {
                s.nle.cancel_output()
            })
        } else {
            button("edit-output", "Show on output", false, |s| {
                s.desk_ui.monitor_menu = None;
                s.nle.show_output()
            })
            .disabled(n.edit.duration() == 0 || n.source_preview())
        });
    #[cfg(all(debug_assertions, target_os = "macos"))]
    {
        line = line.child(button("studio-capture", "Capture studio…", false, |s| {
            s.desk_ui.monitor_menu = Some("capture");
        }).disabled(n.edit.duration() == 0 || n.edit.show_run.is_some()));
    }
    for (i, path) in n.recent().iter().enumerate() {
        let dest = path.clone();
        line = line.child(
            chip(
                &format!("recent-{i}"),
                &format!(
                    "Open {}",
                    path.file_stem().unwrap_or_default().to_string_lossy()
                ),
                false,
                move |s| {
                    s.desk_ui.monitor_menu = None;
                    s.nle.folder(crate::nle::Dialog::Open, dest.clone())
                },
            )
            .help(path.display().to_string()),
        );
    }

    line
}
pub(super) fn quality_row(s: &Studio) -> El {
    let n = &s.nle;
    let mut line = row().key("quality-options").w_full().flex_wrap().gap(5.);
    for q in ["Auto", "Original", "1080p", "540p"] {
        line = line.child(chip(
            &format!("preview-{}", q.to_lowercase()),
            q,
            n.preview_quality() == q,
            move |s| {
                s.nle.set_preview_quality(q);
                s.nle.save_view();
            },
        ));
    }
    let controls = row()
        .gap(5.)
        .flex_wrap()
        .child(
            chip("exact-scrub", "Exact scrub", !n.fast_scrub(), |s| {
                s.nle.set_fast_scrub(!s.nle.fast_scrub());
                s.nle.save_view();
            })
            .help("Prefer originals for scrubbing. Offline originals can fall back to proxies."),
        )
        .child(
            chip("prepare-hd", &n.hd_preview_label(), false, |s| {
                s.nle.prepare_hd_preview();
                s.nle.save_view();
            })
            .help("Cache a full HD preview for this edit. Clear HD removes its cached pictures."),
        );
    let mut panel = col()
        .w_full()
        .gap(8.)
        .child(title("Playback quality", 13., 650., TEXT))
        .child(line)
        .child(controls)
        .child(title(n.preview_detail(), 11., 550., MINT).wrap());
    let rows = n.monitor_metrics();
    if !rows.is_empty() {
        let mut metrics = col()
            .key("monitor-metrics")
            .w_full()
            .gap(6.)
            .child(el().w_full().h(1.).fill(color(LINE)))
            .child(
                title("Monitor draws", 12., 650., TEXT)
                    .help("Unique frames submitted by the UI. Gaps exceed 1.5 frame intervals. A/V compares audio clock and picture at submission. GPU timing covers the UI pass."),
            );
        for (label, value) in rows {
            metrics = metrics.child(
                row()
                    .w_full()
                    .items_center()
                    .flex_wrap()
                    .gap(4.)
                    .child(title(label, 11., 500., GRAY))
                    .child(el().grow(1.))
                    .child(title(value, 11., 550., TEXT).wrap()),
            );
        }
        panel = panel.child(metrics.child(
            title("p95 uses up to 120 samples. GPU wait is time before execution. Run is GPU time. Held is scheduler delay.", 10., 450., MUTED).wrap(),
        ));
    }
    panel
}

pub(super) fn meter(s: &Studio, height: f32) -> El {
    let (levels, peaks) = s.nle.preview_meter();
    let run = (height - 24.).max(1.);
    let y = |db: f32| 7. + run * (1. - (db / 60. + 1.).clamp(0., 1.));
    let mut strip = el()
        .key("timeline-stereo")
        .size(45., height)
        .fill(color(PANEL))
        .clip_rounded(0.)
        .role("button")
        .label("Reset private stereo peaks")
        .help(format!(
            "Private mix · Peak L {:.1}  R {:.1} dBFS · Click to reset",
            peaks[0], peaks[1]
        ))
        .on_press(|s: &mut Studio| s.nle.reset_preview_meter());
    for v in [0, -6, -12, -24, -36, -48, -60] {
        if height < 150. && v % 24 != 0 {
            continue;
        }
        if height < 240. && v == -6 {
            continue;
        }
        strip = strip.child(title(v.to_string(), 9., 450., MUTED).absolute(2., y(v as f32) - 5.));
    }
    for (i, label) in ["L", "R"].iter().enumerate() {
        let x = 23. + i as f32 * 10.;
        strip = strip
            .child(
                el().absolute(x, 7.)
                    .size(7., run)
                    .fill(color(theme::SEAM))
                    .radius(2.),
            )
            .child(title(*label, 9., 600., GRAY).absolute(x, height - 13.));
        for (lo, hi, tone) in [
            (-60., -12., MINT),
            (-12., -3., 0xf9bd62),
            (-3., 0., 0xff5d56),
        ] {
            let head = y(levels[i].clamp(lo, hi));
            if head < y(lo) {
                strip = strip.child(
                    el().absolute(x, head)
                        .size(7., y(lo) - head)
                        .fill(color(tone)),
                );
            }
        }
        if peaks[i] > -60. {
            strip = strip.child(
                el().absolute(x, y(peaks[i]))
                    .size(7., 2.)
                    .fill(color(if peaks[i] >= -0.1 { 0xff4141 } else { WHITE })),
            );
        }
    }
    strip
}

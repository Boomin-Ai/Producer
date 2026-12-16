use super::*;

fn mode_icon(layout: Layout) -> El {
    let icon = match layout {
        Layout::Grid => &rune::Icon {
            name: "asset-grid",
            view: 20.,
            body: r#"<g fill="none" stroke="currentColor" stroke-width="1.6"><rect x="2" y="2" width="6.5" height="6.5" rx="1"/><rect x="11.5" y="2" width="6.5" height="6.5" rx="1"/><rect x="2" y="11.5" width="6.5" height="6.5" rx="1"/><rect x="11.5" y="11.5" width="6.5" height="6.5" rx="1"/></g>"#,
        },
        Layout::List => &rune::Icon {
            name: "asset-list",
            view: 20.,
            body: r#"<path fill="none" stroke="currentColor" stroke-width="2" d="M2 4h3m3 0h10M2 10h3m3 0h10M2 16h3m3 0h10"/>"#,
        },
        Layout::Strip => &rune::Icon {
            name: "asset-filmstrip",
            view: 20.,
            body: r#"<path fill="none" stroke="currentColor" stroke-width="1.6" d="M2 3h16v14H2zM2 6h16M2 14h16M8 3v14M14 3v14"/>"#,
        },
    };
    rune::icon(icon, 15.).color(color(TEXT))
}

fn visible_layout(u: &Ui) -> Layout {
    if u.library != 0 && u.assets.layout == Layout::Strip {
        Layout::Grid
    } else {
        u.assets.layout
    }
}

pub(super) fn effective_layout(s: &Studio) -> Layout {
    use crate::workspace::PanelView;
    match s.panel_view(PanelId::Assets) {
        PanelView::Compact => Layout::List,
        PanelView::Filmstrip if s.nle.ui.library == 0 => Layout::Strip,
        PanelView::Expanded | PanelView::Filmstrip => Layout::Grid,
        _ => visible_layout(&s.nle.ui),
    }
}

const TABS: &str = "asset-tabs";

const HEADER: &str = "asset-header";
const TOOLS: &str = "asset-tools";

pub(super) fn header(s: &Studio, available: f32) -> El {
    let u = &s.nle.ui;
    let filtered = !u.query.text.trim().is_empty() || u.favorite_only;
    let open = matches!(u.assets.menu, Some(Menu::Tools | Menu::Display));
    let label = if filtered {
        "Asset tools · Filter active"
    } else if u.library == 0 {
        "Search and import media"
    } else {
        "Search and view presets"
    };
    let toggle = tool(TOOLS, "chevron-left", label, open || filtered, |s| {
        let menu = &mut s.nle.ui.assets.menu;
        *menu = if matches!(menu, Some(Menu::Tools | Menu::Display)) {
            None
        } else {
            Some(Menu::Tools)
        };
    })
    .size(25., 26.)
    .radius(5.);
    let toggle = if filtered {
        toggle.child(
            el().absolute(19., 2.)
                .size(5., 5.)
                .radius(3.)
                .fill(color(MINT)),
        )
    } else {
        toggle
    };
    row()
        .key(HEADER)
        .w(available)
        .gap(3.)
        .child(tabs(s, (available - 28.).max(1.)))
        .child(toggle)
}

fn tabs(s: &Studio, available: f32) -> El {
    // A single viewport keeps tab positions stable as new categories come into view.
    // Rune owns scrolling, momentum and clipping. The thumb follows the actual scroll
    // offset in the same frame, without rebuilding the media grid.
    let widths = [52., 40., 67., 67., 54., 82., 50., 91., 76.];
    debug_assert_eq!(widths.len(), GROUPS.len());
    let total = widths.iter().sum::<f32>();
    let overflow = available < total;
    let scale = (available / total).min(1.);
    let thumb = available * scale;
    let position = rune::Live::new([0., 0.]);
    let mut tabs = row()
        .key(TABS)
        .role("tablist")
        .label("Assets")
        .size(available, 26.)
        .items_center();
    if overflow {
        let pos = position.clone();
        tabs = tabs
            .scroll_x()
            .scroll_edge_fade(12.)
            .scroll_margin(10.)
            .on_scroll_offset(move |at| {
                pos.set([at.offset[0].clamp(0., at.max[0]) * scale, 0.]);
            })
            .on_layout_tx(|s: &mut Studio, _, tx| {
                tx.scroll_into_view_in(TABS, format!("assets-{}", s.nle.ui.library));
            });
    }
    for (i, (&(label, _), width)) in GROUPS.iter().zip(widths).enumerate() {
        let on = s.nle.ui.library == i;
        let mut tab = el()
            .key(format!("assets-{i}"))
            .role("tab")
            .label(label)
            .focusable(true)
            .focus_ring(1., 1., color(MINT))
            .size(width, 25.)
            .radius(5.)
            .center()
            .hover_fill(color(theme::ROW))
            .child(title(
                label,
                12.,
                if on { 650. } else { 520. },
                if on { MINT } else { GRAY },
            ))
            .on_press_tx(move |s: &mut Studio, tx| {
                let u = &mut s.nle.ui;
                if u.library != i {
                    u.library = i;
                    u.query = TextEdit::default();
                    u.assets.selection.clear();
                    u.assets.skim = None;
                    u.assets.hover_preview = None;
                    u.assets.hover_motion = None;
                    u.assets.motion_page = 0;
                }
                u.assets.menu = None;
                tx.scroll_into_view_in(TABS, format!("assets-{i}"));
            });
        if on {
            tab = tab.fill(color(theme::TOOL_SELECTED));
        }
        if overflow {
            let pos = position.clone();
            tab = tab
                .cursor(Cursor::Grab)
                .on_drag(move |_: &mut Studio, d, tx| {
                    if d.phase == Phase::Down {
                        d.data = pos.get()[0] / scale;
                    } else if d.cancelled() {
                        tx.scroll_to_x(TABS, d.data);
                    } else if d.phase == Phase::Move || d.dx.abs() > 4. {
                        // dx stays in window points as the label moves. A click must
                        // leave the release frame free to reveal the selected tab.
                        tx.scroll_to_x(TABS, d.data - d.dx);
                    }
                    tx.live_only();
                });
        }
        tabs = tabs.child(tab);
    }
    if !overflow {
        return tabs;
    }
    let pos = position.clone();
    let scrub = el()
        .key("assets-scrub")
        .size(available, 10.)
        .cursor(Cursor::Grab)
        .label("Scroll asset categories")
        .help("Drag the tabs or scrub here")
        .child(
            el().absolute(0., 4.)
                .size(available, 2.)
                .radius(1.)
                .fill(color(theme::SEAM)),
        )
        .child(
            el().key("assets-thumb")
                .absolute(0., 3.)
                .size(thumb, 4.)
                .live_offset(&position)
                .radius(2.)
                .fill(color(GRAY))
                .hover_fill(color(MINT)),
        )
        .on_drag(move |_: &mut Studio, d, tx| {
            if d.phase == Phase::Down {
                let left = pos.get()[0];
                d.data = if (left..=left + thumb).contains(&d.x) {
                    d.x - left
                } else {
                    thumb / 2.
                };
            }
            if !d.cancelled() {
                tx.scroll_to_x(TABS, (d.x - d.data) / scale);
            }
            tx.live_only();
        });
    col()
        .size(available, 36.)
        .child(tabs)
        .child(scrub)
        .on_wheel(move |_: &mut Studio, e, tx| {
            // Let the native viewport handle horizontal gestures on labels. Also
            // accept a plain mouse wheel and gestures directly over the scrub bar.
            let delta = if e.dy.abs() > e.dx.abs() {
                e.dy
            } else if e.y >= 26. {
                e.dx
            } else {
                return false;
            };
            let next = (position.get()[0] / scale - delta).clamp(0., total - available);
            position.set([next * scale, 0.]);
            tx.scroll_to_x(TABS, next);
            tx.live_only();
            true
        })
}

// The toolbar floats over the first rows. Opening it must never reflow the
// media grid or move the scrubber. Filter state survives closing the popover.
pub(super) fn tools(s: &Studio, available: f32) -> El {
    let u = &s.nle.ui;
    let width = available.clamp(150., 440.);
    let inner = width - 12.;
    let stacked = inner < 193.;
    let mut search = row().items_center().gap(3.).child(
        field("Find media", &u.query, |s| &mut s.nle.ui.query)
            .placeholder(
                if u.library != 0 {
                    "Search presets"
                } else if inner >= 346. {
                    "Search media or transcript"
                } else if inner >= 247. || stacked {
                    "Search media"
                } else {
                    "Search"
                },
                color(MUTED),
            )
            .on_submit(|s: &mut Studio, _| dismiss(s))
            .w(0.)
            .grow(1.)
            .h(27.),
    );
    if !u.query.text.is_empty() {
        search = search.child(
            chip("assets-clear", "×", false, |s| {
                s.nle.ui.query = TextEdit::default()
            })
            .label("Clear search")
            .px(0.)
            .size(20., 23.),
        );
    }
    let layout = if stacked {
        col().child(search.w_full())
    } else {
        row().items_center().child(search.w(0.).grow(1.))
    };
    theme::overlay_surface(layout)
        .key("asset-tools-popover")
        .role("dialog")
        .label("Asset tools")
        .anchored_fit(HEADER, rune::Side::Bottom, rune::Align::End, 3.)
        .focus_return(TOOLS)
        .w(width)
        .gap(4.)
        .padding(5.)
        .radius(8.)
        .modal(true, dismiss)
        .child(toolbar(s, inner))
}

fn toolbar(s: &Studio, available: f32) -> El {
    let u = &s.nle.ui;
    let visible_layout = effective_layout(s);
    let view = el()
        .key("asset-density")
        .role("button")
        .label("View and sort")
        .help("Grid, list, filmstrip and sorting")
        .focusable(true)
        .size(24., 24.)
        .radius(5.)
        .hover_fill(color(theme::ROW))
        .center()
        .child(mode_icon(visible_layout))
        .on_press(|s: &mut Studio| s.nle.ui.assets.menu = Some(Menu::Display));
    let mut line = row().gap(3.).items_center();
    if u.library == 0 {
        line = line.child(
            button(
                "edit-import",
                if available >= 236. || available < 193. {
                    "+ Import"
                } else {
                    "+"
                },
                false,
                |s| {
                    dismiss(s);
                    s.nle.import()
                },
            )
            .h(25.)
            .px(7.)
            .label("Import media")
            .help("Import media"),
        );
    } else {
        line = line.child(favorite(s)).child(view);
    }
    line
}

fn favorite(s: &Studio) -> El {
    let u = &s.nle.ui;
    chip(
        "asset-favorites",
        if u.favorite_only { "★" } else { "☆" },
        u.favorite_only,
        |s| {
            s.nle.ui.favorite_only ^= true;
            s.nle.ui.assets.selection.clear();
        },
    )
    .px(0.)
    .size(23., 24.)
    .label("Show favorites")
    .help("Show favorites")
}

fn set_layout(s: &mut Studio, layout: Layout) {
    if s.panel_view(PanelId::Assets) != crate::workspace::PanelView::Auto {
        if layout == effective_layout(s) {
            return;
        }
        s.send(RoomCommand::Workspace {
            command: WorkspaceCommand::SetPanelView {
                panel: PanelId::Assets,
                view: crate::workspace::PanelView::Auto,
            },
        });
    }
    s.nle.ui.assets.layout = layout;
}

fn toggle_large(s: &mut Studio) {
    if s.expanded_view(PanelId::Assets) {
        s.nle.ui.assets.large = false;
        s.nle.ui.assets.layout = Layout::Grid;
        s.send(RoomCommand::Workspace {
            command: WorkspaceCommand::SetPanelView {
                panel: PanelId::Assets,
                view: crate::workspace::PanelView::Auto,
            },
        });
    } else {
        s.nle.ui.assets.large ^= true;
    }
}

const LAYOUTS: [(Layout, &str); 3] = [
    (Layout::Grid, "Grid"),
    (Layout::List, "List"),
    (Layout::Strip, "Filmstrip"),
];

// Keep all three representations one click away. In narrow side docks the
// controls wrap as one unit below the type filters, never inside Search.
fn media_views(s: &Studio, tight: bool) -> El {
    let current = effective_layout(s);
    let mut buttons = row()
        .gap(1.)
        .items_center()
        .role("group")
        .label("Media view");
    for (layout, name) in LAYOUTS {
        let on = current == layout;
        buttons = buttons.child(
            el().key(format!("asset-view-{name}"))
                .role("button")
                .label(name)
                .help(name)
                .checked(on)
                .focusable(true)
                .size(if tight { 21. } else { 24. }, 23.)
                .radius(5.)
                .center()
                .fill(if on {
                    color(theme::TOOL_SELECTED)
                } else {
                    Color::TRANSPARENT
                })
                .hover_fill(color(theme::GRIP_HOVER))
                .child(mode_icon(layout))
                .on_press(move |s: &mut Studio| set_layout(s, layout)),
        );
    }
    let u = &s.nle.ui;
    let large = u.assets.large || s.expanded_view(PanelId::Assets);
    let sort = match u.assets.sort {
        Sort::Name => "Name",
        Sort::Duration => "Length",
        Sort::Used => "Uses",
    };
    buttons
        .child(el().grow(1.))
        .child(favorite(s))
        .child(
            tool(
                "asset-large",
                if large {
                    "monitor-restore"
                } else {
                    "monitor-expand"
                },
                if large {
                    "Smaller thumbnails"
                } else {
                    "Larger thumbnails"
                },
                large,
                toggle_large,
            )
            .size(22., 23.)
            .radius(5.),
        )
        .child(
            chip(
                "asset-sort",
                if tight {
                    "Sort ▾".into()
                } else {
                    format!("{sort} ▾")
                }
                .as_str(),
                matches!(u.assets.menu, Some(Menu::Sort)),
                |s| s.nle.ui.assets.menu = Some(Menu::Sort),
            )
            .px(3.)
            .label("Sort media")
            .help("Sort media"),
        )
}

pub(super) fn filter_bar(s: &Studio, available: f32) -> El {
    let current = s.nle.ui.assets.filter;
    let mut bar = row().w_full().gap(2.).items_center();
    let recordings = current == Filter::Recordings
        || s.nle
            .edit
            .assets
            .keys()
            .any(|id| s.nle.recording_group(id).is_some());
    let mut choices = vec![(Filter::All, "All")];
    if recordings {
        choices.push((Filter::Recordings, "Recordings"));
    }
    if !recordings || available >= 310. {
        choices.extend(kinds());
    } else if let Some(choice) = kinds().into_iter().find(|(id, _)| *id == current) {
        choices.push(choice);
    }
    let extra = extra_filters().into_iter().find(|(f, _)| *f == current);
    if let Some((_, name)) = extra {
        bar = bar.child(
            chip("asset-filter-active", &format!("{name}   ×"), true, |s| {
                set_filter(s, Filter::All)
            })
            .label("Clear media filter"),
        );
    } else {
        let mut options = row().grow(1.).w(0.).items_center().scroll_x().gap(1.);
        for (id, name) in choices {
            options = options.child(
                chip(
                    &format!("asset-filter-{name}"),
                    name,
                    current == id,
                    move |s| set_filter(s, id),
                )
                .px(if available < 236. { 4. } else { 6. }),
            );
        }
        bar = bar.child(options);
    }
    if extra.is_some() {
        bar = bar.child(el().grow(1.));
    }
    let filters = bar.child(
        tool(
            "asset-filters",
            "more",
            "More media filters",
            extra.is_some(),
            |s| {
                s.nle.ui.assets.menu = Some(Menu::Filter);
            },
        )
        .size(23., 23.),
    );
    if available >= (if recordings { 473. } else { 390. }) {
        filters.child(media_views(s, false))
    } else {
        col()
            .gap(2.)
            .w_full()
            .child(filters)
            .child(media_views(s, available < 188.).w_full())
    }
}

fn kinds() -> [(Filter, &'static str); 3] {
    [
        (Filter::Video, "Video"),
        (Filter::Audio, "Audio"),
        (Filter::Images, "Images"),
    ]
}

fn extra_filters() -> [(Filter, &'static str); 4] {
    [
        (Filter::Used, "Used in timeline"),
        (Filter::Unused, "Unused"),
        (Filter::Transcript, "Transcribed"),
        (Filter::Offline, "Offline"),
    ]
}

fn set_filter(s: &mut Studio, filter: Filter) {
    s.nle.ui.assets.filter = filter;
    s.nle.ui.assets.open_take = None;
    s.nle.ui.assets.selection.clear();
}

fn dismiss(s: &mut Studio) {
    s.nle.ui.assets.menu = None;
}

fn action(id: &str, name: &str, active: bool, run: impl Fn(&mut Studio) + 'static) -> El {
    row()
        .key(id.to_owned())
        .w_full()
        .h(26.)
        .px(7.)
        .radius(5.)
        .items_center()
        .role("button")
        .label(name.to_owned())
        .focusable(true)
        .fill(if active {
            color(theme::TOOL_SELECTED)
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(color(theme::GRIP_HOVER))
        .child(title(name, 12., 520., TEXT).grow(1.))
        .child(title(if active { "✓" } else { "" }, 11., 600., MINT))
        .on_press(move |s: &mut Studio| {
            dismiss(s);
            run(s)
        })
}

fn divider() -> El {
    el().w_full().h(1.).fill(color(LINE))
}

pub(super) fn overlay(s: &Studio, height: f32) -> Option<El> {
    let u = &s.nle.ui;
    let state = &u.assets;
    let mut list = col().w_full().gap(2.);
    let anchor = match state.menu.as_ref()? {
        Menu::Tools => return None, // Mounted inside the Assets panel at its current width.
        Menu::Display => {
            for (layout, label) in LAYOUTS {
                if layout == Layout::Strip {
                    continue;
                }
                list = list.child(action(
                    &format!("asset-view-{label}"),
                    label,
                    effective_layout(s) == layout,
                    move |s| set_layout(s, layout),
                ));
            }
            list = list
                .child(action(
                    "asset-large",
                    "Large thumbnails",
                    state.large || s.expanded_view(PanelId::Assets),
                    toggle_large,
                ))
                .child(divider())
                .child(action(
                    "asset-only-stars",
                    "Favorites only",
                    u.favorite_only,
                    |s| {
                        s.nle.ui.favorite_only ^= true;
                        s.nle.ui.assets.selection.clear();
                    },
                ));
            TOOLS.to_string()
        }
        Menu::Sort => {
            list = list.child(title("Sort by", 11., 550., GRAY).px(7.).h(21.));
            for (sort, label) in [
                (Sort::Name, "Name"),
                (Sort::Duration, "Longest first"),
                (Sort::Used, "Most used"),
            ] {
                list = list.child(action(
                    &format!("asset-sort-{sort:?}"),
                    label,
                    state.sort == sort,
                    move |s| s.nle.ui.assets.sort = sort,
                ));
            }
            "asset-sort".to_string()
        }
        Menu::Filter => {
            for (id, label) in kinds().into_iter().chain(extra_filters()) {
                list = list.child(action(
                    &format!("asset-extra-filter-{id:?}"),
                    label,
                    state.filter == id,
                    move |s| set_filter(s, id),
                ));
            }
            "asset-filters".to_string()
        }
        Menu::Item(id) => {
            let asset = s.nle.edit.assets.get(id)?;
            let [audition, append, place, star, reveal, relink] =
                std::array::from_fn(|_| id.clone());
            list = list
                .child(title(asset.name.clone(), 11., 550., GRAY).px(7.))
                .child(action(
                    "asset-audition",
                    "Open in Monitor",
                    false,
                    move |s| media::audition(s, &audition),
                ))
                .child(action("asset-append", "Append", false, move |s| {
                    insert(s, &append, true)
                }))
                .child(action("asset-place", "At playhead", false, move |s| {
                    insert(s, &place, false)
                }));
            list = list
                .child(divider())
                .child(action(
                    "asset-star",
                    "Favorite",
                    s.nle.favorite(id),
                    move |s| s.nle.star(&star),
                ))
                .child(action("asset-reveal", "Reveal original", false, move |s| {
                    s.nle.reveal(Some(&reveal))
                }))
                .child(action("asset-relink", "Relink…", false, move |s| {
                    s.nle.dialog = Some(crate::nle::Dialog::Relink(relink.clone()))
                }));
            format!("asset-drag-{id}")
        }
    };
    let (target, align) = if anchor == TOOLS {
        (HEADER.to_owned(), rune::Align::End)
    } else if anchor == "asset-sort" || anchor == "asset-filters" {
        (anchor.clone(), rune::Align::End)
    } else {
        (anchor.clone(), rune::Align::Start)
    };
    Some(
        theme::overlay_surface(col())
            .key("asset-options")
            .role("dialog")
            .label("Asset options")
            .anchored_fit(target, rune::Side::Bottom, align, 4.)
            .focus_return(anchor)
            .w(179.)
            .max_h((height - 16.).max(60.))
            .padding(5.)
            .radius(9.)
            .clip_rounded(9.)
            .modal(true, dismiss)
            .child(list.scroll(Default::default())),
    )
}

//! New Studio is a local draft. Only Create constructs a room. The tour is transient UI.
use super::*;
use crate::studio_presets::StudioLayout;
use crate::workspace::{DockRect, Workspace};

fn primary(key: &'static str, label: &'static str, action: impl Fn(&mut Studio) + 'static) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .focus_ring(2., 2., color(MINT))
        .h(34.)
        .px(16.)
        .radius(8.)
        .center()
        .fill(color(MINT))
        .hover_fill(color(0x99efd4))
        .press_fill(color(0x57bc9a))
        .child(title(label, 13., 680., BG))
        .on_press(action)
}

fn option(key: &str, name: &str, chosen: bool, width: f32) -> El {
    col()
        .key(key.to_string())
        .w(width)
        .role("radio")
        .label(name.to_string())
        .checked(chosen)
        .focusable(true)
        .focus_ring(2., 2., color(theme::SLIDER_VALUE))
        .radius(10.)
        .clip_rounded(10.)
        .fill(color(if chosen { SURFACE } else { theme::ROW }))
        .border(1., color(if chosen { MINT } else { theme::SEAM }))
        .hover_border(color(if chosen { MINT } else { theme::GRIP }))
        .hover_fill(color(SURFACE))
        .press_fill(color(theme::TOOL_SELECTED))
}

fn label(name: &str, chosen: bool) -> El {
    let mut dot = el()
        .size(14., 14.)
        .radius(7.)
        .center()
        .border(1., color(if chosen { MINT } else { theme::GRIP }));
    if chosen {
        dot = dot.child(el().size(8., 8.).radius(4.).fill(color(MINT)));
    }
    row()
        .w_full()
        .items_center()
        .gap(5.)
        .child(
            title(name, 13., 630., if chosen { MINT } else { TEXT })
                .grow(1.)
                .min_w(0.)
                .help_when_truncated(name.to_string()),
        )
        .child(dot)
}

// Draw from real dock coordinates, including the different corner ownership of each preset.
fn miniature(ws: &Workspace, width: f32, accent: u32) -> El {
    let scale = width / 1320.;
    let block = |r: DockRect| {
        el().absolute(
            (r.x * scale + 1.).round(),
            ((r.y - 48.) * scale + 1.).round(),
        )
        .size(
            (r.w * scale - 2.).max(1.).round(),
            (r.h * scale - 2.).max(1.).round(),
        )
        .radius(3.)
        .clip_rounded(3.)
    };
    let bounds = ws.bounds(1320., 820., false);
    let mut art = el()
        .size(width, (746. * scale).round())
        .radius(5.)
        .clip_rounded(5.)
        .fill(color(BG))
        .child(
            block(bounds.center)
                .center()
                .gradient(color(accent).alpha(0.30), color(accent).alpha(0.10))
                .child(panels::glyph(
                    if ws.editing() { "timeline" } else { "camera" },
                    19.,
                    accent,
                )),
        );
    for edge in Edge::ALL {
        let rect = bounds.docks[edge as usize];
        if ws.docks[&edge].collapsed {
            continue;
        }
        for (id, offset, extent) in ws.panel_spans(edge, rect.length(edge), false) {
            let part = if edge.side() {
                DockRect {
                    y: rect.y + offset,
                    h: extent,
                    ..rect
                }
            } else {
                DockRect {
                    x: rect.x + offset,
                    w: extent,
                    ..rect
                }
            };
            let mut panel = block(part).fill(color(theme::TAB_BORDER));
            let w = part.w * scale;
            let h = part.h * scale;
            let strip =
                |x, y, width, height, c| el().absolute(x, y).size(width, height).radius(1.).fill(c);
            use PanelId::*;
            if id == People {
                for i in 0..3 {
                    panel = panel.child(strip(
                        4. + i as f32 * (w - 8.) / 3.,
                        4.,
                        (w - 14.) / 3.,
                        (h - 10.).max(2.),
                        color(accent).alpha(0.48),
                    ));
                }
            } else if id == Mixer || id == Timeline {
                for i in 0..3 {
                    let y = 3. + i as f32 * (h - 5.) / 3.;
                    panel = panel.child(strip(
                        4.,
                        y,
                        (w - 10.) * [0.86, 0.55, 0.71][i],
                        (h / 8.).max(1.),
                        color(accent).alpha(0.7),
                    ));
                }
            } else {
                let mut y = 5.;
                if id == Clips {
                    panel = panel.child(strip(
                        4.,
                        4.,
                        (w - 10.).max(1.),
                        w * 0.45,
                        color(accent).alpha(0.55),
                    ));
                    y += w * 0.45 + 4.;
                }
                for i in 0..9 {
                    if y > h - 7. {
                        break;
                    }
                    panel = panel
                        .child(strip(4., y, 3., 3., color(accent).alpha(0.7)))
                        .child(strip(
                            10.,
                            y,
                            (w - 16.).max(1.) * if i % 3 == 1 { 0.63 } else { 1. },
                            3.,
                            color(theme::GRIP),
                        ));
                    y += 7.;
                }
            }
            art = art.child(panel);
        }
    }
    art
}

fn layout_card(layout: StudioLayout, chosen: bool, width: f32) -> El {
    let (key, name, detail, accent) = match layout {
        StudioLayout::Live => ("live", "Live show", "Switch scenes and mix audio", MINT),
        StudioLayout::Interview => ("interview", "Interview", "Bring guests on stage", 0xb4aeff),
        StudioLayout::Highlights => ("highlights", "Highlights", "Save and trim clips", 0xf5be83),
        StudioLayout::Editor => ("editor", "Editor", "Cut footage on a timeline", 0x87c8ff),
    };
    let ws = layout.workspace().expect("valid built-in desk");
    option(&format!("layout-{key}"), name, chosen, width)
        .padding(10.)
        .gap(7.)
        .child(miniature(&ws, width - 22., accent))
        .child(label(name, chosen))
        .child(
            text(detail)
                .font(TextStyle::new(12., 450.))
                .color(color(MUTED))
                .wrap(),
        )
        .on_press(move |s: &mut Studio| s.setup.layout = layout)
}

pub(super) fn picker(s: &Studio, width: f32) -> El {
    let w = (width - 44.).clamp(160., if s.choose_layout { 880. } else { 560. });
    let busy = s.creating.is_some();
    let on = s.show_tour;
    let name = s.name.text.trim();
    let valid = !name.is_empty() && name.chars().count() <= 80;
    let mut page = col()
        .w(w)
        .max_w(w)
        .gap(14.)
        .disabled(busy)
        .child(
            row()
                .w_full()
                .items_center()
                .gap(12.)
                .child(panels::tool(
                    "starter-back",
                    "back",
                    "Back to studios",
                    false,
                    |s| s.page = Page::Studios,
                ))
                .child(title(
                    if s.first_studio {
                        "Your first studio"
                    } else {
                        "New studio"
                    },
                    25.,
                    700.,
                    TEXT,
                )),
        )
        .child(
            col()
                .w_full()
                .gap(6.)
                .child(title("Studio name", 13., 600., MUTED))
                .child(
                    field("studio-name", &s.name, |s| &mut s.name)
                        .h(38.)
                        .py(10.)
                        .radius(8.)
                        .on_submit(|s: &mut Studio, _| s.create()),
                ),
        );
    let hint = match s.setup.layout {
        StudioLayout::Live => {
            "Start with your camera and microphone. Add a set later or keep the shot simple."
        }
        StudioLayout::Interview => {
            "Invite a guest from People and check both microphones in the mixer."
        }
        StudioLayout::Highlights => "Keep Clips beside the monitor to save moments as they happen.",
        StudioLayout::Editor => "Start on the timeline. Import footage or record a voiceover.",
    };
    if s.choose_layout {
        let cols = if w >= 760. {
            4
        } else if w >= 348. {
            2
        } else {
            1
        };
        let cw = (w + 12.) / cols as f32 - 12.;
        let mut layouts = col()
            .w_full()
            .gap(10.)
            .role("radiogroup")
            .label("What are you making?")
            .child(title("What are you making?", 17., 650., TEXT));
        for chunk in StudioLayout::ALL.chunks(cols) {
            let mut cards = row().gap(12.);
            for &layout in chunk {
                cards = cards.child(layout_card(layout, s.setup.layout == layout, cw));
            }
            layouts = layouts.child(cards);
        }
        page = page.child(layouts);
    }
    let mut summary = col()
        .w_full()
        .gap(8.)
        .padding(14.)
        .radius(10.)
        .fill(color(SURFACE))
        .child(title(
            if !s.choose_layout {
                "Camera & microphone"
            } else {
                "Inside your studio"
            },
            14.,
            650.,
            TEXT,
        ))
        .child(
            text(hint)
                .font(TextStyle::new(13., 450.))
                .color(color(MUTED))
                .wrap(),
        );
    if !s.choose_layout {
        summary = summary.child(button(
            "choose-layout",
            "Explore other layouts",
            false,
            |s| s.choose_layout = true,
        ));
    }
    page = page.child(summary).child(
        text("Recording and streaming stay off until you start them.")
            .font(TextStyle::new(12., 450.))
            .color(color(MUTED))
            .wrap(),
    );
    let rail = row()
        .size(32., 18.)
        .px(2.)
        .radius(9.)
        .items_center()
        .fill(color(if on { MINT } else { MUTED }));
    let rail = if on { rail.justify_end() } else { rail };
    let tour = row()
        .key("tour-choice")
        .role("switch")
        .label("Show studio tour")
        .checked(on)
        .focusable(true)
        .focus_ring(2., 2., color(MINT))
        .h(32.)
        .items_center()
        .gap(8.)
        .child(rail.child(el().size(14., 14.).radius(7.).fill(color(BG))))
        .child(title("Show studio tour", 13., 550., TEXT))
        .on_press(|s: &mut Studio| s.show_tour = !s.show_tour);
    let action = primary(
        "create",
        if busy { "Creating…" } else { "Create studio" },
        Studio::create,
    )
    .disabled(!valid || s.settings.busy());
    let footer = if w >= 320. {
        row()
            .w_full()
            .items_center()
            .child(tour)
            .child(el().grow(1.))
            .child(action)
    } else {
        col().w_full().gap(6.).child(tour).child(action)
    };
    let notice = if !valid {
        Some("Use 1 to 80 characters for the studio name.")
    } else {
        s.switch_notice.or_else(|| s.error.lines().next())
    };
    let mut bottom = col()
        .w(w)
        .gap(8.)
        .py(14.)
        .child(el().w_full().h(1.).fill(color(theme::SEAM)));
    if let Some(msg) = notice {
        bottom = bottom.child(title(msg, 12., 500., 0xffbf81).help_when_truncated(msg.to_owned()));
    }
    col()
        .min_h(0.)
        .grow(1.)
        .w_full()
        .items_center()
        .justify_center()
        .child(
            col()
                .key("starters-scroll")
                .min_h(0.)
                .shrink()
                .w_full()
                .items_center()
                .py(14.)
                .child(page)
                .scroll(Default::default()),
        )
        .child(bottom.child(footer))
}

pub(super) fn available(s: &Studio) -> bool {
    s.page == Page::Studio
        && !s.editing_docks
        && s.editor.is_none()
        && s.studio_settings.is_none()
        && s.live.as_ref().is_some_and(|l| {
            l.snapshot.project.studio_tour
                && !l.snapshot.recording
                && !l.snapshot.take.busy()
                && !l.broadcast_view.0.active
                && l.snapshot.producer_rtc["role"] != "guest"
        })
}

pub(super) fn start(s: &mut Studio) {
    s.desk_ui.menu = false;
    if available(s) {
        s.tour = Some(0);
    }
}
pub(super) fn close(s: &mut Studio) {
    s.tour = None;
}

struct Step {
    rect: DockRect,
    name: &'static str,
    heading: &'static str,
    message: &'static str,
}

fn steps(s: &Studio, w: f32, h: f32) -> Vec<Step> {
    use PanelId::*;
    let project = &s.live.as_ref().unwrap().snapshot.project;
    let ws = &project.workspace;
    let bounds = ws.bounds(w, h, s.editing_docks);
    let panel = |id: PanelId| -> Option<DockRect> {
        if ws.layout.maximized {
            return (id == Monitor).then_some(bounds.center);
        }
        if !panels::panel_visible(s, ws, bounds.center, id) {
            return None;
        }
        if ws.centered(id) {
            let grid = ws.center_grid();
            let cells = grid.geometry(bounds.center).0;
            if grid.len() > 1 && cells.iter().any(|(_, r)| r.w < 194. || r.h < 122.) {
                return Some(bounds.center);
            }
            return cells.into_iter().find(|(p, _)| *p == id).map(|(_, r)| r);
        }
        let edge = ws.panels[&id].edge;
        let dock = bounds.docks[edge as usize];
        if ws.layout.tabbed[edge as usize] {
            return Some(dock);
        }
        let (_, offset, extent) = ws
            .panel_spans(edge, dock.length(edge), false)
            .into_iter()
            .find(|(p, _, _)| *p == id)?;
        Some(if edge.side() {
            DockRect {
                y: dock.y + offset,
                h: extent,
                ..dock
            }
        } else {
            DockRect {
                x: dock.x + offset,
                w: extent,
                ..dock
            }
        })
    };
    let mut steps = vec![];
    let mut add = |id: PanelId, heading, message| {
        if let Some(rect) = panel(id) {
            steps.push(Step {
                rect,
                name: id.label(),
                heading,
                message,
            });
        }
    };
    if ws.editing() && panel(Timeline).is_some() {
        add(Assets,"Bring in your footage","Open Media and use the chevron beside the tabs to find Import. Drag a clip from the list onto the timeline.");
        add(Timeline,"Make the first cut","Drag the playhead to a frame and choose Split. Drag either edge of the clip to trim it. Space plays or pauses your cut.");
        add(Inspector,"Shape the picture","Select a clip to see its controls. Try Adjust for color, or Animate for movement. Your original file stays intact.");
        add(Monitor,"Check the cut privately","Choose Timeline preview to check your edit. Export saves a video file. Live program shows the studio feed separately.");
    } else {
        add(Sources,"Start with a camera","Check your camera and microphone in Sources. Use the gear beside an input to change devices.");
        add(Monitor,"Check what goes out","Live program is the picture you record or stream. Check the framing here before you start. This guide stays off the output.");
        if panel(Clips).is_some() {
            add(Clips,"Save the moment","Turn on Clips before the action. Use Save last to keep the recent seconds, then mark In and Out and choose Add to timeline.");
        } else if panel(People).is_some() {
            add(People,"Bring someone in","Choose Invite guest in People and share the link. Check who’s ready before bringing them on stage.");
        } else {
            add(Scenes,"Rehearse a switch","Select a scene to prepare it. Take puts the prepared scene on Program, so check the selection before switching.");
            add(Mixer,"Listen before you record","Speak at show volume and watch the meters. Adjust the microphone fader so the loudest words stay below the red peak.");
        }
        if [Clips, People, Scenes, Mixer]
            .into_iter()
            .all(|id| panel(id).is_none())
        {
            add(Controls,"Choose a shot","Pick a layout for your set and check the source assignments before taking the set to Program.");
        }
    }
    steps.push(Step{rect:DockRect{x:80.,y:3.,w:(w*0.32+50.).min(520.),h:42.},name:"Workspaces",
        heading:"Make this desk yours",
        message:"Press ⌘E to arrange panels. Use ⋯ on a panel to change its view. You can replay this tour from the active workspace tab."});
    steps
}

pub(super) fn guide(s: &Studio, w: f32, h: f32, index: usize) -> El {
    let steps = steps(s, w, h);
    let i = index.min(steps.len() - 1);
    let last = i + 1 == steps.len();
    let step = &steps[i];
    let r = step.rect;
    let x = r.x.clamp(0., w);
    let y = r.y.clamp(0., h);
    let right = (r.x + r.w).clamp(x, w);
    let bottom = (r.y + r.h).clamp(y, h);
    let mut overlay = el().key("studio-guide").absolute(0., 0.).size(w, h).hit();
    for (a, b, c, d) in [
        (0., 0., w, y),
        (0., bottom, w, h - bottom),
        (0., y, x, bottom - y),
        (right, y, w - right, bottom - y),
    ] {
        if c > 0. && d > 0. {
            overlay = overlay.child(
                el().absolute(a, b)
                    .size(c, d)
                    .fill(Color::BLACK.alpha(0.64)),
            );
        }
    }
    overlay = overlay.child(
        el().key("tour-highlight")
            .absolute(x, y)
            .size(right - x, bottom - y)
            .radius(7.)
            .border(2., color(MINT)),
    );
    let cw = (w - 24.).clamp(1., 350.);
    let ch = (h - 24.).clamp(1., 216.);
    let (left, top) = if w - right >= cw + 26. {
        (right + 14., (y + bottom - ch) / 2.)
    } else if x >= cw + 26. {
        (x - cw - 14., (y + bottom - ch) / 2.)
    } else if h - bottom >= ch + 26. {
        ((x + right - cw) / 2., bottom + 14.)
    } else if y >= ch + 26. {
        ((x + right - cw) / 2., y - ch - 14.)
    } else {
        ((w - cw) / 2., h - ch - 32.)
    };
    let mut progress = row().w_full().gap(5.);
    for n in 0..steps.len() {
        progress = progress.child(el().h(3.).grow(1.).radius(1.5).fill(color(if n <= i {
            MINT
        } else {
            theme::SLIDER_RAIL_COMPACT
        })));
    }
    let copy = col()
        .w_full()
        .min_h(0.)
        .grow(1.)
        .gap(6.)
        .child(
            text(step.heading)
                .font(TextStyle::new(19., 680.))
                .color(color(TEXT))
                .wrap(),
        )
        .child(
            text(step.message)
                .font(TextStyle::new(14., 450.))
                .color(color(theme::SLIDER_VALUE))
                .wrap(),
        )
        .scroll(Default::default());
    let mut footer = row()
        .items_center()
        .gap(6.)
        .w_full()
        .child(button("tour-skip", "Skip tour", false, close))
        .child(el().grow(1.));
    if i > 0 {
        footer = footer.child(button("tour-back", "Back", false, move |s| {
            s.tour = Some(i - 1)
        }));
    }
    footer = footer.child(primary(
        "tour-next",
        if last { "Finish" } else { "Next" },
        move |s| s.tour = (!last).then_some(i + 1),
    ));
    let card = col()
        .key("tour-card")
        .role("dialog")
        .label(format!("Studio tour · {}", step.heading))
        .modal(true, close)
        .focus_return("desk-settings")
        .absolute(
            left.clamp(12., (w - cw - 12.).max(12.)),
            top.clamp(12., (h - ch - 12.).max(12.)),
        )
        .size(cw, ch)
        .padding(16.)
        .gap(10.)
        .radius(14.)
        .fill(color(theme::ROW))
        .border(1., color(theme::TRANSPORT_BORDER))
        .shadow(10., 28., Color::BLACK.alpha(0.42))
        .child(progress)
        .child(
            row()
                .w_full()
                .items_center()
                .child(title(step.name, 12., 650., MINT).grow(1.))
                .child(title(
                    format!("{} of {}", i + 1, steps.len()),
                    12.,
                    500.,
                    MUTED,
                )),
        )
        .child(copy)
        .child(footer);
    overlay.child(card)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::RoomProject;
    use crate::studio_presets::Starter;
    use std::fs;
    fn click(rt: &mut rune::Runtime<Studio>, key: &str) {
        rt.settle_all();
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.03);
    }
    fn capture(rt: &mut rune::Runtime<Studio>, w: f32, h: f32, name: &str) {
        if let Some(path) = std::env::var_os("PRODUCER_STUDIO_GUIDE_PNG_DIR") {
            rt.settle_all();
            rt.frame(0.04);
            super::super::test_capture::capture(
                rt,
                w as u32,
                h as u32,
                &PathBuf::from(path).join(format!("{name}.png")),
            );
        }
    }

    #[test]
    fn layouts_do_not_change_program_or_existing_studios() -> anyhow::Result<()> {
        let root = tempfile::tempdir()?;
        for starter in Starter::ALL {
            let mut baseline = RoomProject::demo();
            starter.apply(&mut baseline)?;
            for layout in StudioLayout::ALL {
                let mut p = RoomProject::demo();
                Setup { layout, starter }.apply(&mut p)?;
                if starter == Starter::Classic {
                    assert!(p.mounted_set.is_none() && p.mounted_layout.is_none());
                } else {
                    assert_eq!(p.mounted_set, baseline.mounted_set);
                }
                assert_eq!(p.canvas.view, baseline.canvas.view);
                assert_eq!(
                    serde_json::to_value(&p.production)?,
                    serde_json::to_value(&baseline.production)?
                );
                let mut ws: Workspace = serde_json::from_slice(&serde_json::to_vec(&p.workspace)?)?;
                assert_eq!(ws.editing(), layout == StudioLayout::Editor);
                assert!(ws.panel_mounted(PanelId::Monitor));
                assert!(ws.panel_mounted(match layout {
                    StudioLayout::Live => PanelId::Mixer,
                    StudioLayout::Interview => PanelId::People,
                    StudioLayout::Highlights => PanelId::Clips,
                    StudioLayout::Editor => PanelId::Timeline,
                }));
                ws.apply(WorkspaceCommand::EditDesk {
                    enabled: !ws.editing(),
                })?;
                ws.apply(WorkspaceCommand::EditDesk {
                    enabled: !ws.editing(),
                })?;
                assert_eq!(ws.panels, p.workspace.panels);
                assert_eq!(ws.docks, p.workspace.docks);
                ws.validate()?;
            }
        }
        let setup = Setup {
            layout: StudioLayout::Highlights,
            starter: Starter::Classic,
        };
        let path = catalog::create_room(root.path(), "Local", setup)?;
        let read = |p: PathBuf| -> anyhow::Result<RoomProject> {
            Ok(serde_json::from_slice(&fs::read(p.join("room.json"))?)?)
        };
        let saved = read(path)?;
        assert_eq!(saved.workspace, setup.layout.workspace()?);
        assert!(saved.mounted_set.is_none());
        let scene = &saved.room_scenes[&saved.active_scene];
        assert!(scene.mounted_set.is_none() && scene.mounted_show.is_none());
        for key in ["landscape", "vertical"] {
            let root = &scene.composition.layouts[key].root;
            let host = root.children.iter().find(|n| n.id == "camera").unwrap();
            assert_eq!(host.frame, root.frame);
        }
        let room = serde_json::from_value(
            json!({"id":"71111111-2222-4333-8444-555555555555","title":"First","is_default":true}),
        )?;
        let open = |choice| {
            crate::boomin_account::prepare_room(root.path(), "test", "test", &room, Some(choice))
        };
        let dir = open(setup)?;
        let before = fs::read(dir.join("room.json"))?;
        assert_eq!(read(dir.clone())?.workspace, setup.layout.workspace()?);
        assert_eq!(open(Setup::default())?, dir);
        assert_eq!(fs::read(dir.join("room.json"))?, before);
        Ok(())
    }
    #[test]
    fn another_studio_opens_layouts_without_a_tour() {
        let root = tempfile::tempdir().unwrap();
        catalog::create_room(root.path(), "Original", Setup::default()).unwrap();
        let mut s = Studio::new(root.path().into());
        s.rooms = catalog::catalog(root.path()).unwrap();
        let mut rt = rune::Runtime::new(s, view, (1100., 720.), rune::Env::default());
        rt.frame(0.);
        rt.frame(0.05);
        click(&mut rt, "new");
        assert_eq!(rt.state.name.text, "Studio 2");
        assert!(!rt.state.show_tour);
        click(&mut rt, "layout-editor");
        assert_eq!(rt.state.setup.layout, StudioLayout::Editor);
        capture(&mut rt, 1100., 720., "Another");
    }

    #[test]
    fn picker_keeps_custom_names_and_the_tour_is_optional() {
        for (w, h) in [(1300., 800.), (720., 540.), (410., 350.)] {
            let root = tempfile::tempdir().unwrap();
            let s = Studio::new(root.path().into());
            let mut rt = rune::Runtime::new(s, view, (w, h), rune::Env::default());
            rt.frame(0.);
            rt.frame(0.05);
            click(&mut rt, "new");
            rt.frame(0.05);
            assert!(rt.state.page == Page::Starters);
            let ([x, y, width, height], _) = rt.presented("create").unwrap();
            assert!(
                x >= 0. && y >= 0. && x + width <= w && y + height <= h,
                "create bounds {x} {y} {width} {height} within {w}x{h}"
            );
            click(&mut rt, "tour-choice");
            assert!(!rt.state.show_tour);
            click(&mut rt, "tour-choice");
            assert_eq!(rt.state.name.text, "My studio");
            assert!(rt.find("classic").is_none());
            capture(&mut rt, w, h, &format!("First-{w}"));
            if w > 1000. {
                click(&mut rt, "choose-layout");
                click(&mut rt, "layout-interview");

                rt.update(|s, _| s.name = TextEdit::new("The Morning Show"));
                click(&mut rt, "layout-live");
                click(&mut rt, "layout-interview");
                assert_eq!(rt.state.setup.layout, StudioLayout::Interview);
                assert_eq!(rt.state.name.text, "The Morning Show");
            }
            capture(&mut rt, w, h, &format!("Picker-{w}"));
            click(&mut rt, "starter-back");
            assert!(rt.state.page == Page::Studios);
            assert!(!root.path().join("rooms").exists());
        }
    }

    #[test]
    fn tour_follows_visible_panels_and_never_runs_a_room_command() {
        for layout in StudioLayout::ALL {
            let root = tempfile::tempdir().unwrap();
            let (handle, commands, _plan) = engine::initial_room(root.path()).unwrap();
            let mut snapshot = handle.snapshot();
            Setup { layout, starter: Starter::Classic }.apply(&mut snapshot.project).unwrap();
            let mut state = Studio::new(root.path().into());
            state.page = Page::Studio;
            state.live = Some(Live {
                handle,
                snapshot,
                performance: StudioPerformance::new(0),
                clip_view: Some(Default::default()),
                broadcast_view: Default::default(),
                surfaces: std::array::from_fn(|_| NativeSurface::new()),
                guest_thumbnail: NativeSurface::new(),
                worker: None,
                reviewing: Default::default(),
                previewing: Default::default(),
                guest_view: Default::default(),
                updated: Instant::now(),
            });
            start(&mut state);
            let (w, h) = (1220., 760.);
            let count = steps(&state, w, h).len();
            assert!((3..=5).contains(&count));
            let mut rt = rune::Runtime::new(state, view, (w, h), rune::Env::default());
            rt.frame(0.);
            rt.frame(0.03);
            click(&mut rt, "tour-next");
            click(&mut rt, "tour-back");
            for i in 0..count {
                assert_eq!(rt.state.tour, Some(i));
                assert!(rt.presented("tour-highlight").is_some());
                let ([x, y, cw, ch], _) = rt.presented("tour-card").unwrap();
                assert!(x >= 0. && y >= 0. && x + cw <= w && y + ch <= h);
                if i == 0 || (layout == StudioLayout::Interview && i == 2) {
                    capture(&mut rt, w, h, &format!("Tour-{layout:?}-{i}"));
                }
                click(&mut rt, "tour-next");
            }
            assert!(rt.state.tour.is_none());
            click(&mut rt, "desk-settings");
            click(&mut rt, "studio-tour");
            click(&mut rt, "tour-skip");
            assert!(rt.state.tour.is_none());
            rt.update(|s, _| {
                s.live.as_mut().unwrap().snapshot.recording = true;
                start(s);
            });
            assert!(rt.state.tour.is_none());
            assert!(commands.try_recv().is_err());
        }
    }
}

//! A separate operator window shares the active studio's command path. Only the
//! layout selection and preview orientation belong to this window.
use super::*;
use crate::model::{SetLayoutChoice, SetLayoutPair};
use std::path::PathBuf;

#[derive(Default)]
pub(super) struct Launcher {
    window: Option<rune::AppHandle<Controller>>,
    last: Option<(PathBuf, String, Option<String>, SetLayoutPair, u64, u64)>,
}

#[derive(Default)]
struct Controller {
    primary: Option<rune::AppHandle<Studio>>,
    source: Option<Source>,
    library: set_library::Library,
    selected: Option<SetLayoutPair>,
    portrait: bool,
}

struct Source {
    root: PathBuf,
    snapshot: Snapshot,
    set: String,
    show: Option<String>,
    current: SetLayoutPair,
}

pub(super) fn register(main: &mut rune::App<Studio>) {
    let primary = main.handle();
    let app = rune::App::new(AppSpec {
        setup: Some(|s: &mut Controller, wake| s.library.setup(wake)),
        poll: Some(|s, _, _| s.library.poll()),
        min_size: Some((360., 360.)),
        ..AppSpec::new("Second controller", (700., 565.), Controller::default, view)
    });
    let (handle, _) = main.window(
        rune::WindowSpec::from_app("second-controller", app).options(rune::WindowOptions {
            visible: false,
            ..Default::default()
        }),
    );
    handle.update(move |s, _| s.primary = Some(primary));
    main.handle()
        .update(move |s, _| s.controller_window.window = Some(handle));
}

pub(super) fn sync(s: &mut Studio, open: bool) {
    let Some(window) = &s.controller_window.window else {
        return;
    };
    if !open && !window.is_visible() {
        return;
    }
    let target = s
        .live
        .as_ref()
        .and_then(|l| panels::set_control_target(s, &l.snapshot).map(|t| (l, t)));
    if let Some((live, target)) = target {
        let key = (
            live.handle.root.clone(),
            target.key.clone(),
            target.show_id.map(str::to_owned),
            target.pair.clone(),
            live.snapshot.revision,
            live.snapshot.program_revision,
        );
        if open || s.controller_window.last.as_ref() != Some(&key) {
            let source = Source {
                root: key.0.clone(),
                set: key.1.clone(),
                show: key.2.clone(),
                current: target.pair,
                snapshot: live.snapshot.clone(),
            };
            s.controller_window.last = Some(key);
            window.update(move |c, _| {
                if c.source.as_ref().is_none_or(|old| {
                    old.root != source.root || old.set != source.set || old.show != source.show
                }) {
                    c.selected = None;
                }
                c.source = Some(source);
            });
        }
    } else if s.controller_window.last.take().is_some() {
        window.update(|c, _| {
            c.source = None;
            c.selected = None;
        });
    }
    if open {
        window.open();
        window.focus();
    }
}

fn control(
    id: &str,
    caption: &str,
    active: bool,
    action: impl Fn(&mut Controller) + 'static,
) -> El {
    el().key(id.to_owned())
        .role("button")
        .focusable(true)
        .label(caption.to_owned())
        .radius(6.)
        .px(9.)
        .h(27.)
        .center()
        .fill(color(if active {
            theme::TOOL_SELECTED
        } else {
            SURFACE
        }))
        .hover_fill(color(theme::GRIP_HOVER))
        .child(title(caption, 12., 600., TEXT))
        .on_press(action)
}

fn take(c: &mut Controller) {
    let (Some(primary), Some(source), Some(pair)) = (&c.primary, &c.source, c.selected.clone())
    else {
        return;
    };
    let (root, key, show, segment) = (
        source.root.clone(),
        source.set.clone(),
        source.show.clone(),
        source.snapshot.program_segment.clone(),
    );
    primary.update(move |s, _| {
        let Some(live) = &s.live else { return };
        let snapshot = live.handle.snapshot();
        let Some(t) = panels::set_control_target(s, &snapshot) else {
            return;
        };
        if live.handle.root != root
            || t.key != key
            || t.show_id != show.as_deref()
            || !snapshot
                .project
                .production
                .sets
                .get(&key)
                .is_some_and(|set| pair.exists_in(set))
        {
            return;
        }
        if t.running && snapshot.program_segment == segment {
            if let Some((show, segment)) = segment {
                s.send(RoomCommand::ShowLayout {
                    show,
                    segment,
                    layout: Some(pair),
                });
            }
        } else if !t.set_on_output && snapshot.program_kind == "set" && snapshot.project.mounted_set.as_ref() == Some(&key) {
            s.send(RoomCommand::MountedLayout { id: key, layout: pair });
        } else if t.set_on_output {
            s.send(RoomCommand::SetMount {
                id: Some(key),
                layout: Some(pair),
            });
        }
    });
}

fn view(c: &Controller, cx: &mut Cx<Controller>) -> El {
    let [w, h] = cx.layout_size("second-layouts").unwrap_or([700., 565.]);
    let mut page = col()
        .key("second-layouts")
        .w_full()
        .h_full()
        .padding(14.)
        .gap(9.)
        .fill(color(BG));
    let Some(source) = &c.source else {
        return page.child(title(
            "Select a set or show in the studio.",
            14.,
            500.,
            MUTED,
        ));
    };
    let p = &source.snapshot.project;
    let Some(set) = p.production.sets.get(&source.set) else {
        return page;
    };
    let show = source
        .show
        .as_ref()
        .and_then(|id| p.production.shows.get(id));
    let mut choices = Vec::new();
    if let Some(show) = show {
        for segment in &show.segments {
            let pair = SetLayoutPair {
                landscape: segment.landscape.clone(),
                vertical: segment.vertical.clone(),
            };
            if !choices
                .iter()
                .any(|item: &SetLayoutChoice| item.pair == pair)
            {
                choices.push(SetLayoutChoice {
                    label: segment.title.clone(),
                    pair,
                });
            }
        }
    }
    for choice in p.set_layout_choices(&source.set) {
        if !choices.iter().any(|item| item.pair == choice.pair) {
            choices.push(choice);
        }
    }
    let Some(selected) = choices
        .iter()
        .find(|item| Some(&item.pair) == c.selected.as_ref())
        .or_else(|| choices.iter().find(|item| item.pair == source.current))
        .or(choices.first())
    else {
        return page;
    };
    let name = crate::model::set_label(source.show.as_deref().unwrap_or(&source.set));
    page = page.child(
        row()
            .items_center()
            .gap(4.)
            .child(title(name, 19., 650., TEXT).grow(1.))
            .child(control(
                "controller-landscape",
                "Landscape",
                !c.portrait,
                |c| c.portrait = false,
            ))
            .child(control(
                "controller-portrait",
                "Portrait",
                c.portrait,
                |c| c.portrait = true,
            )),
    );
    let preview = |pair: &SetLayoutPair, width, height| {
        let layout = if c.portrait {
            &pair.vertical
        } else {
            &pair.landscape
        };
        c.library
            .layout_image(
                &source.root,
                p,
                &source.set,
                set,
                None,
                layout,
                width,
                height,
            )
            .unwrap_or_else(|| el().size(width, height).fill(color(PANEL)))
    };
    let available = (w - 28.).max(120.);
    let aspect = if c.portrait { 9. / 16. } else { 16. / 9. };
    let height = (available / aspect).min((h * 0.51).clamp(130., 410.));
    page = page.child(
        el().w_full()
            .h(height)
            .center()
            .fill(color(PANEL))
            .child(preview(&selected.pair, height * aspect, height)),
    );
    let mut caption = row()
        .items_center()
        .child(title(&selected.label, 14., 650., TEXT).grow(1.));
    if c.selected.is_some()
        && selected.pair != source.current
        && ((source.snapshot.program_kind == "set"
            && p.mounted_set.as_ref() == Some(&source.set))
            || (show.is_some()
                && source
                    .snapshot
                    .program_segment
                    .as_ref()
                    .is_some_and(|seg| Some(&seg.0) == source.show.as_ref())))
    {
        caption = caption.child(control("controller-take", "Take layout", true, take));
    }
    page = page.child(caption);
    let columns = ((available + 6.) / 138.).floor().clamp(2., 6.) as usize;
    let width = (available - 6. * (columns - 1) as f32) / columns as f32;
    let mut strip = col().gap(6.);
    for group in choices.chunks(columns) {
        let mut line = row().gap(6.);
        for choice in group {
            let pair = choice.pair.clone();
            let id = format!("controller-shot-{}-{}", pair.landscape, pair.vertical);
            let h = width * 9. / 16.;
            line = line.child(
                col()
                    .key(id)
                    .w(width)
                    .gap(3.)
                    .padding(3.)
                    .radius(6.)
                    .border(
                        1.,
                        color(if selected.pair == pair {
                            MINT
                        } else {
                            theme::ROW
                        }),
                    )
                    .role("button")
                    .label(choice.label.clone())
                    .focusable(true)
                    .child(el().w_full().h(h).center().child(preview(
                        &pair,
                        (h * aspect).min(width - 6.),
                        h,
                    )))
                    .child(title(&choice.label, 12., 550., TEXT))
                    .on_press(move |c: &mut Controller| c.selected = Some(pair.clone())),
            );
        }
        strip = strip.child(line);
    }
    page.child(strip.min_h(0.).grow(1.).scroll(Default::default()))
}

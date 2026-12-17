//! A recording has its own clock. Scrolling or marking it never seeks the
//! edit, changes the monitor or issues a Program command.
use super::*;
use crate::nle::live::Capture;

const REC: u32 = 0xff7664;

#[derive(Clone, Copy)]
struct View {
    first: f64,
    span: f64,
    lo: f64,
    last: f64,
}

impl View {
    fn new(c: &Capture, fps: u32) -> Self {
        let span = c.seconds.unwrap_or(30.) * fps.max(1) as f64;
        let lo = c.start() as f64;
        let last = (c.edge as f64 - span * 0.96).max(lo);
        let first = c.first.unwrap_or(last).clamp(lo, last);
        Self {
            first,
            span,
            lo,
            last,
        }
    }
    fn shift(self, c: &mut Capture, delta: f64) {
        if c.drag.is_some() || !delta.is_finite() || delta == 0. {
            return;
        }
        let old = c.first.unwrap_or(self.last).clamp(self.lo, self.last);
        let next = (old + delta).clamp(self.lo, self.last);
        if next != old {
            c.first = (next < self.last).then_some(next);
        }
    }
    fn zoom(self, c: &mut Capture, fps: u32, at: f64, factor: f64) {
        if c.drag.is_some() || !factor.is_finite() || factor <= 0. {
            return;
        }
        let anchor = self.first + self.span * at;
        c.seconds = Some((c.seconds.unwrap_or(30.) / factor).clamp(2., 120.));
        let next = Self::new(c, fps);
        let left = (anchor - next.span * at).clamp(next.lo, next.last);
        c.first = (left < next.last).then_some(left);
    }
}

fn toggle(s: &Studio, key: &str) -> El {
    let closed = s.nle.capture.collapsed;
    tool(
        key,
        if closed { "chevron-down" } else { "chevron-up" },
        if closed {
            "Expand capture lane"
        } else {
            "Collapse capture lane"
        },
        false,
        |s| s.nle.capture.collapsed ^= true,
    )
    .size(24., 23.)
}

fn follow(c: &Capture, view: View) -> El {
    let on = c.first.is_none();
    chip(
        "program-follow",
        if c.running {
            "Follow live"
        } else {
            "Go to end"
        },
        on && c.running,
        move |s| {
            s.nle.capture.first = (on && s.nle.capture.running).then_some(view.first);
        },
    )
    .fill(if on && c.running {
        color(theme::TOOL_SELECTED)
    } else {
        color(SURFACE)
    })
    .help(if on && c.running {
        "Pause automatic scrolling"
    } else {
        "Return to the latest footage"
    })
}

fn auto_add(s: &Studio) -> El {
    let active = s.nle.capture.auto_adding();
    chip(
        "program-auto",
        if active { "Auto-add on" } else { "Auto-add" },
        active,
        |s| s.nle.toggle_auto_add(),
    )
    .fill(if active {
        color(theme::TOOL_SELECTED)
    } else {
        color(SURFACE)
    })
    .disabled(!active && !s.nle.can_auto_add())
    .help(
        "Append each new completed section to the end of V1 on this timeline. Undo stops auto-add.",
    )
}

fn save(s: &Studio, empty: bool) -> El {
    let saving = s
        .live
        .as_ref()
        .and_then(|l| l.clip_view.as_ref())
        .is_some_and(|(v, _)| v.saving);
    chip(
        "program-save",
        if saving { "Saving…" } else { "Save clip" },
        false,
        |s| {
            let clips = s.live.as_ref().and_then(|l| {
                l.handle
                    .media
                    .try_lock()
                    .ok()
                    .and_then(|m| m.as_ref().map(|media| media.clips.clone()))
            });
            s.nle.status = match clips {
                Some(library) => match s.nle.save_program(&library) {
                    Ok(()) => "Saving highlight to Clips…".into(),
                    Err(e) => e.to_string(),
                },
                None => "Clips unavailable · try again".into(),
            };
        },
    )
    .disabled(saving || empty || s.live.is_none())
    .fill(color(SURFACE))
    .help("Save the selected footage to Clips without publishing")
}

pub(super) fn lane(s: &Studio, width: f32, h: f32, tracks_h: f32) -> El {
    let n = &s.nle;
    let c = &n.capture;
    let fps = n.edit.fps.max(1);
    let compact = c.collapsed;
    let full = h > 40.;
    let head = if width > 420. { 130. } else { 85. };
    let tools = if width < 450. {
        0.
    } else if width < 650. {
        124.
    } else {
        220.
    };
    let w = (width - head - tools - 26.).max(10.);
    let view = View::new(c, fps);
    let (first, span) = c
        .drag
        .map(|(_, a, b)| (a, b))
        .unwrap_or((view.first, view.span));
    let x = |f: u64| (((f as f64 - first) / span).clamp(0., 1.) * w as f64) as f32;
    let ready = c.ready();
    let (a, b) = c.range();
    let state = if c.running { REC } else { GRAY };
    let status = c.problem.as_deref().unwrap_or_else(|| {
        if c.selection.is_some() {
            "Selection"
        } else if ready == 0 {
            "Preparing…"
        } else {
            "Ready"
        }
    });
    let duration = if a < b && c.problem.is_none() {
        format!(
            "{} · {:.1}s",
            if c.selection.is_some() {
                "Selected"
            } else {
                "Last"
            },
            (b - a) as f64 / fps as f64
        )
    } else {
        status.to_string()
    };
    let speech = c.parts.back().map_or("", |p| p.speech);
    let mut label = col().w(head).h(h).px(7.).gap(1.).clip_rounded(0.);
    let dot = el().size(7., 7.).radius(4.).fill(color(state));
    let clock = title(timecode(c.edge, fps), 11., 600., WHITE);
    if compact {
        label = label.child(
            row()
                .items_center()
                .h(h)
                .gap(6.)
                .child(dot)
                .child(title(if c.running {"REC"} else {"END"},10.,650.,state))
                .child(clock),
        );
    } else {
        label = label
            .child(
                row()
                    .items_center()
                    .gap(5.)
                    .h(if full { 21. } else { 16. })
                    .child(dot)
                    .child(title(c.label(), 11., 650., state)),
            )
            .child(clock);
        if full {
            label = label.child(
                title(duration, 10., 550., if a == b { GRAY } else { MINT }).help(format!(
                    "{} – {}  ·  {speech}",
                    timecode(a, fps),
                    timecode(b, fps)
                )),
            );
        }
    }
    let mut strip = el()
        .key("program-recording-strip")
        .size(w, h - 4.)
        .clip_rounded(4.)
        .fill(color(CANVAS))
        .instant_changes()
        .label("Recorded Program range")
        .help("Scroll to browse. Pinch to zoom. Drag to mark a highlight. Red is still recording.")
        .cursor(Cursor::ResizeEw)
        .on_magnify(move |s: &mut Studio, e, _| {
            view.zoom(
                &mut s.nle.capture,
                fps,
                (e.x / w).clamp(0., 1.) as f64,
                1. + f64::from(e.delta),
            );
            true
        })
        .on_wheel(move |s: &mut Studio, e, _| {
            if e.x < 0. {
                tracks::scroll_lanes(s, tracks_h, e.dy);
                return true;
            }
            if e.mods.cmd {
                view.zoom(
                    &mut s.nle.capture,
                    fps,
                    (e.x / w).clamp(0., 1.) as f64,
                    (e.dy as f64 * 0.009).exp(),
                );
            } else {
                let (dx, dy) = if e.dx == 0. && (e.mods.shift || !e.precise) {
                    (e.dy, 0.)
                } else {
                    (e.dx, e.dy)
                };
                view.shift(&mut s.nle.capture, -f64::from(dx / w) * span);
                tracks::scroll_lanes(s, tracks_h, dy);
            }
            true
        })
        .on_drag(move |s: &mut Studio, d, _| {
            let c = &mut s.nle.capture;
            if d.cancelled() {
                c.drag = None;
                c.selection = None;
                return;
            }
            let (lo, hi) = (c.start(), c.ready());
            let pos = |start: f64, length: f64| {
                let at = start + f64::from((d.x / d.w.max(1.)).clamp(0., 1.)) * length;
                (at.round() as u64).clamp(lo, hi)
            };
            if d.phase == Phase::Down {
                c.drag = Some((pos(first, span), first, span));
            }
            if let Some((origin, offset, length)) = c.drag {
                let to = pos(offset, length);
                let origin = origin.clamp(lo, hi);
                c.selection = (to != origin).then_some((origin.min(to), origin.max(to)));
                if d.phase == Phase::Up {
                    if c.selection.is_some() && c.running {
                        c.first = Some(offset);
                    }
                    c.drag = None;
                }
            }
        });
    let top = if full {
        16.
    } else if compact {
        5.
    } else {
        0.
    };
    let can_pan = view.last > view.lo;
    let picture = h
        - top
        - 4.
        - if compact {
            5.
        } else if can_pan && full {
            8.
        } else {
            0.
        };
    if full {
        let step = [1, 2, 5, 10, 15, 30, 60]
            .into_iter()
            .find(|sec| *sec as f64 * fps as f64 * w as f64 / span >= 53.)
            .unwrap_or(60)
            * u64::from(fps);
        let mut at = (first.ceil() as u64).div_ceil(step) * step;
        while (at as f64) < first + span {
            let sec = at / u64::from(fps);
            if x(at) + 36. < w {
                strip = strip.child(
                    title(format!("{:02}:{:02}", sec / 60, sec % 60), 10., 500., GRAY)
                        .absolute(x(at) + 3., 0.),
                );
            }
            at += step;
        }
    }
    for part in &c.parts {
        let left = x(part.start);
        let size = x(part.end) - left;
        if size <= 0. {
            continue;
        }
        let mut frame = el()
            .absolute(left, top)
            .size(size + 0.5, picture)
            .fill(color(theme::TRACK_SELECTED));
        if let Some(image) = part.cover.clone().and_then(tracks::decoded_thumb) {
            frame = frame.pixels_fit(&image, SurfaceFit::Fill);
        }
        strip = strip.child(frame).child(
            el().absolute(left, top + picture - 2.)
                .size(size + 0.5, 2.)
                .fill(color(MINT)),
        );
    }
    let edge = x(c.edge);
    let tail = (edge - x(ready)).max(0.);
    if tail > 0. {
        strip = strip.child(
            el().absolute(x(ready), top)
                .size(tail, picture)
                .fill(color(0x522c30)),
        );
        for i in 0..(tail / 7.) as usize {
            strip = strip.child(
                el().absolute(x(ready) + i as f32 * 7., top)
                    .size(1., picture)
                    .fill(color(0x78393a)),
            );
        }
    }
    if let Some(draft) = n.reviewed() {
        for (from,to) in c.draft_ranges(draft) {
            if x(to)>x(from) {
                strip = strip.child(el().absolute(x(from), top).size(x(to)-x(from), picture)
                    .fill(color(0x9273e8).alpha(0.28)).border(2., color(0xc8aaff))
                    .help("Assistant highlight in this take"));
            }
        }
    }
    if full && !n.ui.stories.open && n.reviewed().is_none() {
        for quote in c.quotes() {
            let pos = x(quote.start);
            if quote.start as f64 >= first && pos + 7. <= w {
                strip = strip.child(el().key(format!("quote-{}", quote.start))
                    .absolute(pos, top).size(7., 10.).radius(2.).fill(color(MINT))
                    .role("button").label(quote.text.clone()).help(quote.text)
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut Studio| s.nle.capture.mark_quote(quote.start,quote.end)));
            }
        }
    }
    if c.selection.is_some() && x(b) > x(a) {
        let (left, right) = (x(a), x(b));
        strip = strip.child(
            el().absolute(left, top)
                .size(right - left, picture)
                .border(2., color(MINT)),
        );
        for at in [left, right] {
            strip = strip.child(
                el().absolute(at - 2., top)
                    .size(4., picture)
                    .radius(2.)
                    .fill(color(MINT)),
            );
        }
    }
    if c.edge as f64 <= first + span {
        strip = strip.child(
            el().absolute((edge - 2.).max(0.), 0.)
                .size(2., top + picture)
                .fill(color(state)),
        );
    }
    if full && can_pan {
        let thumb = (w as f64 * span / (view.last - view.lo + span)).clamp(10., w as f64) as f32;
        let offset = ((first - view.lo) / (view.last - view.lo)).clamp(0., 1.) as f32 * (w - thumb);
        strip = strip.child(
            el().key("capture-scroll")
                .absolute(0., top + picture)
                .size(w, 8.)
                .cursor(Cursor::Grab)
                .label("Scroll recording")
                .child(
                    el().absolute(offset, 2.)
                        .size(thumb, 4.)
                        .radius(2.)
                        .fill(color(theme::GRIP)),
                )
                .on_drag(move |s: &mut Studio, d, _| {
                    if d.phase == Phase::Down {
                        d.data = if (offset..=offset + thumb).contains(&d.x) {
                            d.x - offset
                        } else {
                            thumb / 2.
                        };
                    }
                    if d.cancelled() {
                        return;
                    }
                    let fraction = ((d.x - d.data) / (w - thumb).max(1.)).clamp(0., 1.);
                    s.nle.capture.first = (fraction < 1.)
                        .then_some(view.lo + (view.last - view.lo) * fraction as f64);
                }),
        );
    }
    let mut lane = row()
        .key("live-program-lane")
        .w_full()
        .h(h)
        .items_center()
        .clip_rounded(0.)
        .fill(color(PANEL))
        .child(label.on_wheel(move |s: &mut Studio, e, _| {
            tracks::scroll_lanes(s, tracks_h, e.dy);
            true
        }))
        .child(strip);
    if tools > 0. {
        let cut = chip("program-cut", "New highlight", true, |s| {
            s.nle.cut_program()
        })
        .disabled(a >= b || n.reviewed().is_some())
        .help("Open the selection or the last 15 seconds in a new timeline");
        let mut settings = row()
            .h(25.)
            .w_full()
            .gap(4.)
            .items_center()
            .scroll_x()
            .child(follow(c, view));
        if c.running || c.auto_adding() {
            settings = settings.child(auto_add(s));
        }
        if !compact {
            settings = settings.child(
                chip("program-fit", "Fit", false, |s| {
                    let n = &mut s.nle;
                    n.capture.seconds = Some(
                        ((n.capture.edge - n.capture.start()) as f64
                            / n.edit.fps.max(1) as f64
                            / 0.96)
                            .clamp(2., 120.),
                    );
                    n.capture.first = None;
                })
                .help("Fit all available footage"),
            );
        }
        let mut controls = col().w(tools).px(6.).gap(4.);
        if full {
            controls = controls.child(
                row()
                    .w_full()
                    .h(25.)
                    .gap(4.)
                    .items_center()
                    .scroll_x()
                    .child(cut)
                    .child(save(s, a >= b)),
            );
        } else if !compact {
            settings = settings.child(cut).child(save(s, a >= b));
        }
        lane = lane.child(controls.child(settings));
    }
    lane.child(toggle(s,"capture-fold"))
}

#[cfg(test)]
#[test]
fn continuous_follow_and_manual_browsing_are_independent_of_the_edit() {
    let mut c = Capture::default();
    let view = |c: &Capture| View::new(c, 30);
    c.edge = 1200;
    let first = view(&c).first;
    c.edge += 1;
    assert_eq!(view(&c).first, first + 1.);
    view(&c).shift(&mut c, -160.);
    let paused = view(&c).first;
    c.edge += 400;
    assert_eq!(view(&c).first, paused);
    let anchor = paused + view(&c).span * 0.3;
    view(&c).zoom(&mut c, 30, 0.3, 2.);
    assert!((view(&c).first + view(&c).span * 0.3 - anchor).abs() < 0.01);
    view(&c).shift(&mut c, 5000.);
    assert_eq!(c.first, None);
}
// Use the actual prepared images in the Rune UI. No device, room connection,
// model or external destination is needed for the interaction test.
#[cfg(test)]
pub(crate) fn verify_drag(c: &crate::nle::live::Capture, edit: &Arc<Edit>) {
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Studio::new(tmp.path().into());
    s.nle.edit = edit.clone();
    s.nle.capture.running = true;
    s.nle.capture.parts = c.parts.clone();
    s.nle.capture.edge = 260;
    s.nle.capture.set_test_rate(edit.fps);
    s.nle.fixture_covers();
    s.nle.visible = true;
    setup(Arc::new(|| {}));
    let mut ui = rune::Runtime::new(
        s,
        |s, _| panel(s, 1160., 260.),
        (1160., 260.),
        rune::Env::default(),
    );
    ui.frame(0.);
    ui.settle_all();
    let (x, y) = ui.find("program-recording-strip").unwrap();
    ui.pointer_down(x - 350., y);
    ui.frame(0.02);
    ui.pointer_move(x - 265., y);
    ui.frame(0.02);
    ui.pointer_up(x - 265., y);
    ui.frame(0.02);
    let (a, b) = ui.state.nle.capture.selection.expect("mark a live excerpt");
    assert!(b > a && b <= 180 && b <= c.ready());
    assert_eq!(ui.state.nle.position, 0);
    assert_eq!(&ui.state.nle.edit, edit);
    if let Some(dir) = std::env::var_os("PRODUCER_LIVE_PNG_DIR") {
        for _ in 0..10 {
            std::thread::sleep(std::time::Duration::from_millis(25));
            ui.frame(0.03);
        }
        crate::rune_studio::test_capture::capture(
            &mut ui,
            1160,
            260,
            &std::path::PathBuf::from(dir).join("program-strip.png"),
        );
    }
    let click = |ui: &mut rune::Runtime<Studio>, key: &str| {
        let (x, y) = ui.find(key).expect(key);
        ui.pointer_down(x, y);
        ui.pointer_up(x, y);
        ui.frame(0.02);
        ui.settle_all();
        ui.frame(0.02);
    };
    assert!(ui.find("close-timeline").is_none());
    click(&mut ui, "program-follow");
    assert!(ui.state.nle.capture.first.is_none());
    click(&mut ui, "program-auto");
    assert!(ui.state.nle.capture.auto_adding());
    click(&mut ui, "capture-fold");
    assert!(ui.state.nle.capture.collapsed);
    assert_eq!(ui.presented("live-program-lane").unwrap().0[3], 28.);
    assert!(ui.state.nle.capture.running && ui.state.nle.capture.auto_adding());
    assert_eq!(ui.state.nle.capture.selection, Some((a, b)));
    if let Some(dir) = std::env::var_os("PRODUCER_LIVE_PNG_DIR") {
        for _ in 0..12 {ui.frame(0.03);}
        crate::rune_studio::test_capture::capture(
            &mut ui,
            1160,
            260,
            &std::path::PathBuf::from(dir).join("compact.png"),
        );
    }
    click(&mut ui, "capture-fold");
    click(&mut ui, "program-auto");
    assert!(!ui.state.nle.capture.auto_adding());
    ui.update(|s, _| {
        s.nle.capture.seconds = Some(5.);
        s.nle.ui.audio_tracks = 7;
    });
    ui.frame(0.02);
    ui.settle_all();
    let (x, y) = ui.find("program-recording-strip").unwrap();
    ui.wheel_event(rune::WheelEvent::new(90., -14.).at(x, y).precise(true));
    ui.frame(0.02);
    let left = ui.state.nle.capture.first.unwrap();
    assert!(left > 0. && left < 116.);
    assert_eq!(ui.state.nle.ui.track_y, 14.);
    ui.wheel_event(rune::WheelEvent::new(-40., -9.).at(60., y).precise(true));
    ui.frame(0.02);
    assert_eq!(ui.state.nle.ui.track_y, 23.);
    assert_eq!(ui.state.nle.capture.first, Some(left));
    ui.magnify_event(rune::MagnifyEvent::new(0.25).at(x, y));
    ui.frame(0.02);
    assert_eq!(ui.state.nle.capture.seconds, Some(4.));
    assert_eq!(ui.state.nle.position, 0);
    assert_eq!(ui.state.nle.capture.selection, Some((a, b)));
    assert_eq!(&ui.state.nle.edit, edit);
    let (x, y) = ui.find("program-cut").unwrap();
    ui.pointer_down(x, y);
    ui.pointer_up(x, y);
    ui.frame(0.02);
    assert_eq!(ui.state.nle.edit.duration(), b - a);
    assert!(!ui.state.nle.private());
}

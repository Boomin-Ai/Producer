//! Small illustrative swatches. Rendering the browser never opens media files,
//! runs ffmpeg, or changes the monitor. Only the hovered swatch animates.
use super::*;
use std::{cell::RefCell, collections::HashMap};

pub(super) fn presets(s: &Studio, g: Geometry, filter: &str) -> El {
    let n = &s.nle;
    let Some((category, names)) = GROUPS.get(n.ui.library) else {
        return empty(s, false);
    };
    let names: Vec<_> = names
        .iter()
        .copied()
        .filter(|name| {
            (!n.ui.favorite_only || n.favorite(name)) && name.to_lowercase().contains(filter)
        })
        .collect();
    let mut body = col().w_full().gap(7.);
    let motion = (*category == "Graphics").then(|| super::motion::shelf(s, g, filter)).flatten();
    let has_motion = motion.is_some();
    if let Some(section) = motion {
        body = body.child(section);
        if !names.is_empty() {
            body = body.child(title("Graphics", 12., 620., TEXT));
        }
    }
    for group in names.chunks(g.cols) {
        let mut line = row().w_full().gap(7.);
        for &name in group {
            let action = match *category {
                "Transitions" => "Drop between two video clips",
                "Filters" | "Effects" => "Drop on video or an adjustment layer",
                _ => "Drop on the timeline",
            };
            let mut item = if g.list {
                row().items_center().gap(6.)
            } else {
                col()
            };
            item = item
                .size(g.width, g.height)
                .key(format!("preset-{name}"))
                .role("button")
                .label(name)
                .help(format!("{name} · {action} or click to apply"))
                .focusable(true)
                .focus_ring(1., 1., color(MINT))
                .radius(6.)
                .hover_tracks_bounds()
                .hover_fill(color(theme::ROW))
                .on_hover_change(move |s: &mut Studio, on, _| {
                    let hover = &mut s.nle.ui.assets.hover_preview;
                    if on {
                        *hover = Some((name, Instant::now()));
                    } else if hover.is_some_and(|(k, _)| k == name) {
                        *hover = None;
                    }
                })
                .on_press(move |s: &mut Studio| apply(s, name, s.nle.timeline_position()))
                .drag_threshold(4.);
            let hover =
                n.ui.assets
                    .hover_preview
                    .filter(|(k, _)| *k == name && n.ui.assets.drag.is_none());
            let step = hover.map_or(8, |(_, start)| {
                ((start.elapsed().as_millis() % 1580).saturating_sub(160) / 60).min(20) as u8
            });
            let art = if *category == "Transitions" {
                super::transition::tile(s,name,g.image_w,g.image_h,false)
            } else { None }.unwrap_or_else(|| swatch(name, g.image_w, g.image_h, step, hover.is_some()));
            let star = n.favorite(name);
            let mut label = row()
                .h(21.)
                .min_w(0.)
                .items_center()
                .gap(2.)
                .child(title(name.trim_end_matches(" Transition"), 11., 550., TEXT).grow(1.));
            if star || hover.is_some() {
                label = label.child(
                    chip(
                        &format!("favorite-preset-{name}"),
                        if star { "★" } else { "☆" },
                        star,
                        move |s| s.nle.star(name),
                    )
                    .label(format!("Favorite {name}"))
                    .size(20., 19.)
                    .px(0.),
                );
            }
            label = if g.list {
                label.w(0.).grow(1.)
            } else {
                label.w_full()
            };
            line = line.child(tracks::preset_drag(s, name, item.child(art).child(label)));
        }
        body = body.child(line);
    }
    if *category == "Graphics" && !n.ui.favorite_only {
        if let Some(cues) = set_overlays(s, filter) {
            return body.child(cues);
        }
    }
    if names.is_empty() && !has_motion {
        return empty(s, false);
    }
    body
}

// Build the artwork swatches off the UI thread. The image bindings can
// repaint in place without invalidating the current timeline frame.
fn swatch_height(name: &str) -> u32 {
    match name {
        "Beacon" => 122,
        "Chapter" => 162,
        _ => 110,
    }
}

fn artwork(name: &'static str) -> rune::Pixels {
    thread_local! {
        static ART: RefCell<HashMap<&'static str, rune::Pixels>> = RefCell::new(HashMap::new());
    }
    ART.with(|items| {
        items
            .borrow_mut()
            .entry(name)
            .or_insert_with(|| {
                let pixels = rune::Pixels::new();
                let target = pixels.clone();
                std::thread::spawn(move || {
                    if let Some(plate) = crate::render_graph::overlay::preset(name) {
                        if let Ok(image) =
                            crate::render_graph::overlay::raster(&plate, 480, swatch_height(name))
                        {
                            target.set(480, swatch_height(name), image.as_raw().clone());
                        }
                    }
                });
                pixels
            })
            .clone()
    })
}

pub(super) fn swatch(name: &'static str, w: f32, h: f32, step: u8, hover: bool) -> El {
    let size = (h * 0.34).clamp(10., 26.);
    let tile = el()
        .size(w, h)
        .clip_rounded(5.)
        .fill(color(SURFACE))
        .center();
    match name {
        "Aerie" | "Meridian" | "Orbit" | "Beacon" | "Chapter" => {
            let size = (w * 0.095).max(6.);
            let width = w * 0.96;
            let height = width * swatch_height(name) as f32 / 480.;
            let inset = if matches!(name, "Chapter" | "Beacon") {
                0.32
            } else {
                0.05
            };
            let x = (w - width) * 0.5
                - if hover {
                    w * 0.22 * (1. - step as f32 / 9.).max(0.).powi(2)
                } else {
                    0.
                };
            tile.child(
                el().absolute(x, (h - height) * 0.5)
                    .size(width, height)
                    .pixels_fit(&artwork(name), SurfaceFit::Fill)
                    .child(
                        title(name, size, 650., WHITE)
                            .absolute(width * inset, (height - size * 1.25) * 0.5),
                    ),
            )
        }
        "Title" => tile.child(title("Aa", size * 1.4, 550., WHITE)),
        "Headline" => tile.child(title("HEADLINE", size * 0.72, 800., 0xffd583)),
        "Label" => tile.child(el().px(6.).py(2.).radius(3.).fill(color(MINT)).child(title(
            "LABEL",
            size * 0.65,
            650.,
            CANVAS,
        ))),
        "Caption" => tile.child(
            el().px(4.)
                .py(2.)
                .radius(3.)
                .fill(color(CANVAS))
                .child(title("Captions", size * 0.75, 620., WHITE)),
        ),
        "Sticker" => tile.child(title("★", size * 1.6, 580., 0xffce68)),
        "Lower third" => {
            let font = (w * 0.105).clamp(7., 17.);
            let accent = (w * 0.025).clamp(2., 5.);
            tile.child(
                row()
                    .items_center()
                    .gap(accent * 1.5)
                    .pr(accent * 2.)
                    .fill(color(theme::TRACK))
                    .radius(2.)
                    .child(el().size(accent, font * 1.95).fill(color(MINT)))
                    .child(title("Speaker name", font, 650., WHITE)),
            )
        }
        "Adjustment" => tile.child(glyph("mixer", size, MINT)),
        _ => {
            let transition = GROUPS[5].1.contains(&name);
            let frame = if transition {
                step
            } else if hover && step < 7 {
                0
            } else {
                20
            };
            tile.pixels_fit(&illustration(name, frame), SurfaceFit::Fill)
        }
    }
}

type Rgb = [f32; 3];
fn blend(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t.clamp(0., 1.))
}
fn scene(x: f32, y: f32, cold: bool) -> Rgb {
    let (base, sky, land, sun) = if cold {
        (
            [43., 48., 131.],
            [144., 211., 255.],
            [11., 46., 71.],
            [228., 250., 255.],
        )
    } else {
        (
            [120., 74., 154.],
            [255., 167., 92.],
            [74., 25., 64.],
            [255., 242., 182.],
        )
    };
    let x = if cold { 1. - x } else { x };
    let radius = ((x - 0.30) * 1.778).hypot(y - 0.39);
    let mut rgb = blend(base, sky, y * 1.68);
    rgb = blend(rgb, sun, (0.16 - radius) * 55.);
    for i in 0..3 {
        let i = i as f32;
        let y0 = 0.54 + i * 0.17 + 0.12 * (x * 5. + i * 3.).sin() + 0.033 * (x * 17. + i).cos();
        rgb = blend(rgb, blend(sky, land, 0.47 + i * 0.26), (y - y0) * 100.);
    }
    rgb
}

fn sample(name: &str, x: f32, y: f32, t: f32) -> Rgb {
    let a = scene(x, y, false);
    let b = scene(x, y, true);
    let luma = a[0] * 0.3 + a[1] * 0.59 + a[2] * 0.11;
    let distance = (x - 0.5).hypot(y - 0.5);
    let soft = |r: f32, cold: bool| {
        let mut sum = [0.; 3];
        for j in -2..=2 {
            for i in -2..=2 {
                let v = scene(x + i as f32 * r * 0.56, y + j as f32 * r, cold);
                for (c, add) in sum.iter_mut().zip(v) {
                    *c += add / 25.;
                }
            }
        }
        sum
    };
    let result = match name {
        "Dissolve" => return blend(a, b, t),
        "Wipe" => return blend(a, b, 0.5 + (t - x) * 100.),
        "Slide" => {
            return if x + t < 1. {
                scene(x + t, y, false)
            } else {
                scene(x + t - 1., y, true)
            }
        }
        "Dip" | "Flash" => {
            return blend(
                if t < 0.5 { a } else { b },
                if name == "Dip" { [0.; 3] } else { [255.; 3] },
                1. - (t * 2. - 1.).abs(),
            )
        }
        "Zoom" => {
            let z = 1. + 2. * (1. - (t * 2. - 1.).abs());
            return scene((x - 0.5) / z + 0.5, (y - 0.5) / z + 0.5, t >= 0.5);
        }
        "Blur Transition" => return soft(0.13 * (1. - (t * 2. - 1.).abs()), t >= 0.5),
        "Mono" => [luma; 3],
        "Noir" => [(luma - 128.) * 1.45 + 119.; 3],
        "Teal" => [a[0] - 32., a[1] + 23., a[2] + 26.],
        "Warm" => [a[0] + 24., a[1], a[2] - 24.],
        "Cool" => [a[0] - 24., a[1], a[2] + 24.],
        "Punch" => a.map(|v| (v - 128.) * 1.42 + 128.),
        "Fade" => a.map(|v| (v - 128.) * 0.7 + 151.),
        "Lift" => a.map(|v| (v / 255.).powf(0.65) * 255.),
        "Vivid" => a.map(|v| (v - luma) * 1.65 + luma),
        "Vignette" => a.map(|v| v * (1. - distance * distance * 2.3)),
        "Sharpen" => {
            let other = soft(0.012, false);
            std::array::from_fn(|i| a[i] + 1.5 * (a[i] - other[i]))
        }
        "Blur" => soft(0.065, false),
        "Dream" => soft(0.023, false),
        _ => a,
    };
    blend(a, result, t)
}

fn illustration(name: &'static str, step: u8) -> rune::Pixels {
    // Only 21 frames per transition, two frames per filter, < 4 MiB total.
    thread_local! {static CACHE: RefCell<HashMap<(&'static str,u8),rune::Pixels>>=RefCell::new(HashMap::new());}
    CACHE.with(|cache| {
        cache
            .borrow_mut()
            .entry((name, step))
            .or_insert_with(|| {
                let mut rgba = Vec::with_capacity(96 * 54 * 4);
                for j in 0..54 {
                    for i in 0..96 {
                        let pixel = sample(name, i as f32 / 95., j as f32 / 53., step as f32 / 20.);
                        rgba.extend(pixel.map(|v| v as u8));
                        rgba.push(255);
                    }
                }
                let out = rune::Pixels::new();
                out.set(96, 54, rgba);
                out
            })
            .clone()
    })
}

fn set_overlays(s: &Studio, filter: &str) -> Option<El> {
    use crate::nle::set_overlays;
    let project = &s.live.as_ref()?.snapshot.project;
    let choices = set_overlays::catalog(project);
    let mut list = col()
        .w_full()
        .gap(6.)
        .child(el().h(1.).w_full().fill(color(LINE)))
        .child(title("Set overlays", 12., 620., TEXT))
        .child(
            title(
                "Copies editable text and placement for both views. Uses timeline fonts.",
                11.,
                460.,
                GRAY,
            )
            .wrap(),
        );
    let mut count = 0;
    for item in choices {
        if !item.label.to_lowercase().contains(filter) {
            continue;
        }
        count += 1;
        let label = item.label;
        let key = format!("copy-set-cue-{}", item.cue);
        if let Some(reason) = item.unsupported {
            list = list.child(
                col()
                    .w_full()
                    .gap(3.)
                    .padding(5.)
                    .child(title(label, 12., 550., MUTED))
                    .child(title(reason, 11., 460., GRAY).wrap()),
            );
            continue;
        }
        list = list.child(
            row()
                .w_full()
                .items_center()
                .gap(6.)
                .child(title(label, 12., 560., TEXT).grow(1.))
                .child(
                    chip(&key, "+ Add", false, move |s| {
                        let Some(live) = s.live.as_ref() else {
                            return;
                        };
                        let start = s.nle.timeline_position();
                        let max = u64::from(s.nle.edit.fps) * 3;
                        let duration = if s.nle.edit.duration() > start {
                            (s.nle.edit.duration() - start).min(max)
                        } else {
                            max
                        };
                        let ops = match set_overlays::operations(
                            &live.snapshot.project,
                            &s.nle.edit,
                            &item.set,
                            &item.cue,
                            start,
                            duration,
                        ) {
                            Ok(ops) => ops,
                            Err(e) => {
                                s.nle.status = e.to_string();
                                return;
                            }
                        };
                        let Some(Op::Title { value }) = ops.first() else {
                            return;
                        };
                        let id = value.id.clone();
                        s.nle.end_source();
                        let revision = s.nle.edit.revision;
                        s.nle.apply(ops);
                        if s.nle.edit.revision != revision {
                            titles::select(s, &id);
                            titles::show_inspector(s);
                        }
                    })
                    .help("Copy text at the playhead. The live cue stays unchanged."),
                ),
        );
    }
    (count > 0).then_some(list)
}

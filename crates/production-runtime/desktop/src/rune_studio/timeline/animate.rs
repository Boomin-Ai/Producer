//! Presets live on the same editable transforms and styles the Assistant sees.
//! A preset edit never replaces the user's manual keyframes, grading or audio.
use super::*;
use producer_production_contract::editorial::{Animation, Motion};

fn slot(a: &mut Animation, tab: usize) -> &mut Option<Motion> {
    match tab {
        0 => &mut a.enter,
        1 => &mut a.exit,
        _ => &mut a.repeat,
    }
}
fn change(mut op: Op, tab: usize, kind: &str, frames: u64) -> Op {
    let a = match &mut op {
        Op::Title { value } => &mut value.style.animation,
        Op::Transform { value, .. } => &mut value.animation,
        _ => unreachable!(),
    };
    *slot(a, tab) = (!kind.is_empty()).then(|| Motion {
        kind: kind.into(),
        frames,
    });
    op
}

fn description(id: &str) -> (&'static str, &'static str) {
    match id {
        "fade" => ("Fade", "◐"),
        "left" => ("Slide left", "←"),
        "right" => ("Slide right", "→"),
        "up" => ("Slide up", "↑"),
        "down" => ("Slide down", "↓"),
        "zoomIn" => ("Zoom in", "＋"),
        "zoomOut" => ("Zoom out", "−"),
        "pop" => ("Pop", "✦"),
        "spin" => ("Spin", "↻"),
        "flip" => ("Flip", "↔"),
        "swing" => ("Swing", "↷"),
        "squash" => ("Squash", "↕"),
        "drop" => ("Drop", "⇣"),
        "rise" => ("Rise", "⇡"),
        "pulse" => ("Pulse", "◎"),
        "float" => ("Float", "≈"),
        "breathe" => ("Breathe", "◯"),
        "blink" => ("Blink", "◒"),
        _ => ("None", "×"),
    }
}

// A hover only drives presentation properties on the cached tile. It never
// seeks, decodes, or applies an edit. Rune delivers leave on unmount as well.
pub(super) struct Preview {
    kind: &'static str,
    tab: usize,
    start: f64,
    seconds: f64,
    plan: crate::nle::MotionPlan,
    tile: Tile,
}

#[derive(Clone)]
struct Tile {
    size: [f32; 2],
    rect: rune::Live<[f32; 4]>,
    rotation: rune::Live<f32>,
    opacity: rune::Live<f32>,
}

impl Tile {
    fn new(size: [f32; 2]) -> Self {
        Self {
            size,
            rect: rune::Live::new([0., 0., size[0], size[1]]),
            rotation: rune::Live::new(0.),
            opacity: rune::Live::new(1.),
        }
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        let [w, h] = self.tile.size;
        self.tile.rect.set([0., 0., w, h]);
        self.tile.rotation.set(0.);
        self.tile.opacity.set(1.);
    }
}

impl Preview {
    // Sample the same curves as the renderer, at subframe precision so even
    // a very short preset is readable on hover. Only audition the chosen slot.
    const STEPS: u64 = 1000;

    fn new(kind: &'static str, tab: usize, seconds: f64, tile: Tile, start: f64) -> Self {
        let mut demo = Animation::default();
        *slot(&mut demo, tab) = Some(Motion {
            kind: kind.into(),
            frames: Self::STEPS,
        });
        let preview = Self {
            kind,
            tab,
            start,
            seconds: seconds.clamp(0.45, 2.5),
            plan: crate::nle::MotionPlan::new(&demo, Self::STEPS + 1),
            tile,
        };
        preview.update(start);
        preview
    }

    fn update(&self, now: f64) {
        let elapsed = (now - self.start).max(0.);
        let phase = if self.tab == 2 {
            elapsed % self.seconds
        } else {
            // Hold the settled image briefly, then replay without a pointer move.
            let t = (elapsed + if self.tab == 1 { 0.20 } else { 0. }) % (self.seconds + 0.42);
            if self.tab == 1 {
                (t - 0.26).max(0.)
            } else {
                t
            }
        };
        let frame = ((phase / self.seconds).min(1.) * Self::STEPS as f64) as u64;
        let p = &self.plan;
        let [w, h] = self.tile.size;
        let dw = w * p.width.value(frame) as f32;
        let dh = h * p.height.value(frame) as f32;
        self.tile.rect.set([
            w * p.x.value(frame) as f32 - dw * 0.5,
            h * p.y.value(frame) as f32 - dh * 0.5,
            w + dw,
            h + dh,
        ]);
        self.tile
            .rotation
            .set(p.angle.value(frame).to_radians() as f32);
        self.tile
            .opacity
            .set((1. + p.opacity.value(frame)).clamp(0., 1.) as f32);
    }
}

impl Ui {
    pub(in crate::rune_studio) fn tick_motion_preview(&self, tx: &mut Tx) {
        self.assets.tick_transition(tx);
        if let Some(preview) = &self.motion_preview {
            preview.update(tx.clock());
            tx.wake_after(Duration::from_millis(16));
        }
    }
}

pub(super) fn panel(s: &Studio, width: f32) -> El {
    let ui = &s.nle.ui;
    let tab = ui.animation_slot;
    let (op, mut animation, thumb, start, duration) = if let Some(t) = titles::selected(s) {
        let value = match &ui.changing {
            Some(Op::Title { value }) if value.id == t.id => value,
            _ => t,
        };
        (
            Op::Title {
                value: value.clone(),
            },
            value.style.animation.clone(),
            value.style.motion.as_ref().and_then(|scene| scene.composition.as_ref())
                .map(|_| library::motion::pixels(value, s.nle.edit.fps)),
            t.start,
            t.duration,
        )
    } else if let Some(c) = selected(s) {
        let value = match &ui.changing {
            Some(Op::Transform { id, value }) if *id == c.id => value,
            _ => &c.transform,
        };
        (
            Op::Transform {
                id: c.id.clone(),
                value: value.clone(),
            },
            value.animation.clone(),
            tracks::thumbnail(s, &c.asset, c.source_in + c.duration / 2),
            c.start,
            c.duration,
        )
    } else {
        return col();
    };
    let mut picker = row()
        .w_full()
        .gap(3.)
        .padding(2.)
        .radius(7.)
        .fill(color(CANVAS));
    for (idx, name) in ["In", "Out", "Loop"].into_iter().enumerate() {
        picker = picker.child(
            chip(&format!("motion-slot-{idx}"), name, tab == idx, move |s| {
                s.nle.ui.motion_preview = None;
                s.nle.ui.animation_slot = idx;
            })
            .w(0.)
            .grow(1.)
            .h(25.),
        );
    }
    let current = slot(&mut animation, tab).clone();
    let fps = u64::from(s.nle.edit.fps.max(1));
    let min = if tab == 2 { 3 } else { 1 };
    let default = if tab == 2 {
        fps.max(3)
    } else {
        (fps / 2).clamp(1, duration.saturating_sub(1).max(1))
    };
    let frames = current.as_ref().map_or(default, |m| m.frames);
    let choices = if tab == 2 {
        Animation::LOOPS.as_slice()
    } else {
        Animation::EDGES.as_slice()
    };
    let mut tiles = row().w_full().flex_wrap().gap(5.);
    // Account for both Inspector insets and the inter-tile gap.
    let available = (width - 18.).max(80.);
    let cols = ((available + 5.) / 64.).floor().clamp(1., 9.);
    let cell = ((available + 5.) / cols - 5.).floor().clamp(36., 106.);
    let height = (cell * 0.75).clamp(36., 66.);
    let mut content = col()
        .key("animation-presets")
        .gap(8.)
        .w_full()
        .child(picker);
    for &id in std::iter::once(&"").chain(choices.iter()) {
        let (name, mark) = description(id);
        let active = current.as_ref().map_or("", |m| m.kind.as_str()) == id;
        let next = change(op.clone(), tab, id, frames);
        let mut art = el()
            .size(cell, height)
            .radius(7.)
            .clip_rounded(7.)
            .center()
            .fill(color(SURFACE))
            .border(
                if active { 2. } else { 1. },
                color(if active { MINT } else { LINE }),
            );
        let size = [cell - 4., height - 4.];
        // Keep the same bindings during unrelated studio updates. Entering
        // or leaving a tile needs no view commit or layout pass.
        let tile = ui
            .motion_preview
            .as_ref()
            .filter(|p| p.kind == id && p.tab == tab)
            .map(|p| p.tile.clone())
            .unwrap_or_else(|| Tile::new(size));
        if !id.is_empty() {
            // The fixed viewport keeps slides and zooms inside the tile, and
            // keeps the pointer over the same control as the image moves.
            let viewport = el()
                .absolute(2., 2.)
                .size(size[0], size[1])
                .clip_rounded(5.);
            let mut picture = el().absolute(0., 0.).size(size[0], size[1]);
            picture = match thumb.as_ref().filter(|p| p.size().0 > 0) {
                Some(p) => picture.pixels_fit(p, SurfaceFit::Fill),
                None => picture
                    .gradient(color(0x435773), color(SURFACE))
                    .center()
                    .child(title("Aa", height * 0.46, 650., WHITE).group_opacity(0., 1.)),
            };
            picture = picture
                .key(format!("motion-demo-{id}"))
                .live_rect(&tile.rect)
                .live_rotation(&tile.rotation)
                .live_opacity(&tile.opacity);
            art = art.child(viewport.child(picture));
        }
        art = art.child(
            el().size(26., 26.)
                .radius(13.)
                .center()
                .group_opacity(1., if id.is_empty() { 1. } else { 0. })
                .fill(color(CANVAS).alpha(0.77))
                .child(title(mark, 17., 600., if active { MINT } else { TEXT })),
        );
        tiles = tiles.child(
            col()
                .key(format!(
                    "motion-{}",
                    if id.is_empty() { "none" } else { id }
                ))
                .role("button")
                .focusable(true)
                .label(name)
                .help(name)
                .w(cell)
                .items_center()
                .gap(3.)
                .radius(6.)
                .hover_fill(color(SURFACE))
                .hover_group_pointer()
                .hover_tracks_bounds()
                .on_hover_change(move |s: &mut Studio, on, tx| {
                    let hover = &mut s.nle.ui.motion_preview;
                    if on && !id.is_empty() {
                        *hover = Some(Preview::new(
                            id,
                            tab,
                            frames as f64 / fps as f64,
                            tile.clone(),
                            tx.clock(),
                        ));
                        tx.wake_after(Duration::ZERO);
                    } else if hover.as_ref().is_some_and(|p| p.kind == id && p.tab == tab) {
                        *hover = None;
                    }
                    tx.live_only();
                })
                .child(art)
                .child(title(name, 10., 550., if active { MINT } else { TEXT }).max_w(cell))
                .on_press(move |s: &mut Studio| {
                    if !active {
                        s.nle.apply(vec![next.clone()]);
                    }
                }),
        );
    }
    content = content.child(tiles);
    if let Some(m) = current {
        let len = if tab == 2 { "Period" } else { "Length" };
        let seconds = frames as f64 / fps as f64;
        let max = if tab == 2 {
            (fps * 10).clamp(frames, 3600)
        } else {
            duration.saturating_sub(1).clamp(frames, 3600)
        };
        content = content.child(inspector::slider(
            s,
            width,
            len,
            frames as f64,
            min as f64,
            max as f64,
            1.,
            default.min(max) as f64,
            format!("{seconds:.2}s"),
            move |v| change(op.clone(), tab, &m.kind, v.round() as u64),
        ));
        let (enter, exit) = animation.edge_frames(duration);
        let effective = match tab {
            0 => enter,
            1 => exit,
            _ => frames,
        };
        if effective != frames {
            content = content.child(
                title(
                    format!("Fitted to {effective} frames for this clip"),
                    10.,
                    500.,
                    MUTED,
                )
                .wrap(),
            );
        }
        let at = if tab == 1 {
            start + duration.saturating_sub(effective.max(1))
        } else {
            start
        };
        content = content.child(
            button("motion-cue", "Cue in Monitor", false, move |s| {
                if s.nle.source_preview() {
                    s.nle.end_source();
                }
                if !s.nle.private() {
                    s.nle.monitor(true);
                }
                s.nle.seek(at);
            })
            .help("Move the private playhead to the animation. Press Space to play."),
        );
    }
    content
}

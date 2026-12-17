//! Sweep the two cached source thumbnails at the selected cut. Moving the
//! pointer never seeks the Monitor or starts a decode on the playback path.
use super::*;
use producer_production_contract::editorial::{TransitionCurve, WipeDirection};
use rune::Live;

#[derive(Clone)]
struct Tile {
    size: [f32; 2],
    kind: &'static str,
    inspector: bool,
    direction: WipeDirection,
    curve: TransitionCurve,
    mask: Live<[f32; 4]>,
    image: Live<[f32; 4]>,
    alpha: Live<f32>,
    sharp: Live<f32>,
}

impl Tile {
    fn show(&self, progress: f32) {
        let t = if self.curve == TransitionCurve::Ease {
            progress * progress * (3. - 2. * progress)
        } else {
            progress
        };
        let [w, h] = self.size;
        let mut mask = [0., 0., w, h];
        let mut image = mask;
        let mut alpha = t;
        let mut sharp = 1.;
        match self.kind {
            "wipe" | "slide" => {
                let distance = 1. - t;
                let (dx, dy) = match self.direction {
                    WipeDirection::Right => (-w * distance, 0.),
                    WipeDirection::Left => (w * distance, 0.),
                    WipeDirection::Down => (0., -h * distance),
                    WipeDirection::Up => (0., h * distance),
                };
                if self.kind == "wipe" {
                    mask = [dx.max(0.), dy.max(0.), w - dx.abs(), h - dy.abs()];
                    image = [-mask[0], -mask[1], w, h];
                } else {
                    image = [dx, dy, w, h];
                }
                alpha = 1.;
            }
            "zoom" => {
                let z = 0.35 * (1. - t);
                image = [-0.5 * w * z, -0.5 * h * z, w * (1. + z), h * (1. + z)];
            }
            "blur" => sharp = t,
            _ => {}
        }
        self.mask.set(mask);
        self.image.set(image);
        self.alpha.set(alpha);
        self.sharp.set(sharp);
    }
}

pub(super) struct Preview {
    start: f64,
    seconds: f64,
    tile: Tile,
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.tile.show(0.42);
    }
}

impl State {
    pub(in crate::rune_studio::timeline) fn tick_transition(&self, tx: &mut Tx) {
        let Some(p) = self.transition_demo.as_ref() else {
            return;
        };
        let elapsed = (tx.clock() - p.start).max(0.) % (p.seconds + 0.48);
        p.tile
            .show(((elapsed - 0.24) / p.seconds).clamp(0., 1.) as f32);
        tx.wake_after(std::time::Duration::from_millis(33));
    }
}

fn posters(s: &Studio, c: &Clip) -> Option<[rune::Pixels; 2]> {
    let e = &s.nle.edit;
    let p = e
        .clips
        .iter()
        .find(|p| p.lane == c.lane && p.end() == c.start)?;
    let out = tracks::thumbnail(s, &p.asset, p.source_in + p.duration - 1)?;
    let into = tracks::thumbnail(s, &c.asset, c.source_in)?;
    (out.size().0 > 0 && into.size().0 > 0).then_some([out, into])
}

pub(super) fn tile(s: &Studio, name: &'static str, w: f32, h: f32, inspector: bool) -> Option<El> {
    let kind = Transition::kind_for(name)?;
    let c = selected(s)?;
    if c.lane <= 0 {
        return None;
    }
    let [out, into] = posters(s, c)?;
    let tr = c.transition.as_ref();
    let direction = tr.map(|t| t.direction).unwrap_or_default();
    let curve = tr.map(|t| t.curve).unwrap_or_default();
    let size = [w, h];
    let tile = s
        .nle
        .ui
        .assets
        .transition_demo
        .as_ref()
        .map(|p| &p.tile)
        .filter(|t| {
            t.inspector == inspector
                && t.kind == kind
                && t.size == size
                && t.direction == direction
                && t.curve == curve
        })
        .cloned()
        .unwrap_or_else(|| {
            let tile = Tile {
                size,
                kind,
                inspector,
                direction,
                curve,
                mask: Live::new([0., 0., w, h]),
                image: Live::new([0., 0., w, h]),
                alpha: Live::new(1.),
                sharp: Live::new(1.),
            };
            tile.show(0.42);
            tile
        });
    let seconds = tr
        .map_or(0.9, |t| t.frames as f64 / s.nle.edit.fps as f64)
        .clamp(0.55, 2.);
    let backdrop = el().absolute(0., 0.).size(w, h);
    let backdrop = match kind {
        "dip" => backdrop.fill(Color::BLACK),
        "flash" => backdrop.fill(Color::WHITE),
        _ => backdrop.pixels_fit(&out, SurfaceFit::Fill),
    };
    let mut incoming = el()
        .absolute(0., 0.)
        .size(w, h)
        .live_rect(&tile.mask)
        .clip_rounded(0.)
        .live_opacity(&tile.alpha);
    if kind == "blur" {
        incoming = incoming.child(
            el().absolute(0., 0.)
                .size(w, h)
                .pixels_fit(&into, SurfaceFit::Fill)
                .blur(2.),
        );
    }
    let face = el()
        .absolute(0., 0.)
        .size(w, h)
        .live_rect(&tile.image)
        .pixels_fit(&into, SurfaceFit::Fill)
        .live_opacity(&tile.sharp);
    Some(
        el().size(w, h)
            .clip_rounded(4.)
            .hover_tracks_bounds()
            .on_hover_change(move |s: &mut Studio, on, tx| {
                let preview = &mut s.nle.ui.assets.transition_demo;
                if on {
                    *preview = Some(Preview {
                        start: tx.clock(),
                        seconds,
                        tile: tile.clone(),
                    });
                    tx.wake_after(std::time::Duration::ZERO);
                } else if preview
                    .as_ref()
                    .is_some_and(|p| p.tile.kind == kind && p.tile.inspector == inspector)
                {
                    *preview = None;
                }
                tx.live_only();
            })
            .child(backdrop)
            .child(incoming.child(face)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hovered_cut_keeps_wipes_stationary_and_uses_the_selected_curve() {
        let mut tile = Tile {
            size: [100., 60.],
            kind: "wipe",
            inspector: true,
            direction: WipeDirection::Left,
            curve: TransitionCurve::Linear,
            mask: Live::new([0.; 4]),
            image: Live::new([0.; 4]),
            alpha: Live::new(1.),
            sharp: Live::new(1.),
        };
        tile.show(0.25);
        assert_eq!(tile.mask.get(), [75., 0., 25., 60.]);
        assert_eq!(tile.image.get(), [-75., 0., 100., 60.]);
        tile.kind = "slide";
        tile.direction = WipeDirection::Down;
        tile.show(0.25);
        assert_eq!(tile.image.get(), [0., -45., 100., 60.]);
        tile.kind = "dissolve";
        tile.curve = TransitionCurve::Ease;
        tile.show(0.25);
        assert_eq!(tile.alpha.get(), 0.15625);
        tile.show(1.);
        assert_eq!(tile.alpha.get(), 1.);
    }
}

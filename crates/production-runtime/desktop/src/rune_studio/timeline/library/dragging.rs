use super::*;
use producer_production_contract::editorial::Effect;

pub(super) struct Held {
    id: String,
    preset: bool,
    project: String,
    timeline: String,
    revision: u64,
    point: Option<[f32; 2]>,
    feedback: Result<String, String>,
}

pub(in crate::rune_studio::timeline) fn cursor(s: &Studio, id: &str) -> Cursor {
    match s
        .nle
        .ui
        .assets
        .drag
        .as_ref()
        .filter(|d| d.id == id && d.point.is_some())
    {
        Some(d) if d.feedback.is_err() => Cursor::NotAllowed,
        Some(_) => Cursor::Grabbing,
        None => Cursor::Grab,
    }
}

pub(in crate::rune_studio) fn cancel_asset_drag(s: &mut Studio) -> bool {
    let u = &mut s.nle.ui;
    if u.assets.drag.take().is_none() {
        return false;
    }
    u.drop_hint = None;
    u.gesture = None;
    true
}

pub(in crate::rune_studio::timeline) fn is_drag_current(s: &Studio, id: &str) -> bool {
    let n = &s.nle;
    n.reviewed().is_none()
        && n.ui.assets.drag.as_ref().is_some_and(|d| {
            d.id == id
                && d.revision == n.edit.revision
                && d.timeline == n.timeline_id()
                && d.project == n.project_id()
        })
}

pub(in crate::rune_studio::timeline) fn start_drag(
    s: &mut Studio,
    id: &str,
    preset: bool,
    d: &rune::Drag,
) -> bool {
    if d.cancelled() || s.nle.reviewed().is_some() {
        cancel_asset_drag(s);
        return false;
    }
    if d.phase == Phase::Down {
        let n = &mut s.nle;
        n.ui.assets.drag = Some(Held {
            id: id.to_owned(),
            preset,
            project: n.project_id().to_owned(),
            timeline: n.timeline_id().to_owned(),
            revision: n.edit.revision,
            point: None,
            feedback: Err("Drop on Timeline".into()),
        });
        return false;
    }
    if !is_drag_current(s, id) {
        cancel_asset_drag(s);
        return false;
    }
    let held = s.nle.ui.assets.drag.as_mut().unwrap();
    if held.point.is_none() && d.dx.abs() < 4. && d.dy.abs() < 4. {
        if d.phase == Phase::Up {
            cancel_asset_drag(s);
        }
        return false;
    }
    held.point = Some(d.window_point());
    held.feedback = Err("Drop on Timeline".into());
    s.nle.ui.drop_hint = None;
    s.nle.ui.gesture = None;
    true
}

pub(in crate::rune_studio::timeline) fn drop_status(
    s: &mut Studio,
    feedback: Result<String, String>,
) {
    if let Some(d) = &mut s.nle.ui.assets.drag {
        d.feedback = feedback;
    }
}

pub(in crate::rune_studio) fn asset_overlay(s: &Studio, w: f32, h: f32) -> Option<El> {
    if s.nle.reviewed().is_some() {
        return None;
    }
    let Some(d) = &s.nle.ui.assets.drag else {
        return menus::overlay(s, h);
    };
    let [x, y] = d.point?;
    if !is_drag_current(s, &d.id) {
        return None;
    }
    let width = 198f32.min(w);
    let height = 54.;
    let left = if x + width + 17. < w {
        x + 13.
    } else {
        (x - width - 13.).max(0.)
    };
    let top = if y + height + 17. < h {
        y + 13.
    } else {
        (y - height - 13.).max(0.)
    };
    let (hint, ink, symbol) = match &d.feedback {
        Ok(ok) => (ok, MINT, "+"),
        Err(err) => (err, 0xffb496, "⊘"),
    };
    let composition = d.preset.then(|| motion::resolve(s, &d.id)).flatten();
    let (name, thumb) = if let Some(t) = &composition {
        (t.text.as_str(), motion::thumbnail(t, s.nle.edit.fps, 53., 35.))
    } else if d.preset {
        let name = GROUPS
            .iter()
            .flat_map(|(_, names)| names.iter().copied())
            .find(|name| *name == d.id)?;
        (name, preview::swatch(name, 53., 35., 8, false))
    } else {
        let a = s.nle.edit.assets.get(&d.id)?;
        (a.name.as_str(), media::image(s, a, 53., 35., false, None))
    };
    Some(
        row()
            .key("asset-carry")
            .instant_changes()
            .absolute(left, top)
            .size(width, height)
            .items_center()
            .gap(6.)
            .padding(6.)
            .radius(8.)
            .fill(color(PANEL).alpha(0.97))
            .border(1., color(ink).alpha(0.72))
            .child(thumb)
            .child(
                col()
                    .w(0.)
                    .grow(1.)
                    .gap(3.)
                    .child(title(name, 11., 600., WHITE))
                    .child(title(format!("{symbol}  {hint}"), 10., 550., ink)),
            ),
    )
}

pub(in crate::rune_studio::timeline) enum Destination {
    Clip(String),
    Adjustment(String),
    Graphic,
}

pub(in crate::rune_studio::timeline) fn preset_target(
    edit: &Edit,
    name: &str,
    lane: i32,
    at: u64,
    tolerance: u64,
    overlay: Option<&Title>,
) -> Result<(Destination, u64, u64), &'static str> {
    if lane != 0 && edit.lane(lane).locked {
        return Err("Track locked");
    }
    if Effect::preset(name).is_some() {
        if lane == 0 {
            let a = overlay
                .filter(|t| t.kind == "adjustment")
                .ok_or("Drop on an adjustment")?;
            if a.style.effects.len() >= 8 {
                return Err("Effect limit reached");
            }
            return Ok((Destination::Adjustment(a.id.clone()), a.start, a.end()));
        }
        let c = edit
            .clips
            .iter()
            .find(|c| {
                c.lane == lane && lane > 0 && c.start <= at && at < c.end()
                    && edit.assets.get(&c.asset).is_some_and(|a| a.video)
            })
            .ok_or("Drop on video")?;
        if c.transform.effects.len() >= 8 {
            return Err("Effect limit reached");
        }
        return Ok((Destination::Clip(c.id.clone()), c.start, c.end()));
    }
    if Transition::kind_for(name).is_some() {
        let c = inspector::nearest_cut(edit, lane, at, tolerance).ok_or("Drop between clips")?;
        let (start, end) = inspector::cut_range(edit, c, name).ok_or("Trim at the cut first")?;
        return Ok((Destination::Clip(c.id.clone()), start, end));
    }
    if edit.audio_lane(lane) {
        return Err("Use a video lane");
    }
    Ok((Destination::Graphic, at, at + titles::preset_duration(edit, name, at)))
}

pub(in crate::rune_studio::timeline) fn target_preset(
    s: &mut Studio,
    name: &str,
    at: u64,
    dest: Destination,
) {
    s.nle.end_source();
    s.nle.ui.title = None;
    s.nle.ui.transition = None;
    s.nle.ui.transcript_page = 0;
    match dest {
        Destination::Clip(id) => s.nle.selected = Some(id),
        Destination::Adjustment(id) => titles::select_here(s, &id),
        Destination::Graphic => s.nle.selected = None,
    }
    apply(s, name, at);
}

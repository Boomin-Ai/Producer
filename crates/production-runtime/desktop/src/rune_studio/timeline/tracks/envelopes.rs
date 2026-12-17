//! The rail is a view of source-frame keys. It follows trims and does not
//! allocate an extra track or create a second set of animation data.
use super::*;
use producer_production_contract::editorial::{put_key, Keyframe};

pub(super) fn toggle_gain(s: &mut Studio, id: &str, at: u64) {
    if s.nle.reviewed().is_some() {
        return;
    }
    let Some(c) = s.nle.edit.clips.iter().find(|c| c.id == id) else {
        return;
    };
    if s.nle.edit.lane(c.lane).locked {
        return;
    }
    let frame = at.clamp(c.start, c.end() - 1);
    let source = c.source_in + frame - c.start;
    let mut value = c.transform.clone();
    if let Some(i) = value
        .keys
        .iter()
        .position(|k| k.property == "gainDb" && k.at == source)
    {
        value.keys.remove(i);
    } else {
        if value.keys.len() >= 64 {
            s.nle.status = "Maximum of 64 keys per clip.".into();
            return;
        }
        put_key(&mut value.keys, "gainDb", source, c.gain_at(frame));
    }
    groups::clear(s);
    s.nle.end_source();
    s.nle.ui.transition = None;
    s.nle.ui.title = None;
    s.nle.ui.inspect_audio = true;
    s.nle.selected = Some(id.to_owned());
    s.nle.apply(vec![Op::Transform {
        id: id.to_owned(),
        value,
    }]);
    s.nle.seek(frame);
}

fn limits(keys: &[Keyframe], key: &Keyframe, source: u64, duration: u64) -> (u64, u64) {
    let mut first = source;
    let mut last = source + duration - 1;
    for other in keys.iter().filter(|k| k.property == key.property) {
        if other.at < key.at {
            first = first.max(other.at + 1);
        } else if other.at > key.at {
            last = last.min(other.at - 1);
        }
    }
    (first, last)
}

fn move_key(s: &mut Studio, id: &str, index: usize, d: &rune::Drag, view: View, wave_h: f32) {
    let n = &mut s.nle;
    if d.phase == Phase::Down {
        n.ui.revision = Some(n.edit.revision);
        return;
    }
    if d.cancelled() || n.reviewed().is_some() || n.ui.revision != Some(n.edit.revision) {
        n.ui.changing = None;
        n.ui.revision = None;
        n.preview(None);
        return;
    }
    let Some(c) = n.edit.clips.iter().find(|c| c.id == id) else {
        return;
    };
    let mut value = c.transform.clone();
    let Some(key) = value.keys.get(index) else {
        return;
    };
    let gain = key.property == "gainDb";
    let (first, last) = limits(&value.keys, key, c.source_in, c.duration);
    let source = key.at;
    let delta = view.delta(d.dx).round() as i64;
    let dest = source.saturating_add_signed(delta).clamp(first, last);
    let frame = c.start + dest - c.source_in;
    let click = d.dx.abs() < 2. && d.dy.abs() < 2.;
    if click && d.phase == Phase::Up && (d.clicks >= 2 || d.data == -2.) {
        value.keys.remove(index);
    } else {
        let k = &mut value.keys[index];
        k.at = dest;
        if gain && !click && d.dy.abs() >= 1. {
            k.value = level_db(wave_h, level_y(wave_h, k.value) + d.dy);
        }
    }
    if d.phase == Phase::Up && !d.cancelled() && value == c.transform {
        n.ui.changing = None;
        n.ui.revision = None;
        n.preview(None);
        n.seek(frame);
        return;
    }
    if d.phase == Phase::Up {
        value.keys.sort_by_key(|k| k.at);
    }
    let op = Op::Transform {
        id: id.to_owned(),
        value,
    };
    let revision = n.edit.revision;
    inspector::adjust(s, d, revision, op);
}

// Keep node identities stable while the provisional key moves across
// other properties. Derive every drag from the committed key instead.
pub(super) fn paint(
    s: &Studio,
    c: &Clip,
    view: View,
    x: f32,
    width: f32,
    picture_h: f32,
    wave_h: f32,
    audio: bool,
    selected: bool,
    mut tile: El,
) -> El {
    if !selected || width < 32. || s.nle.ui.gesture.is_some() || groups::multiple(s) {
        return tile;
    }
    let n = &s.nle;
    if c.transform.keys.is_empty() {
        return tile;
    }
    let lane = n.ui.key_lane.as_deref();
    let prop = lane
        .filter(|&v| v != "gainDb" && !audio && picture_h >= 24.)
        .filter(|v| c.transform.keys.iter().any(|k| k.property == *v));
    let rail_y = picture_h - 8.;
    if let Some(property) = prop {
        let id = c.id.clone();
        let property = property.to_string();
        tile = tile.child(
            el().absolute(5., rail_y - 6.)
                .size(width - 10., 12.)
                .key(format!("key-rail-{id}"))
                .fill(color(PANEL).alpha(0.84))
                .radius(3.)
                .help(format!("{property} · Click to add a key"))
                .child(
                    el().absolute(0., 5.5)
                        .size(width - 10., 1.)
                        .fill(color(MINT).alpha(0.42)),
                )
                .on_drag(move |s: &mut Studio, d, _| {
                    if d.phase != Phase::Up || d.cancelled() {
                        return;
                    }
                    let n = &mut s.nle;
                    let Some(c) = n.edit.clips.iter().find(|c| c.id == id) else {
                        return;
                    };
                    let position = view.frame(x + 5. + d.x).clamp(c.start, c.end() - 1);
                    let at = c.source_in + position - c.start;
                    let mut value = c.transform.clone();
                    if value.keys.len() >= 64 {
                        n.status = "Maximum of 64 keys per clip.".into();
                        return;
                    }
                    let v = value.sample(&property, at);
                    put_key(&mut value.keys, &property, at, v);
                    n.apply(vec![Op::Transform {
                        id: id.clone(),
                        value,
                    }]);
                    n.seek(position);
                }),
        );
    }
    for (i, key) in c.transform.keys.iter().enumerate() {
        let gain = key.property == "gainDb" && wave_h >= 10.;
        if !gain && prop != Some(key.property.as_str()) {
            continue;
        }
        if !(c.source_in..c.source_in + c.duration).contains(&key.at) {
            continue;
        }
        let at = c.start + key.at - c.source_in;
        let px = view.x(at) - x;
        if px < -1. || px > width + 1. {
            continue;
        }
        let py = if gain {
            picture_h + level_y(wave_h, key.value)
        } else {
            rail_y
        };
        let id = c.id.clone();
        let hint = if gain {
            format!("{:+.1} dB · Drag to set time and level", key.value)
        } else {
            format!("{} · Drag to retime", key.property)
        };
        tile = tile.child(
            el().absolute(px.clamp(6., width - 6.) - 5., py - 5.)
                .key(format!("envelope-{id}-{i}-{audio}"))
                .size(10., 10.)
                .radius(5.)
                .center()
                .fill(color(if n.position == at { WHITE } else { MINT }))
                .border(1., color(CANVAS))
                .hover_fill(color(WHITE))
                .cursor(if gain { Cursor::Grab } else { Cursor::ResizeEw })
                .help(format!("{hint} · Click to seek · Double-click to remove"))
                .on_drag(move |s: &mut Studio, d, tx| {
                    if d.phase == Phase::Down {
                        tx.focus("sequence", false);
                        if gain && tx.mods().alt {
                            d.data = -2.;
                        }
                    }
                    move_key(s, &id, i, d, view, wave_h);
                }),
        );
    }
    tile
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retime_does_not_cross_neighbours_or_trim_edges() {
        let mut keys = vec![];
        for at in [4, 15, 20] {
            put_key(&mut keys, "x", at, 0.5);
        }
        put_key(&mut keys, "y", 17, 0.5);
        assert_eq!(limits(&keys, &keys[1], 10, 20), (10, 19));
        assert_eq!(limits(&keys, &keys[1], 0, 18), (5, 17));
    }
}

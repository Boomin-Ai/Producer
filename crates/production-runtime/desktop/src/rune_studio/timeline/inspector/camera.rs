//! A camera view is edited at one shot key, with independent portrait shots
//! when the author provided them. Screen inputs stay linked to project media.
use super::*;
use producer_production_contract::geometry::{GeometryScene, ShotKey};

fn path_mut(t: &mut Title, portrait: bool) -> &mut Vec<ShotKey> {
    let world = t.style.motion.as_mut().unwrap().world.as_mut().unwrap();
    if portrait {
        world.portrait_camera.as_mut().unwrap()
    } else {
        &mut world.camera
    }
}

// Match evaluateShot in native/geometry.inc, including time-weighted tangents.
// Inserting a key at the playhead should keep the current shot in the monitor.
fn pose(path: &[ShotKey], seconds: f32) -> ShotKey {
    let i = path
        .partition_point(|k| k.seconds < seconds)
        .clamp(1, path.len() - 1);
    let (a, b) = (&path[i - 1], &path[i]);
    let (prev, next) = (
        &path[i.saturating_sub(2)],
        &path[(i + 1).min(path.len() - 1)],
    );
    let dt = b.seconds - a.seconds;
    let u = ((seconds - a.seconds) / dt).clamp(0., 1.);
    let f = u * u * (3. - 2. * u);
    let h1 = u * (1. - u) * (1. - u) * dt / (b.seconds - prev.seconds);
    let h2 = u * u * (u - 1.) * dt / (next.seconds - a.seconds);
    let value = |field: fn(&ShotKey) -> [f32; 3]| {
        std::array::from_fn(|index| {
            let (p, x, y, q) = (
                field(prev)[index],
                field(a)[index],
                field(b)[index],
                field(next)[index],
            );
            x + (y - x) * f + h1 * (y - p) + h2 * (q - x)
        })
    };
    ShotKey {
        seconds,
        eye: value(|k| k.eye),
        target: value(|k| k.target),
        fov: a.fov + (b.fov - a.fov) * f,
    }
}

fn screen_input(s: &Studio, slot: usize, id: &str) -> El {
    let n = &s.nle;
    let open = n.ui.title.as_ref().unwrap().motion.screen == Some(slot);
    let selected = n.edit.assets.get(id).map_or("Offline", |a| a.name.as_str());
    let mut body = col().w_full().gap(4.).child(
        row()
            .w_full()
            .items_center()
            .gap(5.)
            .child(title(format!("Screen {}", slot + 1), 11., 550., TEXT))
            .child(
                chip(
                    &format!("screen-{slot}"),
                    &format!("{}  ▾", selected.chars().take(20).collect::<String>()),
                    open,
                    move |s| {
                        if let Some(u) = s.nle.ui.title.as_mut() {
                            u.motion.screen = (!open).then_some(slot);
                        }
                    },
                )
                .grow(1.)
                .help(selected.to_owned()),
            ),
    );
    if open {
        let mut list = col()
            .key(format!("screen-choices-{slot}"))
            .w_full()
            .h(116.)
            .gap(3.)
            .scroll(Default::default());
        for asset in n.edit.assets.values().filter(|a| a.video) {
            let asset_id = asset.id.clone();
            list = list.child(
                chip(
                    &format!("screen-{slot}-{}", asset.id),
                    &asset.name,
                    id == asset.id,
                    move |s| {
                        if let Some(u) = s.nle.ui.title.as_mut() {
                            u.motion.screen = None;
                        }
                        let Some(mut next) = titles::selected(s).cloned() else {
                            return;
                        };
                        let Some(input) = next
                            .style
                            .motion
                            .as_mut()
                            .and_then(|m| m.inputs.get_mut(slot))
                        else {
                            return;
                        };
                        if *input != asset_id {
                            input.clone_from(&asset_id);
                            s.nle.apply(vec![Op::Title { value: next }]);
                        }
                    },
                )
                .w_full()
                .help(asset.name.clone()),
            );
        }
        body = body.child(list);
    }
    body
}

pub(super) fn panel(s: &Studio, t: &Title, world: &GeometryScene, width: f32) -> El {
    let n = &s.nle;
    let state = n.ui.title.as_ref().unwrap();
    let scene = t.style.motion.as_ref().unwrap();
    let mut body = col().w_full().gap(4.);
    let portrait = state.portrait && world.portrait_camera.is_some();
    if world.portrait_camera.is_some() {
        let mut views = tabs();
        for (vertical, text) in [(false, "Landscape"), (true, "Portrait")] {
            views = views.child(tab(
                &format!("camera-view-{text}"),
                text,
                portrait == vertical,
                move |s| {
                    if let Some(ui) = s.nle.ui.title.as_mut() {
                        ui.portrait = vertical;
                        ui.motion.shot = None;
                    }
                },
            ));
        }
        body = body.child(views);
    }
    let path = if portrait {
        world.portrait_camera.as_ref().unwrap()
    } else {
        &world.camera
    };
    let fps = n.edit.fps as f32;
    let frame = n.position.saturating_sub(t.start).min(t.duration - 1);
    let second = (frame as i64 + scene.offset) as f32 / fps;
    let nearest = path
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            (a.seconds - second)
                .abs()
                .total_cmp(&(b.seconds - second).abs())
        })
        .unwrap()
        .0;
    let i = state
        .motion
        .shot
        .filter(|(pos, index)| *pos == n.position && *index < path.len())
        .map_or(nearest, |(_, index)| index);
    let key = &path[i];
    let mut keys = row()
        .key("camera-keys")
        .w_full()
        .gap(3.)
        .scroll_x()
        .scroll_edge_fade(6.);
    for (index, k) in path.iter().enumerate() {
        let local = ((k.seconds * fps).round() as i64 - scene.offset).max(0) as u64;
        let at = t.start + local.min(t.duration - 1);
        let mut button = chip(
            &format!("camera-shot-{index}"),
            &format!("{}   {:.2}s", index + 1, k.seconds),
            i == index,
            move |s| {
                s.nle.seek(at);
                if let Some(ui) = s.nle.ui.title.as_mut() {
                    ui.motion.shot = Some((at, index));
                }
            },
        )
        .help(format!("Go to shot key {}", index + 1));
        if i == index && state.motion.revealed_key != Some(index) {
            button = button.on_layout_tx(move |s: &mut Studio, _, tx| {
                if let Some(state) = s.nle.ui.title.as_mut() {
                    state.motion.revealed_key = Some(index);
                    tx.scroll_into_view_in("camera-keys", format!("camera-shot-{index}"));
                }
            });
        }
        keys = keys.child(button);
    }
    let can_add = path.len() < 32
        && (0.0..=600.).contains(&second)
        && (t.start..t.start + t.duration).contains(&n.position)
        && (path[nearest].seconds - second).abs() >= 0.01;
    let mut insert = t.clone();
    if can_add {
        let j = path.partition_point(|k| k.seconds < second);
        path_mut(&mut insert, portrait).insert(j, pose(path, second));
    }
    let mut remove = t.clone();
    path_mut(&mut remove, portrait).remove(i);
    let apply = |next: Title| {
        move |s: &mut Studio| {
            if let Some(ui) = s.nle.ui.title.as_mut() {
                ui.motion.shot = None;
            }
            s.nle.apply(vec![Op::Title {
                value: next.clone(),
            }]);
        }
    };
    body = body.child(keys).child(
        row()
            .w_full()
            .gap(4.)
            .items_center()
            .child(title(format!("Key {} / {}", i + 1, path.len()), 11., 600., MINT).grow(1.))
            .child(
                chip("camera-key-add", "+ Key", false, apply(insert))
                    .disabled(!can_add)
                    .help("Insert the current camera pose at the playhead"),
            )
            .child(
                chip("camera-key-remove", "Remove", false, apply(remove))
                    .disabled(i == 0 || path.len() <= 2)
                    .help("Remove this camera key"),
            ),
    );
    // Scale travel to the shot's working dimensions. Keep the same bounds
    // over an entire gesture even while the preview is changing.
    let authored = titles::selected(s)
        .and_then(|t| t.style.motion.as_ref()?.world.as_ref())
        .unwrap_or(world);
    let saved_path = if portrait {
        authored
            .portrait_camera
            .as_deref()
            .unwrap_or(&authored.camera)
    } else {
        &authored.camera
    };
    let radius = saved_path
        .iter()
        .flat_map(|k| k.eye.iter().chain(&k.target))
        .fold(2f32, |m, v| m.max(v.abs()));
    let range = (radius * 1.45).min(1000.) as f64;
    for (idx, label) in [
        "Eye X",
        "Eye Y",
        "Eye Z",
        "Target X",
        "Target Y",
        "Target Z",
        "Field of view",
    ]
    .into_iter()
    .enumerate()
    {
        let v = match idx {
            0..=2 => key.eye[idx],
            3..=5 => key.target[idx - 3],
            _ => key.fov,
        } as f64;
        let (min, max, step, reset, display) = if idx == 6 {
            (12., 110., 0.1, 45., format!("{v:.1}°"))
        } else {
            (
                -range,
                range,
                0.01,
                if idx == 2 { 3f64.min(range) } else { 0. },
                format!("{v:.2}"),
            )
        };
        let base = t.clone();
        body = body.child(slider(
            s,
            width,
            label,
            v,
            min,
            max,
            step,
            reset,
            display,
            move |value| {
                let mut next = base.clone();
                let k = &mut path_mut(&mut next, portrait)[i];
                match idx {
                    0..=2 => k.eye[idx] = value as f32,
                    3..=5 => k.target[idx - 3] = value as f32,
                    _ => k.fov = value as f32,
                }
                Op::Title { value: next }
            },
        ));
    }
    if !scene.inputs.is_empty() {
        body = body
            .child(el().w_full().h(1.).fill(color(LINE)))
            .child(title("Screens", 11., 650., GRAY));
        for (slot, input) in scene.inputs.iter().enumerate() {
            body = body.child(screen_input(s, slot, input));
        }
    }
    body
}

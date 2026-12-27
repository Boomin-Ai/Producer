//! Declarative Motion starters and reusable compositions from all timelines
//! in the open project. Every insertion takes an independent editable copy.
use super::*;
use producer_production_contract::editorial::{put_key, Composition, MotionLayer, MotionScene};
use producer_production_contract::{
    geometry::{GeometryScene, Mesh},
    GraphPass, Set,
};
use std::{cell::RefCell, collections::VecDeque, sync::mpsc};

const STARTERS: &[&str] = &["Pressure", "Stardust", "Solar tide", "Light Wheel", "Evolution"];

// A Set can contain independent scenes for different layouts. Prefer the
// mounted landscape view, then fall back to the first reusable geometry.
fn set_geometry<'a>(set: &'a Set, layout: Option<&str>) -> Option<&'a GeometryScene> {
    let current = layout
        .and_then(|id| set.output_graphs.get(id))
        .and_then(|id| set.graphs.get(id));
    current
        .into_iter()
        .chain(set.graphs.values())
        .flat_map(|g| &g.passes)
        .find_map(|pass| match pass {
            GraphPass::Geometry { scene, .. }
                if scene.objects.iter().any(|o| procedural(&o.mesh)) =>
            {
                Some(scene)
            }
            _ => None,
        })
}

fn procedural(mesh: &Mesh) -> bool {
    matches!(mesh, Mesh::Sphere | Mesh::Disc | Mesh::Torus | Mesh::Panel)
}

fn copy_world(scene: &GeometryScene, name: &str, fps: u32, video: Option<&str>) -> Option<Title> {
    let mut world = scene.clone();
    // Do not retain room paths, texture digests, live inputs or mesh files.
    world.environment = None;
    world.objects.retain(|o| procedural(&o.mesh));
    // Preserve separate bindings for two screens, even if the editor starts
    // them on the same clip. Ignore any input that only fed a removed mesh.
    let slots = (0..=1)
        .filter(|slot| world.objects.iter().any(|o| o.input == Some(*slot)))
        .collect::<Vec<_>>();
    let inputs = video
        .map(|id| vec![id.to_owned(); slots.len()])
        .unwrap_or_default();
    for o in &mut world.objects {
        o.input = o
            .input
            .filter(|_| video.is_some())
            .and_then(|i| slots.iter().position(|v| *v == i))
            .map(|i| i as u8);
    }
    if !world.valid(inputs.len()) {
        return None;
    }
    let mut title = starter("Stardust", fps)?;
    title.text = format!("{} · 3D", name.replace('-', " "));
    let last = world
        .camera
        .iter()
        .chain(world.portrait_camera.iter().flatten())
        .map(|k| k.seconds)
        .fold(0., f32::max);
    title.duration = title.duration.max((last * fps as f32).ceil() as u64 + 1);
    let motion = title.style.motion.as_mut()?;
    motion.composition.as_mut()?.layers.truncate(1);
    motion.inputs = inputs;
    motion.world = Some(world);
    Some(title)
}

fn current_set(s: &Studio) -> Option<(&str, &GeometryScene)> {
    let p = &s.live.as_ref()?.snapshot.project;
    let id = p.mounted_set.as_deref()?;
    let set = p.production.sets.get(id)?;
    let layout = p
        .mounted_layout
        .as_ref()
        .map(|pair| pair.landscape.as_str());
    Some((id, set_geometry(set, layout)?))
}

fn import_set(s: &mut Studio) {
    let Some((id, scene)) = current_set(s) else {
        return;
    };
    let asset = selected(s)
        .and_then(|c| s.nle.edit.assets.get(&c.asset))
        .filter(|a| a.video)
        .map(|a| a.id.as_str());
    let Some(t) = copy_world(scene, id, s.nle.edit.fps, asset) else {
        return;
    };
    let start = s.nle.timeline_position();
    s.nle.end_source();
    titles::place_composition(s, t, start);
}

// Author the hits as ordinary editable keys. Nothing depends on a playing
// audio file, so scrubbing, private previews and a live Take see the same pose.
fn pressure(fps: u32) -> Vec<MotionLayer> {
    use crate::rune_studio::timeline::inspector::creative::composition::new_layer;
    let mut layers = vec![MotionLayer {
        color: "#020207".into(),
        accent: "#0C040F".into(),
        ..new_layer("fill")
    }];
    let duration = u64::from(fps) * 4;
    for kind in ["speaker", "embers", "filaments"] {
        let mut layer = new_layer(kind);
        for hit in [0_u64, 800, 1200, 2000, 2400, 3200] {
            for (ms, drive) in [(hit, 1.), (hit + 90, 0.55), (hit + 300, 0.05)] {
                let frame = (ms * u64::from(fps) + 500) / 1000;
                let at = frame.min(duration.saturating_sub(1));
                if ms == hit && at > 0 {
                    put_key(&mut layer.keys, "detail", at - 1, 0.05);
                }
                put_key(&mut layer.keys, "detail", at, drive);
            }
        }
        layers.push(layer);
    }
    layers
}

fn starter(name: &str, fps: u32) -> Option<Title> {
    let layer = |kind: &str, color: &str, accent: &str| MotionLayer {
        id: kind.into(),
        kind: kind.into(),
        color: color.into(),
        accent: accent.into(),
        ..Default::default()
    };
    let layers = match name {
        "Light Wheel" | "Evolution" => MotionLayer::WHEEL_KINDS.into_iter()
            .map(|kind| if name == "Evolution" && kind == "lightWheel" { "evolution" } else { kind })
            .chain(["flight","clock"])
            .map(crate::rune_studio::timeline::inspector::creative::composition::new_layer)
            .collect(),
        "Pressure" => pressure(fps),
        "Stardust" => vec![
            MotionLayer {
                speed: 0.08,
                detail: 0.7,
                ..layer("sky", "#62ACF5", "#E07C52")
            },
            MotionLayer {
                size: 0.61,
                width: 0.44,
                angle: -18.,
                detail: 0.44,
                speed: 0.07,
                ..layer("particle", "#F8A562", "#89DEFF")
            },
            MotionLayer {
                x: 0.4,
                y: 0.52,
                size: 0.022,
                width: 0.6,
                ..layer("flare", "#7FC6FF", "#FFFFFF")
            },
        ],
        "Solar tide" => vec![
            MotionLayer {
                size: 0.72,
                ..layer("fill", "#63ABA9", "#FFF2BB")
            },
            MotionLayer {
                size: 0.22,
                y: 0.39,
                width: 1.,
                ..layer("disc", "#F85837", "#FFD692")
            },
            MotionLayer {
                size: 0.82,
                width: 0.39,
                detail: 0.94,
                y: 0.58,
                speed: 0.32,
                ..layer("waves", "#0C355B", "#FFD38A")
            },
        ],
        _ => return None,
    };
    let mut t = Title {
        kind: "title".into(),
        text: name.into(),
        duration: u64::from(fps) * if matches!(name, "Light Wheel" | "Evolution") {19} else {4},
        x: 0.5,
        y: 0.5,
        size: 0.1,
        background: false,
        ..Default::default()
    };
    t.style.motion = Some(MotionScene {
        design: "composition".into(),
        composition: Some(Composition {
            seed: 1,
            layers,
            ..Default::default()
        }),
        ..Default::default()
    });
    Some(t)
}

pub(in crate::rune_studio::timeline) fn resolve(s: &Studio, name: &str) -> Option<Title> {
    if let Some(slug) = name.strip_prefix("motion/") {
        if let Some((tab, id)) = slug.split_once('/') {
            return s
                .nle
                .project_titles()
                .find(|(key, item)| {
                    *key == tab
                        && item.id == id
                        && item
                            .style
                            .motion
                            .as_ref()
                            .is_some_and(|m| m.composition.is_some())
                })
                .map(|(_, item)| item.clone());
        }
        return starter(slug, s.nle.edit.fps);
    }
    None
}

type Job = (Title, u32, u64, rune::Pixels);
fn worker() -> mpsc::SyncSender<Job> {
    let (tx, rx) = mpsc::sync_channel::<Job>(16);
    std::thread::spawn(move || {
        while let Ok((t, fps, frame, pixels)) = rx.recv() {
            if let Ok(image) = crate::nle::motion_swatch(&t, fps, frame, false) {
                let thumb = image::imageops::resize(
                    &image,
                    192,
                    108,
                    image::imageops::FilterType::Triangle,
                );
                pixels.set(192, 108, thumb.into_raw());
            }
        }
    });
    tx
}

// No rendering or disk access on the UI thread. Drawing a drag preview and
// a gallery tile for the same source reuses one texture.
pub(in crate::rune_studio::timeline) fn pixels(t: &Title, fps: u32) -> rune::Pixels {
    at(t, fps, t.duration / 3)
}

fn at(t: &Title, fps: u32, frame: u64) -> rune::Pixels {
    thread_local! {
        static CACHE: RefCell<VecDeque<Job>> = const { RefCell::new(VecDeque::new()) };
        static SENDER: mpsc::SyncSender<Job> = worker();
    }
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(i) = cache
            .iter()
            .position(|(item, rate, f, _)| *f == frame && *rate == fps && item == t)
        {
            let hit = cache.remove(i).unwrap();
            let image = hit.3.clone();
            cache.push_back(hit);
            return image;
        }
        let image = rune::Pixels::new();
        let job = (t.clone(), fps, frame, image.clone());
        if SENDER.with(|tx| tx.try_send(job.clone())).is_ok() {
            if cache.len() >= 32 {
                cache.pop_front();
            }
            cache.push_back(job);
        }
        image
    })
}

pub(super) fn thumbnail(t: &Title, fps: u32, w: f32, h: f32) -> El {
    swatch(t, fps, w, h, None)
}

fn swatch(t: &Title, fps: u32, w: f32, h: f32, hover: Option<Instant>) -> El {
    let mut photo = pixels(t, fps);
    if let Some(start) = hover {
        // Until a preview frame arrives the still stays visible.
        let step = (start.elapsed().as_millis() / 96 % 12) as u64;
        let frame = (t.duration / 3 + step * u64::from(fps) / 10) % t.duration.max(1);
        let sample = at(t, fps, frame);
        if sample.size().0 > 0 {
            photo = sample;
        }
    }
    let mut pane = el()
        .size(w, h)
        .clip_rounded(5.)
        .fill(color(SURFACE))
        .child(el().size(w, h).pixels_fit(&photo, SurfaceFit::Fill));
    if t.style.motion.as_ref().is_some_and(|m| m.world.is_some()) {
        pane = pane.child(
            el().absolute(3., 3.)
                .px(4.)
                .radius(3.)
                .fill(color(CANVAS))
                .child(title("3D", 10., 650., MINT)),
        );
    }
    pane
}

fn card(s: &Studio, g: Geometry, key: &str, t: &Title) -> El {
    let place = key.to_owned();
    let star = key.to_owned();
    let hovered = key.to_owned();
    let assets = &s.nle.ui.assets;
    let hover = assets
        .hover_motion
        .as_ref()
        .filter(|(name, _)| name == key && assets.drag.is_none())
        .map(|(_, started)| *started);
    let favorite = s.nle.favorite(key);
    let content = if g.list {
        row().items_center().gap(5.)
    } else {
        col()
    };
    let label = row()
        .h(21.)
        .items_center()
        .gap(2.)
        .child(title(t.text.replace('\n', " "), 11., 550., TEXT).grow(1.))
        .child(
            chip(
                &format!("favorite-{key}"),
                if favorite { "★" } else { "☆" },
                favorite,
                move |s| s.nle.star(&star),
            )
            .label(format!("Favorite {}", t.text))
            .size(20., 19.)
            .px(0.),
        );
    let label = if g.list {
        label.w(0.).grow(1.)
    } else {
        label.w_full()
    };
    let item = content
        .size(g.width, g.height)
        .key(format!("preset-{key}"))
        .role("button")
        .focusable(true)
        .label(t.text.clone())
        .help(format!(
            "{} · {} · Drag or click to add a copy",
            t.text,
            timecode(t.duration, s.nle.edit.fps)
        ))
        .radius(6.)
        .hover_fill(color(theme::ROW))
        .focus_ring(1., 1., color(MINT))
        .hover_tracks_bounds()
        .on_hover_change(move |s: &mut Studio, on, _| {
            let current = &mut s.nle.ui.assets.hover_motion;
            if on {
                *current = Some((hovered.clone(), Instant::now()));
            } else if current.as_ref().is_some_and(|(name, _)| name == &hovered) {
                *current = None;
            }
        })
        .child(swatch(t, s.nle.edit.fps, g.image_w, g.image_h, hover))
        .child(label)
        .on_press(move |s: &mut Studio| apply(s, &place, s.nle.timeline_position()))
        .drag_threshold(4.);
    tracks::preset_drag(s, key, item)
}

pub(super) fn shelf(s: &Studio, g: Geometry, filter: &str) -> Option<El> {
    let n = &s.nle;
    let include = |key: &str, t: &Title| {
        (!n.ui.favorite_only || n.favorite(key))
            && (t.text.to_lowercase().contains(filter)
                || "motion".contains(filter)
                || t.style.motion.as_ref().and_then(|m| m.composition.as_ref())
                    .is_some_and(|c| c.layers.iter().any(|layer| layer.kind.contains(filter))))
    };
    let mut section = col().w_full().gap(7.);
    let mut any = false;
    if let Some((id, _)) = current_set(s).filter(|(id, _)| {
        !n.ui.favorite_only && (id.contains(filter) || "motion 3d set".contains(filter))
    }) {
        any = true;
        section = section.child(button("motion-copy-set", "+ Copy 3D Set to timeline", false, import_set)
            .w_full()
            .help(format!("Copy {id} camera and native shapes at the playhead. Select a video clip to fill its screens.")));
    }
    let starters = STARTERS
        .iter()
        .filter_map(|name| starter(name, n.edit.fps).map(|t| (format!("motion/{name}"), t)))
        .collect::<Vec<_>>();
    let own = starters
        .iter()
        .filter(|(k, t)| include(k, t))
        .map(|(k, t)| (k.clone(), t))
        .collect::<Vec<_>>();
    let saved = n
        .project_titles()
        .filter_map(|(tab, t)| {
            t.style.motion.as_ref()?.composition.as_ref()?;
            let key = format!("motion/{tab}/{}", t.id);
            include(&key, t).then_some((key, t))
        })
        .collect::<Vec<_>>();
    for (label, items) in [("Producer Motion", own), ("In this project", saved)] {
        if items.is_empty() {
            continue;
        }
        any = true;
        // Keep the visible working set below the thumbnail cache capacity,
        // including the starters and the hovered sample strip.
        const PAGE: usize = 12;
        let pages = items.len().div_ceil(PAGE);
        let page = n.ui.assets.motion_page.min(pages - 1);
        let mut heading = row()
            .w_full()
            .gap(4.)
            .items_center()
            .child(title(label, 12., 620., TEXT).grow(1.));
        if pages > 1 {
            heading = heading
                .child(
                    chip("motion-page-prev", "‹", false, move |s| {
                        s.nle.ui.assets.motion_page = page.saturating_sub(1)
                    })
                    .disabled(page == 0)
                    .help("Previous compositions"),
                )
                .child(title(format!("{}/{}", page + 1, pages), 10., 500., GRAY))
                .child(
                    chip("motion-page-next", "›", false, move |s| {
                        s.nle.ui.assets.motion_page = page + 1
                    })
                    .disabled(page + 1 >= pages)
                    .help("Next compositions"),
                );
        }
        section = section.child(heading);
        for group in items[page * PAGE..((page + 1) * PAGE).min(items.len())].chunks(g.cols) {
            let mut line = row().w_full().gap(7.);
            for (key, t) in group {
                line = line.child(card(s, g, key, t));
            }
            section = section.child(line);
        }
    }
    any.then_some(section)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_starter_is_editable_without_input_footage() {
        for fps in [24, 30, 60] {
            let title = starter("Light Wheel", fps).unwrap();
            let motion = title.style.motion.as_ref().unwrap();
            assert_eq!(title.duration, 19 * u64::from(fps));
            assert!(motion.valid_for(&title));
            assert!(motion.inputs.is_empty() && motion.world.is_none());
            let layers = &motion.composition.as_ref().unwrap().layers;
            assert_eq!(layers.iter().map(|l|l.kind.as_str()).collect::<Vec<_>>(), MotionLayer::WHEEL_KINDS.into_iter().chain(["flight","clock"]).collect::<Vec<_>>());
            assert_eq!(layers[0].color, "#FF6110");
            assert_eq!(layers[0].speed, 2.9);
            assert_eq!(layers[1].speed, 5.8);
        }
    }

    #[test]
    fn pressure_starter_keeps_its_impulses_aligned_and_editable() {
        for fps in [24, 25, 30, 60] {
            let title = starter("Pressure", fps).unwrap();
            let motion = title.style.motion.as_ref().unwrap();
            assert!(motion.valid_for(&title));
            assert!(motion.inputs.is_empty());
            let mut layers = motion.composition.as_ref().unwrap().layers.clone();
            assert_eq!(
                layers.iter().map(|l| l.kind.as_str()).collect::<Vec<_>>(),
                ["fill", "speaker", "embers", "filaments"]
            );
            for layer in &layers[1..] {
                assert_eq!(layer.sample("detail", 0), 1.);
                assert!(layer.sample("detail", u64::from(fps) / 3) < 0.2);
                assert_eq!(layer.sample("detail", u64::from(fps) * 2 - 1), 0.05);
                assert_eq!(layer.sample("detail", u64::from(fps) * 2), 1.);
            }
            put_key(&mut layers[1].keys, "detail", 0, 0.4);
            assert_eq!(layers[1].sample("detail", 0), 0.4);
            assert_eq!(layers[2].sample("detail", 0), 1.);
        }
    }

    #[test]
    fn motion_set_copy_prefers_current_layout_and_keeps_room_inputs_private() {
        let graph = |x: i32| {
            serde_json::json!({
                "profile":"producer.geometry/1",
                "passes":[{"kind":"geometry","id":"view","scene":{
                    "objects":[
                        {"id":"display","mesh":"panel","input":1,"position":[x,0,0],"scale":[1,1,1],"rotation":[0,0,0],"color":[1,1,1],"metallic":0,"roughness":0.3},
                        {"id":"asset","mesh":{"glb":{"digest":"a".repeat(64)}},"input":0,"position":[0,0,0],"scale":[1,1,1],"rotation":[0,0,0],"color":[1,1,1],"metallic":0,"roughness":0.3}
                    ],
                    "environment":"b".repeat(64),
                    "camera":[
                        {"seconds":0,"eye":[0,0,3],"target":[0,0,0],"fov":40},
                        {"seconds":5,"eye":[2,0,3],"target":[0,0,0],"fov":50}
                    ],
                    "lightDirection":[0,1,0],"lightColor":[1,1,1],"ambient":[0.1,0.1,0.1]
                }}]
            })
        };
        let set: Set = serde_json::from_value(serde_json::json!({
            "layouts":{}, "graphs":{"a":graph(1),"b":graph(2)}, "outputGraphs":{"active":"b"}
        }))
        .unwrap();
        let before = set.clone();
        let source = set_geometry(&set, Some("active")).unwrap();
        assert_eq!(source.objects[0].position[0], 2.);
        for asset in [None, Some("selected")] {
            let t = copy_world(source, "dawn", 24, asset).unwrap();
            assert_eq!(t.duration, 121);
            let motion = t.style.motion.as_ref().unwrap();
            assert!(motion.valid_for(&t));
            let mut mixed = motion.clone();
            mixed.composition = starter("Light Wheel", 24).unwrap().style.motion.unwrap().composition;
            assert!(!mixed.valid_for(&t));
            assert_eq!(motion.inputs.first().map(String::as_str), asset);
            let world = motion.world.as_ref().unwrap();
            assert!(world.environment.is_none());
            assert_eq!(world.camera, source.camera);
            assert_eq!(world.objects.len(), 1);
            assert_eq!(world.objects[0].input, asset.map(|_| 0));
        }
        assert_eq!(set, before);
    }
}

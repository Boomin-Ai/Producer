//! The controller reads the same prints as the two output graphs.
//! Decode once off the UI and picture threads. Captions are optional and
//! belong only to the corresponding content-addressed atlas.
use super::*;
use crate::post_carousel::for_pair;
use producer_production_contract::Carousel;
use std::path::Path;

#[derive(serde::Deserialize)]
struct Post {
    number: u64,
    #[serde(default)]
    caption: String,
}

#[derive(serde::Deserialize)]
struct Index {
    hash: String,
    posts: Vec<Post>,
}

struct Cover {
    image: rune::Pixels,
    label: String,
    caption: String,
}

type Covers = Vec<Cover>;

fn load(room: &Path, hash: &str, count: usize) -> Option<Covers> {
    if !Carousel::COUNTS.contains(&count)
        || hash.len() != 64
        || !hash.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let atlas = room.join("assets").join(format!("{hash}.png"));
    use image::ImageDecoder;
    let file = std::io::BufReader::new(std::fs::File::open(atlas).ok()?);
    let reader = image::codecs::png::PngDecoder::new(file).ok()?;
    // Three 600 × 800 prints per row. The final row can be partially filled.
    if reader.dimensions() != (1800, 800 * (count as u32).div_ceil(3)) {
        return None;
    }
    let sheet = image::DynamicImage::from_decoder(reader).ok()?;
    let path = room.join("post-carousel.json");
    let index = std::fs::metadata(&path)
        .ok()
        .filter(|m| m.len() <= 64 * 1024)
        .and_then(|_| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice::<Index>(&bytes).ok())
        .filter(|data| data.hash == hash && data.posts.len() == count);
    let covers = (0..count).map(|i| {
        let post = index.as_ref().map(|data| &data.posts[i]);
        let x = (i as u32 % 3) * 600;
        let y = (i as u32 / 3) * 800;
        // Isolate the original cover, omitting the print's tiny metrics column.
        let tile = sheet
            .crop_imm(x, y + 123, 421, 677)
            .thumbnail(144, 232)
            .into_rgba8();
        let image = rune::Pixels::new();
        image.set(tile.width(), tile.height(), tile.into_raw());
        Cover {
            image,
            label: post.map_or_else(|| (i + 1).to_string(), |p| p.number.to_string()),
            caption: post.map_or_else(String::new, |p| p.caption.trim().to_owned()),
        }
    });
    Some(covers.collect())
}

#[derive(Default)]
pub(super) struct Cache {
    key: Option<(PathBuf, String, usize)>,
    images: Option<Covers>,
    worker: Option<mpsc::Receiver<Option<Covers>>>,
}

impl Cache {
    fn request(&mut self, root: &Path, hash: &str, count: usize) {
        if self
            .key
            .as_ref()
            .is_some_and(|(room, id, n)| room == root && id == hash && *n == count)
        {
            return;
        }
        let (dir, id) = (root.to_owned(), hash.to_owned());
        self.key = Some((dir.clone(), id.clone(), count));
        self.images = None;
        let (tx, rx) = mpsc::channel();
        self.worker = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(load(&dir, &id, count));
        });
    }

    pub(super) fn poll(&mut self) -> bool {
        let Some(rx) = &self.worker else { return false };
        match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return false,
            Ok(data) => self.images = data,
            Err(_) => self.images = None,
        }
        self.worker = None;
        true
    }
}

fn index(turn: f32, count: usize) -> usize {
    (turn * count as f32).round() as usize % count
}

#[derive(Clone, Copy)]
enum Pick {
    Step(isize),
    Slot(usize),
}

fn choose(s: &mut Studio, target: &Target, pick: Pick) {
    let Some(live) = &s.live else { return };
    let snap = &live.snapshot;
    let Some(carousel) = snap
        .project
        .production
        .sets
        .get(&target.set)
        .and_then(|set| for_pair(set, &target.layout))
    else {
        return;
    };
    let count = carousel.count;
    // Read the pending destination at press time. Several presses can arrive
    // before the room acknowledges the first one or paints the next frame.
    let Some(look) = s.viewpoint.stage.current(target, snap) else {
        return;
    };
    let slot = match pick {
        Pick::Step(step) => {
            (index(look[2], count) as isize + step).rem_euclid(count as isize) as usize
        }
        Pick::Slot(slot) if slot < count => slot,
        Pick::Slot(_) => return,
    };
    if !selected(s, target) {
        return;
    }
    // This gesture explicitly operates Program. A paused private timeline
    // otherwise continues to show the old cue while the real set turns.
    if s.nle.private() {
        s.nle.monitor(false);
    }
    change(s, target, None, Some((2, slot as f32 / count as f32)));
}

pub(in crate::rune_studio::panels) fn strip(
    s: &Studio,
    set: &str,
    layout: &SetLayoutPair,
    width: f32,
) -> Option<El> {
    let live = s.live.as_ref()?;
    let snap = &live.snapshot;
    let p = &snap.project.production;
    let carousel = for_pair(p.sets.get(set)?, layout)?;
    let count = carousel.count;
    if !snap.can_move_stage_look(set, layout) {
        return None;
    }
    let target = Target {
        set: set.to_owned(),
        layout: layout.clone(),
    };
    let stage = &s.viewpoint.stage;
    let current = index(stage.current(&target, snap)?[2], count);
    let mut cached = stage.covers.borrow_mut();
    if let Some(image) = p.assets.get(&carousel.atlas) {
        cached.request(&live.handle.root, &image.hash, count);
    } else {
        *cached = Cache::default();
    }
    let cover = |slot: usize| cached.images.as_ref().and_then(|c| c.get(slot));
    let name =
        |slot: usize| cover(slot).map_or_else(|| (slot + 1).to_string(), |c| c.label.clone());
    let detail = |slot: usize| {
        let mut text = format!("Post {}", name(slot));
        if let Some(c) = cover(slot).filter(|c| !c.caption.is_empty()) {
            text.push_str("  ·  ");
            text.push_str(&c.caption);
        }
        text
    };
    let step = |id, glyph, label, delta| {
        let t = target.clone();
        tool(id, glyph, label, false, move |s| {
            choose(s, &t, Pick::Step(delta))
        })
        .size(27., 26.)
        .fill(color(SURFACE))
    };
    let nav = row()
        .w_full()
        .gap(4.)
        .items_center()
        .child(step("post-prev", "chevron-left", "Previous post", -1))
        .child(
            title(format!("Post {}", name(current)), 12., 630., TEXT)
                .min_w(0.)
                .grow(1.)
                .truncate(),
        )
        .child(title(
            format!("{} / {}", current + 1, count),
            11.,
            550.,
            MUTED,
        ))
        .child(step("post-next", "chevron-right", "Next post", 1));
    let keyboard = target.clone();
    let mut controls = col()
        .key("post-carousel")
        .w_full()
        .min_w(0.)
        .gap(4.)
        .child(nav)
        .on_key_preview(move |s: &mut Studio, event, _| {
            if event.mods.cmd || event.mods.ctrl || event.mods.alt || event.mods.shift {
                return false;
            }
            let delta = match event.key {
                Key::Left => -1,
                Key::Right => 1,
                _ => return false,
            };
            choose(s, &keyboard, Pick::Step(delta));
            true
        });
    let columns = count.min(if width < 236. { 3 } else { 6 });
    let height = ((width / columns as f32 - 5.) * 1.25).clamp(52., 104.);
    for start in (0..count).step_by(columns) {
        let mut cells = row().w_full().gap(4.);
        for i in start..start + columns {
            if i >= count {
                cells = cells.child(el().w(0.).grow(1.));
                continue;
            }
            let t = target.clone();
            let active = i == current;
            let image = match cover(i) {
                Some(c) => el()
                    .w_full()
                    .h(height)
                    .clip_rounded(4.)
                    .pixels_fit(&c.image, SurfaceFit::Fill),
                None => el()
                    .w_full()
                    .h(height)
                    .center()
                    .child(title(name(i), 13., 600., TEXT)),
            };
            let cell = col()
                .key(format!("post-slot-{i}"))
                .role("button")
                .label(detail(i))
                .help(detail(i))
                .checked(active)
                .focusable(true)
                .focus_selected(active)
                .focus_ring(2., 1., color(MINT))
                .w(0.)
                .min_w(0.)
                .grow(1.)
                .padding(3.)
                .radius(6.)
                .fill(color(if active {
                    theme::TOOL_SELECTED
                } else {
                    SURFACE
                }))
                .border(1.5, color(if active { MINT } else { theme::SEAM }))
                .hover_fill(color(theme::GRIP_HOVER))
                .press_fill(color(theme::ROW))
                .child(image)
                .on_press(move |s: &mut Studio| choose(s, &t, Pick::Slot(i)));
            cells = cells.child(cell);
        }
        controls = controls.child(cells);
    }
    if let Some(c) = cover(current).filter(|c| !c.caption.is_empty()) {
        controls = controls.child(
            title(&c.caption, 11., 500., MUTED)
                .w_full()
                .truncate()
                .help_when_truncated(c.caption.clone()),
        );
    }
    Some(controls)
}

#[test]
fn carousel_controls_wrap_repeated_clicks_and_fold_with_the_title() {
    let root = tempfile::tempdir().unwrap();
    let (handle, commands, _) = engine::initial_room(root.path()).unwrap();
    let mut snapshot = handle.snapshot();
    let pair = SetLayoutPair::default();
    let p = &mut snapshot.project;
    let set = p.production.sets.get_mut("studio").unwrap();
    assert!(for_pair(set, &pair).is_none());
    crate::post_carousel::install_fixture(set, &pair, 6);
    set.controller = serde_json::from_value(json!({
        "fields":{"review-title":{"label":"Title","input":{"kind":"text","default":"BRAND REVIEW"}}},
        "sections":[{"id":"brand-review-labels","label":"Brand Review","controls":["review-title"]}]
    })).unwrap();
    let look = [1.3, 0.35, 5. / 6., 4.];
    p.mounted_set = Some("studio".into());
    p.mounted_layout = Some(pair.clone());
    p.restore_stage_look("studio", &pair, Some(look));
    snapshot.program_kind = "set".into();
    snapshot.program_layout = Some(pair);
    snapshot.previewing = false;

    let mut state = Studio::new(root.path().into());
    state.live = Some(Live {
        handle,
        snapshot,
        performance: StudioPerformance::new(0),
        clip_view: None,
        broadcast_view: Default::default(),
        surfaces: std::array::from_fn(|_| NativeSurface::new()),
        guest_thumbnail: NativeSurface::new(),
        worker: None,
        reviewing: Default::default(),
        previewing: Default::default(),
        guest_view: Default::default(),
        updated: Instant::now(),
    });
    if let Some(room) = std::env::var_os("PRODUCER_TEST_CAROUSEL_ROOM") {
        let room = PathBuf::from(room);
        let meta: Index =
            serde_json::from_slice(&std::fs::read(room.join("post-carousel.json")).unwrap())
                .unwrap();
        let covers = load(&room, &meta.hash, 6).unwrap();
        assert_eq!(covers[5].label, meta.posts[5].number.to_string());
        let live = state.live.as_mut().unwrap();
        let cache = state.viewpoint.stage.covers.get_mut();
        cache.key = Some((live.handle.root.clone(), meta.hash.clone(), 6));
        cache.images = Some(covers);
        let p = &mut live.snapshot.project.production;
        let atlas = p.sets["studio"].carousel.as_ref().unwrap().atlas.clone();
        p.assets.insert(
            atlas,
            producer_production_contract::Asset {
                hash: meta.hash,
                kind: producer_production_contract::AssetKind::Image,
                available: None,
            },
        );
    }
    let mut rt = rune::Runtime::new(
        state,
        |s, cx| {
            let p = &s.live.as_ref().unwrap().snapshot.project;
            let width = cx.layout_size("app").map_or(250., |v| v[0]);
            let controls = authored_controls(
                s,
                "studio",
                &p.production.sets["studio"].controller,
                Some((&SetLayoutPair::default(), width - 12.)),
            );
            col()
                .key("app")
                .w_full()
                .padding(6.)
                .fill(color(PANEL))
                .child(controls)
        },
        (250., 400.),
        rune::Env::default(),
    );
    rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
    for w in [165, 455, 260] {
        rt.set_viewport((w as f32, 400.), 1.);
        rt.frame(0.);
        rt.settle_all();
        rt.frame(0.);
        if let Some(out) = std::env::var_os("PRODUCER_TEST_CAROUSEL_VIEWS") {
            test_capture::capture(
                &mut rt,
                w,
                400,
                &PathBuf::from(out).join(format!("carousel-{w}.png")),
            );
        }
        for key in ["post-prev", "post-next", "post-slot-0", "post-slot-5"] {
            let (x, y) = rt.find(key).unwrap();
            assert!(
                x >= 6. && x < w as f32 - 6. && y < 394.,
                "{key} {x} {y} at {w}"
            );
        }
    }
    let click = |rt: &mut rune::Runtime<Studio>, key| {
        let (x, y) = rt.find(key).unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.02);
    };
    rt.update(|s, _| s.nle.monitor(true));
    assert!(rt.state.nle.private());
    // No replies between steps, as when the operator clicks rapidly.
    for (key, slot) in [
        ("post-next", 0),
        ("post-next", 1),
        ("post-slot-0", 0),
        ("post-prev", 5),
    ] {
        click(&mut rt, key);
        assert!(!rt.state.nle.private());
        let cmd = commands.try_recv().unwrap();
        let RoomCommand::StageLook { look, .. } = cmd.command else {
            panic!("Expected one look")
        };
        assert_eq!(look, [1.3, 0.35, slot as f32 / 6., 4.]);
    }
    click(&mut rt, "controller/studio/sections/brand-review-labels");
    assert!(rt.find("post-slot-5").is_none());
    assert!(commands.try_recv().is_err());

    // A five-print atlas has a partial second row and no required title field.
    rt.update(|s, _| {
        let p = &mut s.live.as_mut().unwrap().snapshot.project.production;
        let set = p.sets.get_mut("studio").unwrap();
        set.controller = Default::default();
        set.carousel.as_mut().unwrap().count = 5;
    });
    rt.set_viewport((165., 400.), 1.);
    rt.frame(0.);
    rt.settle_all();
    rt.frame(0.);
    assert!(rt.find("post-slot-5").is_none());
    click(&mut rt, "post-slot-4");
    assert!(matches!(commands.try_recv().unwrap().command,
        RoomCommand::StageLook { look, .. } if look[2] == 4. / 5.));
    click(&mut rt, "post-next");
    assert!(matches!(commands.try_recv().unwrap().command,
        RoomCommand::StageLook { look, .. } if look[2] == 0.));
}

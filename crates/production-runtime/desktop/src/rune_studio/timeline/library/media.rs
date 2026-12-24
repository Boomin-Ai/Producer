use super::*;
use std::collections::HashMap;

fn kind(a: &Asset) -> Filter {
    let ext = a.name.rsplit_once('.').map_or("", |(_, ext)| ext);
    if !a.video {
        Filter::Audio
    } else if ["jpg", "jpeg", "png"]
        .iter()
        .any(|s| ext.eq_ignore_ascii_case(s))
    {
        Filter::Images
    } else {
        Filter::Video
    }
}

// The project replaces the Arc on edit. A weak reference avoids retaining
// old documents or repeating transcript search and sorting at playback rate.
pub(super) struct Results {
    doc: std::sync::Weak<Edit>,
    query: String,
    filter: Filter,
    sort: Sort,
    ids: Arc<Listing>,
}

#[derive(Default)]
struct Listing {
    files: Arc<Vec<String>>,
    takes: std::collections::BTreeMap<u64, Arc<Vec<String>>>,
}

fn sorted_ids(s: &Studio, query: &str) -> Arc<Listing> {
    let n = &s.nle;
    let state = &n.ui.assets;
    // Favorites and online state can change independently of the document.
    let cacheable = !n.ui.favorite_only && state.filter != Filter::Offline;
    if cacheable {
        if let Some(hit) = state.results.borrow().as_ref().filter(|c| {
            c.doc.as_ptr() == Arc::as_ptr(&n.edit)
                && c.query == query
                && c.sort == state.sort
                && c.filter == state.filter
        }) {
            return hit.ids.clone();
        }
    }
    let mut listing = Listing::default();
    for id in find_ids(s, query) {
        if let Some(stamp) = n.recording_group(&id) {
            Arc::make_mut(listing.takes.entry(stamp).or_default()).push(id);
        } else {
            Arc::make_mut(&mut listing.files).push(id);
        }
    }
    for (&stamp, items) in &mut listing.takes {
        // The frame number is zero-padded in the ID. A take always opens in
        // recording order, even when loose media is sorted by use or length.
        if stamp != 0 {
            Arc::make_mut(items).sort_unstable();
        } else {
            Arc::make_mut(items).sort_by_key(|id| n.edit.assets[id].name.clone());
        }
    }
    let ids = Arc::new(listing);
    if cacheable {
        state.results.replace(Some(Results {
            doc: Arc::downgrade(&n.edit),
            query: query.to_owned(),
            filter: state.filter,
            sort: state.sort,
            ids: ids.clone(),
        }));
    }
    ids
}

fn find_ids(s: &Studio, query: &str) -> Vec<String> {
    let n = &s.nle;
    let u = &n.ui;
    let mut used = HashMap::<&str, usize>::new();
    for c in &n.edit.clips {
        *used.entry(&c.asset).or_default() += 1;
    }
    let uses = |a: &Asset| used.get(a.id.as_str()).copied().unwrap_or(0);
    let mut files: Vec<_> = n
        .edit
        .assets
        .values()
        .filter(|a| n.music.part(&a.id).is_none())
        .filter(|a| {
            let category = match u.assets.filter {
                Filter::All => true,
                Filter::Recordings => n.recording_group(&a.id).is_some(),
                Filter::Used => uses(a) > 0,
                Filter::Unused => uses(a) == 0,
                Filter::Offline => !n.online(&a.id),
                Filter::Transcript => !a.words.is_empty(),
                f => f == kind(a),
            };
            category
                && (!u.favorite_only || n.favorite(&a.id))
                && (query.is_empty()
                    || a.name.to_lowercase().contains(query)
                    || a.words
                        .iter()
                        .map(|w| w.text.as_str())
                        .collect::<Vec<_>>()
                        .join(" ")
                        .to_lowercase()
                        .contains(query))
        })
        .collect();
    files.sort_unstable_by(|a, b| {
        let order = match u.assets.sort {
            Sort::Name => std::cmp::Ordering::Equal,
            Sort::Duration => b.frames.cmp(&a.frames),
            Sort::Used => uses(b).cmp(&uses(a)),
        };
        order
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.id.cmp(&b.id))
    });
    files.into_iter().map(|a| a.id.clone()).collect()
}

fn take_name(stamp: u64) -> String {
    if stamp == 0 {
        return "Earlier recordings".into();
    }
    let seconds = stamp / 1_000_000_000;
    crate::rune_studio::local_stamp(seconds)
        .map(|(date, clock)| format!("{date} · {clock}"))
        .unwrap_or_else(|| format!("Take {seconds}"))
}

fn folder(
    key: String,
    name: String,
    detail: String,
    stamp: Option<u64>,
    cover: Option<rune::Pixels>,
) -> El {
    let icon = if let Some(image) = cover {
        el().size(52., 31.)
            .clip_rounded(4.)
            .pixels_fit(&image, SurfaceFit::Fill)
    } else {
        el().size(36., 31.)
            .center()
            .child(glyph("folder", 18., MINT))
    };
    row()
        .key(key)
        .w_full()
        .h(46.)
        .items_center()
        .px(6.)
        .gap(7.)
        .radius(6.)
        .fill(color(SURFACE))
        .hover_fill(color(theme::GRIP_HOVER))
        .role("button")
        .focusable(true)
        .label(format!("{name} · {detail}"))
        .child(icon)
        .child(
            col()
                .w(0.)
                .grow(1.)
                .gap(2.)
                .child(title(name, 12., 600., WHITE))
                .child(title(detail, 10., 500., GRAY)),
        )
        .child(glyph("chevron-right", 13., GRAY))
        .on_press(move |s: &mut Studio| {
            let state = &mut s.nle.ui.assets;
            state.selection.clear();
            state.filter = Filter::Recordings;
            state.open_take = stamp;
        })
}

pub(super) fn rows(s: &Studio, g: Geometry, filter: &str) -> El {
    let listing = sorted_ids(s, filter);
    let bin = &s.nle.ui.assets;
    let mut body = col().w_full().gap(6.);
    if bin.filter == Filter::Recordings {
        if let Some(stamp) = bin.open_take {
            body = body.child(
                row()
                    .w_full()
                    .items_center()
                    .gap(5.)
                    .child(
                        tool(
                            "recording-back",
                            "chevron-left",
                            "Back to recordings",
                            false,
                            |s| {
                                s.nle.ui.assets.open_take = None;
                                s.nle.ui.assets.selection.clear();
                            },
                        )
                        .size(22., 22.),
                    )
                    .child(title(take_name(stamp), 11., 600., MINT)),
            );
            return body.child(match listing.takes.get(&stamp) {
                Some(ids) => file_rows(g, ids.clone()),
                None => empty(s, true),
            });
        }
        if listing.takes.is_empty() {
            return empty(s, true);
        }
        let groups: Vec<_> = listing
            .takes
            .iter()
            .rev()
            .map(|(k, v)| (*k, v.clone()))
            .collect();
        let keys: Vec<_> = groups.iter().map(|(key, _)| *key).collect();
        let palette = theme::current();
        return body.key("recording-folders").growth(rune::GrowthSpec::default()).virtual_rows(
            groups.len(),
            52.,
            move |_: &Studio, i| format!("take-row-{}", keys[i]).into(),
            move |s: &Studio, i| theme::with(palette, || {
                let (stamp, ids) = &groups[i];
                let duration = ids
                    .iter()
                    .filter_map(|id| s.nle.edit.assets.get(id))
                    .map(|a| a.frames)
                    .sum();
                let count = ids.len();
                let detail = format!(
                    "{count} {} · {}",
                    if count == 1 { "chunk" } else { "chunks" },
                    short_time(duration, s.nle.edit.fps)
                );
                let cover = tracks::thumbnail(s, &ids[0], 0);
                row().w_full().h(52.).child(folder(
                    format!("recording-{stamp}"),
                    take_name(*stamp),
                    detail,
                    Some(*stamp),
                    cover,
                ))
            }),
        );
    }
    if !listing.takes.is_empty() {
        let count = listing.takes.len();
        body = body.child(folder(
            "recordings-bin".into(),
            "Recordings".into(),
            format!("{count} {}", if count == 1 { "group" } else { "groups" }),
            None,
            None,
        ));
    }
    if listing.files.is_empty() {
        return if listing.takes.is_empty() {
            empty(s, true)
        } else {
            body
        };
    }
    body.child(file_rows(g, listing.files.clone()))
}

fn file_rows(g: Geometry, ids: Arc<Vec<String>>) -> El {
    // Virtual rows are built after the workspace view returns. Carry the
    // same palette into lazy content, including rows revealed by scrolling.
    let palette = theme::current();
    let row_keys = ids.clone();
    let row_height = g.height + 7.;
    col()
        .w_full()
        .key("assets-rows")
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            ids.len().div_ceil(g.cols),
            row_height,
            move |_: &Studio, i| format!("media-row-{}", row_keys[i * g.cols]).into(),
            move |s: &Studio, i| theme::with(palette, || {
                let mut line = row().w_full().h(row_height).gap(7.);
                for id in ids.iter().skip(i * g.cols).take(g.cols) {
                    if let Some(a) = s.nle.edit.assets.get(id) {
                        line = line.child(card(s, a, g, ids.clone()));
                    }
                }
                line
            }),
        )
}

pub(super) fn audition(s: &mut Studio, id: &str) {
    s.nle.ui.assets.selection = vec![id.to_owned()];
    s.nle.audition(id);
    titles::show_inspector(s);
}

fn select(s: &mut Studio, id: &str, ordered: &[String], mods: rune::Mods) {
    let mut selected = std::mem::take(&mut s.nle.ui.assets.selection);
    selected.retain(|item| ordered.contains(item));
    if mods.shift || mods.cmd {
        let first = selected
            .first()
            .and_then(|first| ordered.iter().position(|k| k == first));
        if let (true, Some(from), Some(to)) =
            (mods.shift, first, ordered.iter().position(|k| k == id))
        {
            selected = ordered[from.min(to)..=from.max(to)].to_vec();
            if to < from {
                selected.reverse();
            }
        } else if let Some(pos) = selected.iter().position(|item| item == id) {
            selected.remove(pos);
        } else {
            selected.push(id.to_string());
        }
        s.nle.end_source();
        s.nle.ui.assets.selection = selected;
    } else {
        audition(s, id);
    }
}

pub(super) fn batch_actions(s: &Studio) -> El {
    row()
        .gap(3.)
        .items_center()
        .w_full()
        .scroll_x()
        .child(title(
            format!("{} selected", s.nle.ui.assets.selection.len()),
            11.,
            520.,
            MINT,
        ))
        .child(chip(
            "assets-batch-append",
            "Append",
            false,
            append_selection,
        ))
        .child(
            chip("assets-clear-selection", "×", false, |s| {
                s.nle.ui.assets.selection.clear()
            })
            .label("Clear selection"),
        )
}

fn append_selection(s: &mut Studio) {
    let n = &mut s.nle;
    let ids = &n.ui.assets.selection;
    let mut at = n.edit.duration();
    let mut ops = Vec::new();
    for (i, id) in ids.iter().enumerate() {
        let Some(a) = n.edit.assets.get(id) else {
            return;
        };
        let Some(lane) = (1..=8)
            .map(|k| if a.video { k } else { -k })
            .find(|&k| !n.edit.lane(k).locked)
        else {
            n.status = "Unlock a compatible track before appending.".to_string();
            return;
        };
        let (source_in, duration) = n.marked_range(id);
        ops.push(Op::Insert {
            asset: id.clone(),
            id: format!("{}-batch-{i}", new_id(&n.edit)),
            start: at,
            lane,
            source_in,
            duration,
        });
        at = at.saturating_add(duration);
    }
    if !ops.is_empty() {
        n.end_source();
        let start = n.edit.duration();
        let rev = n.edit.revision;
        n.apply(ops);
        if n.edit.revision != rev {
            n.ui.assets.selection.clear();
            n.seek(start);
        }
    }
}

fn short_time(frame: u64, fps: u32) -> String {
    let sec = frame.div_ceil(u64::from(fps.max(1)));
    if sec >= 3600 {
        format!("{}:{:02}:{:02}", sec / 3600, sec / 60 % 60, sec % 60)
    } else {
        format!("{}:{:02}", sec / 60, sec % 60)
    }
}

fn badge(label: &str, ink: u32) -> El {
    el().h(15.)
        .px(4.)
        .center()
        .fill(color(BG).alpha(0.92))
        .radius(3.)
        .child(title(label, 10., 600., ink))
}

pub(super) fn image(s: &Studio, a: &Asset, w: f32, h: f32, strip: bool, skim: Option<f32>) -> El {
    let mut frame = el()
        .size(w, h)
        .clip_rounded(5.)
        .center()
        .fill(color(SURFACE));
    if a.video {
        let samples = if strip && kind(a) != Filter::Images {
            (w / (h * 1.6)).ceil().clamp(1., 18.) as u64
        } else {
            1
        };
        let step = w / samples as f32;
        let mut found = false;
        for i in 0..samples {
            let at = if samples == 1 {
                (skim.unwrap_or(0.) * a.frames.saturating_sub(1) as f32).round() as u64
            } else {
                a.frames * i / samples
            };
            if let Some(pic) = tracks::thumbnail(s, &a.id, at) {
                found = true;
                frame = frame.child(
                    el().absolute(i as f32 * step, 0.)
                        .size(step.ceil(), h)
                        .pixels_fit(&pic, SurfaceFit::Fill),
                );
            }
        }
        if !found {
            frame = frame.child(glyph(
                if kind(a) == Filter::Images {
                    "image"
                } else {
                    "clip"
                },
                18.,
                GRAY,
            ));
        }
    }
    if !a.video || (strip && a.audio) {
        let wh = if a.video { h * 0.3 } else { h * 0.60 };
        if let Some(peaks) = s.nle.peaks(&a.id) {
            let wave = tracks::waveform(
                &peaks,
                0,
                a.frames,
                w,
                wh,
                &Clip {
                    duration: a.frames,
                    ..Clip::default()
                },
                a,
                true,
            );
            frame = frame.child(
                el().absolute(0., if a.video { h - wh } else { (h - wh) * 0.5 })
                    .size(w, wh)
                    .fill(color(theme::TRACK).alpha(0.78))
                    .pixels_fit(&wave, SurfaceFit::Fill),
            );
        } else if !a.video {
            frame = frame.child(glyph("waveform", 18., MINT));
        }
    }
    let (start, len) = s.nle.marked_range(&a.id);
    if len > 0 && len < a.frames {
        let px = w / a.frames as f32;
        frame = frame.child(
            el().absolute(start as f32 * px, h - 3.)
                .size(len as f32 * px, 3.)
                .fill(color(MINT)),
        );
    }
    if let Some(t) = skim {
        frame = frame.child(
            el().absolute(t * (w - 1.).max(0.), 0.)
                .size(1., h)
                .fill(color(WHITE)),
        );
    }
    frame
}

fn card(s: &Studio, a: &Asset, g: Geometry, ordered: Arc<Vec<String>>) -> El {
    let n = &s.nle;
    let bin = &n.ui.assets;
    let skim = bin
        .skim
        .as_ref()
        .filter(|(id, _)| id == &a.id && bin.drag.is_none())
        .map(|(_, x)| *x);
    let selected = n.source_id() == Some(a.id.as_str()) || bin.selection.contains(&a.id);
    let favorite = n.favorite(&a.id);
    let used = n.edit.clips.iter().any(|c| c.asset == a.id);
    let is_offline = !n.online(&a.id);
    let offline_label = if is_offline && n.proxy_ready(&a.id) {
        "Proxy only"
    } else {
        "Offline"
    };
    let mut meta = match kind(a) {
        Filter::Audio => "Audio".to_owned(),
        Filter::Images => format!("Image · {}×{}", a.width, a.height),
        _ => format!("{}×{}", a.width, a.height),
    };
    if is_offline {
        meta.push_str(&format!(" · {offline_label}"))
    } else if n.proxy_ready(&a.id) {
        meta.push_str(" · Proxy")
    }
    if !a.words.is_empty() {
        meta.push_str(" · CC")
    }
    let length = short_time(a.frames, n.edit.fps);
    let details = format!(
        "{} · {} · {meta}{}",
        a.name,
        timecode(a.frames, n.edit.fps),
        if used { " · In timeline" } else { "" }
    );
    let mut head = image(
        s,
        a,
        g.image_w,
        g.image_h,
        g.strip,
        skim,
    );
    if !g.list {
        let x = (g.image_w - 10. - length.len() as f32 * 6.25).max(0.);
        head = head.child(badge(&length, WHITE).absolute(x, g.image_h - 19.));
        if is_offline {
            head = head.child(badge(offline_label, if theme::light() { 0x924c00 } else { 0xffcc94 }).absolute(4., 4.));
        } else if !a.words.is_empty() {
            head = head.child(badge("CC", WHITE).absolute(4., 4.));
        }
    }
    let [press, grab, hover, leave, open, star, append] = std::array::from_fn(|_| a.id.clone());
    let mut card = if g.list {
        row().items_center().gap(7.)
    } else {
        col()
    };
    let hover_w = if g.list { g.width } else { g.image_w };
    card = card
        .key(format!("asset-drag-{}", a.id))
        .size(g.width, g.height)
        .role("button")
        .label(details.clone())
        .help(format!(
            "{details}\nClick to preview · Drag to Timeline · Right-click for actions"
        ))
        .focusable(true)
        .focus_ring(1., 1., color(MINT))
        .radius(6.)
        .hover_tracks_bounds()
        .cursor(dragging::cursor(s, &a.id))
        .on_press_tx(move |s: &mut Studio, tx| select(s, &press, &ordered, tx.mods()))
        .on_secondary_press(move |s: &mut Studio, _, _| {
            s.nle.ui.assets.menu = Some(Menu::Item(open.clone()))
        })
        .on_pointer_move_local(move |s: &mut Studio, p, _| {
            if !p.pressing && s.nle.ui.assets.drag.is_none() {
                s.nle.ui.assets.skim = Some((hover.clone(), (p.x / hover_w.max(1.)).clamp(0., 1.)));
            }
        })
        .on_hover_change(move |s: &mut Studio, hit, _| {
            if !hit
                && s.nle
                    .ui
                    .assets
                    .skim
                    .as_ref()
                    .is_some_and(|(id, _)| id == &leave)
            {
                s.nle.ui.assets.skim = None;
            }
        })
        .drag_threshold(4.)
        .on_drag(move |s: &mut Studio, d, tx| tracks::asset_drag(s, &grab, d, tx))
        .fill(if selected {
            color(MINT).alpha(0.12)
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(color(theme::ROW))
        .child(head);
    let mut label = row().w_full().gap(4.).items_center().min_w(0.).h(20.);
    if used {
        label = label.child(el().size(5., 5.).radius(2.5).fill(color(MINT)));
    }
    label = label.child(title(a.name.clone(), 11., 550., TEXT).grow(1.));
    if g.list {
        label = label.child(title(&length, 10., 510., GRAY));
    } else if favorite {
        label = label.child(title("★", 11., 600., 0xffca73));
    }
    card = if g.list {
        card.child(col().w(0.).grow(1.).min_w(0.).child(label).child(title(
            meta,
            10.,
            450.,
            if is_offline { if theme::light() { 0x924c00 } else { 0xffcc94 } } else { GRAY },
        )))
    } else {
        card.child(label)
    };
    if selected {
        card = card.child(
            el().absolute(0., 0.)
                .size(g.image_w, g.image_h)
                .radius(5.)
                .border(1.6, color(MINT)),
        );
    }
    if skim.is_some() {
        let x = (g.image_w - 24.).max(0.);
        card = card.child(
            chip(
                &format!("star-{star}"),
                if favorite { "★" } else { "☆" },
                favorite,
                move |s| s.nle.star(&star),
            )
            .absolute(x, 3.)
            .size(21., 20.)
            .px(0.)
            .fill(color(CANVAS).alpha(0.85))
            .label("Favorite asset")
            .help("Favorite asset"),
        );
        if !g.list && !is_offline {
            card = card.child(
                chip(&format!("append-{append}"), "+", false, move |s| {
                    insert(s, &append, true)
                })
                .absolute(3., g.image_h - 23.)
                .size(21., 20.)
                .px(0.)
                .fill(color(CANVAS).alpha(0.85))
                .label("Append")
                .help("Append to timeline"),
            );
        }
    }
    card
}

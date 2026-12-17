//! Selection is local. Only Take changes Program, including in compact shelves.
use super::*;
use crate::rune_studio::{monitor, panel_frame as frame};
use crate::workspace::MonitorTarget;
use rune::{Cursor, Phase};

#[derive(Default)]
pub(in crate::rune_studio) struct SceneUi {
    cue: Option<(String, String)>,
    drag: Option<(Vec<String>, usize, usize)>,
    mix_ms: u16,
}
const PREPARED: u32 = 0xefbd67;

fn take(s: &mut Studio) {
    if let Some((from, id)) = s.scenes.cue.take() {
        let Some(l) = &s.live else { return };
        let p = &l.snapshot.project;
        if p.active_scene == from && p.room_scenes.contains_key(&id) && from != id {
            s.send(RoomCommand::SceneTake { id, from, mix_ms: s.scenes.mix_ms });
        }
    }
}

// Share the Program surface for the current scene. Inactive Studio scenes sample
// the existing thumbnail taps and the saved stacking order. No second renderer.
pub(in crate::rune_studio) fn picture(s: &Studio, id: &str, w: f32, h: f32) -> El {
    let live = s.live.as_ref().unwrap();
    let p = &live.snapshot.project;
    let scene = &p.room_scenes[id];
    let mut tile = el().size(w,h).fill(color(BG)).clip_rounded(frame::CONTROL);
    if id == p.active_scene && !live.snapshot.previewing && !live.snapshot.edit_on_output
        && p.workspace.monitor_mounted(PanelId::Monitor)
        && live.handle.monitor_outputs.load(Ordering::Relaxed) & 1 != 0
        && live.surfaces[0].latest().is_some() {
        return tile.native_surface(&live.surfaces[0], SurfaceFit::Fit);
    }
    if let Some(set_id) = &scene.mounted_set {
        if let Some(set) = p.production.sets.get(set_id) {
            let pair = scene.mounted_layout.clone().unwrap_or_else(|| p.default_set_selection(set_id));
            if let Some(art) = s.set_library.shot_image(live,set_id,set,None,&pair.landscape,w,h) {
                return tile.child(art);
            }
        }
        return tile.center().child(glyph("studio",18.,MUTED));
    }
    let Some(layout) = scene.composition.layouts.get("landscape") else { return tile };
    let mut layers = Vec::new();
    fn collect(node: &producer_production_contract::Node, origin: [f32;2], path: &str,
        layers: &mut Vec<(String,String,[f32;4])>) {
        let path = format!("{path}/{}",node.id);
        let mut pos = origin;
        if let Some(r) = &node.frame {
            pos = [origin[0]+r.x as f32,origin[1]+r.y as f32];
            if let producer_production_contract::Content::Source { source, .. } = &node.content {
                layers.push((source.clone(),format!("{path}/{source}"),[pos[0],pos[1],r.width as f32,r.height as f32]));
            }
        }
        for child in &node.children { collect(child,pos,&path,layers); }
    }
    collect(&layout.root,[0.,0.],"0/sets/room-scene/layouts/landscape",&mut layers);
    layers.sort_by_key(|(source,_,_)| std::cmp::Reverse(scene.source_order.iter()
        .position(|k| k==source).unwrap_or_else(|| scene.source_order.len() + match source.as_str() {
            "camera"=>1,"movie"=>2,"screen"=>3,_=>0,
        })));
    let mut visible = false;
    for (key,path,r) in layers {
        let Some(feed) = monitor::surface(live,&MonitorTarget::Source(key),0) else { continue };
        let (x,y) = (layout.width as f32,layout.height as f32);
        let [a,b,c,d] = p.live_sources.get(id).and_then(|edits| edits.get(&path))
            .and_then(|v| v.rect).unwrap_or([r[0]/x,r[1]/y,r[2]/x,r[3]/y]);
        tile = tile.child(el().absolute(a*w,b*h).size(c*w,d*h).clip_rounded(0.)
            .native_surface(&feed,SurfaceFit::Fill));
        visible = true;
    }
    if visible { tile } else { tile.center().child(glyph("screen",16.,MUTED)) }
}

#[derive(Clone,Copy)]
struct Cells { columns: usize, w: f32, h: f32, large: bool, compact: bool }

fn card(s: &Studio, ids: &[String], i: usize, g: Cells, prepared: bool) -> El {
    let snap = &s.live.as_ref().unwrap().snapshot;
    let id = &ids[i];
    let active = id == &snap.project.active_scene;
    let name = &snap.project.room_scenes[id].name;
    let drag = s.scenes.drag.as_ref().filter(|d| d.0 == ids && d.1 != d.2);
    let moving = drag.is_some_and(|d| d.1 == i);
    let target = drag.is_some_and(|d| d.2 == i);
    let tint = if target || active { MINT } else if prepared { PREPARED } else { theme::SEAM };
    let selected = id.clone();
    let mut main = (if g.large { col() } else { row().items_center() })
        .gap(5.).key(format!("scene-{id}")).min_w(0.).grow(1.)
        .role("button").label(format!("Prepare {name}")).focusable(true).checked(prepared)
        .help("Click to prepare · Drag to reorder")
        .cursor(if moving { Cursor::Grabbing } else { Cursor::Grab })
        .on_press(move |s: &mut Studio| {
            if let Some(live) = &s.live {
                let from = &live.snapshot.project.active_scene;
                s.scenes.cue = (from != &selected).then(|| (from.clone(),selected.clone()));
            }
        })
        .on_drag(move |s: &mut Studio,d,_| {
            if d.cancelled() { s.scenes.drag = None; return; }
            let Some(live) = &s.live else {return};
            let current = live.snapshot.project.ordered_scenes();
            if d.phase == Phase::Down { s.scenes.drag = Some((current.clone(),i,i)); }
            let Some((before,from,to)) = &mut s.scenes.drag else {return};
            if *before != current || *from >= current.len() { s.scenes.drag = None; return; }
            *to = frame::drop_index(*from,current.len(),g.columns,g.w,g.h,d.dx,d.dy);
            if d.phase == Phase::Up {
                let (before,from,to) = s.scenes.drag.take().unwrap();
                if from != to { s.send(RoomCommand::SceneMove {before,from,to}); }
            }
        });
    if g.large {
        main = main.child(picture(s,id,g.w-10.,g.h-41.));
    } else if !g.compact && !s.compact_view(PanelId::Scenes) && g.w>=195. {
        main = main.child(picture(s,id,72.,40.));
    }
    let mut label = row().items_center().min_w(0.).gap(5.).h(24.)
        .child(title(format!("{:02}",i+1),10.,600.,MUTED))
        .child(title(name,12.,600.,if active || prepared {tint} else {TEXT}).grow(1.));
    if active || prepared {
        label = label.child(el().size(6.,6.).radius(3.).fill(color(tint)));
        if g.w>=210. && (g.large || s.compact_view(PanelId::Scenes)) {
            label = label.child(title(if active {"Program"} else {"Ready"},10.,600.,tint));
        }
    }
    if !g.large && !g.compact && ids.len()>1 { label = label.child(el().w(24.)); }
    main = main.child(if g.large {label.w(g.w-37.)} else {label.grow(1.).min_w(0.)});
    let mut shell = row().size(g.w,g.h).padding(5.).radius(frame::RADIUS).clip_rounded(frame::RADIUS)
        .fill(color(if active {0x162923} else if prepared {0x2d271e} else {theme::TRACK}))
        .hover_fill(color(theme::GRIP_HOVER)).border(if target {2.} else {1.},color(tint))
        .child(main);
    if ids.len()>1 && !g.compact {
        let key = id.clone();
        let anchor = format!("scene-options-{id}");
        let desc = format!("Delete {name}");
        shell = shell.child(tool(&anchor,"more",&format!("Options for {name}"),false,|_|{})
            .absolute(g.w-29.,(g.h-32.)/2.+if g.large {(g.h-36.)/2.} else {4.}).size(22.,22.)
            .on_press_tx(move |_:&mut Studio,tx| {
                let id = key.clone();
                tx.popup_menu(rune::PopupMenu::new().item(rune::PopupItem::new("delete",&desc)),
                    anchor.clone(),move |s:&mut Studio, pick,_| {
                        if pick==Some("delete") {s.send(RoomCommand::SceneRemove {id});}
                    });
            }).disabled(active && (snap.recording || snap.take.busy())));
    }
    if moving {shell.opacity(0.55)} else {shell}
}

pub(in crate::rune_studio) fn panel(s:&Studio,w:f32,h:f32)->El {
    let snap=&s.live.as_ref().unwrap().snapshot;
    let p=&snap.project;
    let ids=p.ordered_scenes();
    let cue=s.scenes.cue.as_ref().filter(|(from,id)| *from==p.active_scene && ids.contains(id)).map(|x|&x.1);
    let rows=s.compact_view(PanelId::Scenes);
    let compact=h<94.;
    let shelf=compact || (!rows && w>=370. && (h<255. || w>h*3.));
    let gallery=s.panel_view(PanelId::Scenes)==crate::workspace::PanelView::Gallery;
    let large=!compact && !rows && (if shelf {h>=156.} else {gallery || w>=395. || (w>=235. && h>=480.)});
    let mut cols=if rows && !shelf {1} else if shelf {ids.len().max(1)} else {((w-10.)/if gallery {260.} else {190.}).floor().clamp(1.,5.) as usize}.min(ids.len().max(1));
    // For six shots on a deep, wide shelf, prefer two balanced rows to 5 + 1.
    if !shelf && large && ids.len()==6 && (4..=5).contains(&cols) {
        let height=((w-frame::INSET*2.-2.*frame::GAP)/3.-10.)*9./16.+41.;
        if 2.*height+frame::BAR+frame::GAP<=h { cols=3; }
        else if w>=860. { cols=6; }
    }
    // Fit the whole bank on short shelves before introducing horizontal scroll.
    let available=(w-frame::INSET*2.-frame::GAP*(cols-1) as f32)/cols as f32;
    let cw=if rows && !shelf {available.floor().max(100.)} else if compact {154.} else if shelf {if large {
        ((h-92.)*16./9.+10.).min(available.floor()).clamp(122.,260.)
    } else {216.}}
        else {((w-frame::INSET*2.-frame::GAP*(cols-1) as f32)/cols as f32).floor().clamp(100.,420.)};
    // Balance a four-shot bank in a short center pane, retaining 16:9
    // previews. Below the readable card size, keep the scrolling gallery.
    let rows_of_two = gallery && !shelf && large && cols == 2 && ids.len() == 4;
    let cw = if rows_of_two {
        let half = (h - frame::BAR - 2. * frame::GAP - 12.) / 2.;
        cw.min(((half - 41.) * 16. / 9. + 10.).floor().max(178.))
    } else { cw };
    let ch=if rows && !shelf {36.} else if compact {32.} else if large {(cw-10.)*9./16.+41.} else {53.};
    let cells=Cells{columns:cols,w:cw,h:ch,compact,large};
    let mut list=if shelf {row().items_center()} else {col()};
    if rows_of_two { list = list.items_center(); }
    let mut line=row().gap(frame::GAP);
    for (i,id) in ids.iter().enumerate(){
        line=line.child(card(s,&ids,i,cells,cue==Some(id)));
        if (i+1)%cols==0 || i+1==ids.len(){
            list=list.child(line);
            line=row().gap(frame::GAP);
        }
    }
    let mut bar=row().h(if compact {32.} else {frame::BAR}).items_center().gap(5.).px(if compact {0.} else {frame::INSET});
    if w>425. && !compact {
        bar=bar.child(title(if s.header_label(PanelId::Scenes) {"Scenes"} else {"Next"},11.,600.,MUTED))
            .child(title(cue.map(|id|p.room_scenes[id].name.as_str()).unwrap_or("Select a scene"),12.,600.,if cue.is_some(){PREPARED}else{MUTED}).grow(1.));
    }
    let ms=s.scenes.mix_ms;
    let choice=frame::segments()
        .child(button("scenes-cut","Cut",ms==0,|s|s.scenes.mix_ms=0).h(23.).px(6.))
        .child(button("scenes-mix","Mix",ms>0,|s|s.scenes.mix_ms=500).h(23.).px(6.));
    bar=bar.child(choice);
    if ms>0 {
        bar=bar.child(button("scenes-duration",format!("{:.2}s",ms as f32/1000.),false,|s|
            s.scenes.mix_ms=match s.scenes.mix_ms {250=>500,500=>1000,_=>250}).h(24.).px(4.).help("Cycle mix duration"));
    }
    bar=bar.child(button("scenes-take","Take",false,take).h(26.).px(7.)
        .fill(color(if cue.is_some(){0x205643}else{SURFACE})).disabled(cue.is_none() || snap.edit_on_output))
        .child(el().grow(1.).max_w(3.)).child(list_add(PanelId::Scenes));
    let list=list.gap(frame::GAP).min_w(0.).min_h(0.);
    if compact {return row().w_full().min_w(0.).items_center().child(list).child(bar).scroll_x();}
    let body=col().key("scene-deck").w_full().h_full().min_w(0.).min_h(0.)
        .child(bar.scroll_x()).child(if shelf {
            list.px(frame::INSET).h(0.).grow(1.).scroll_x()
        } else {
            list.px(frame::INSET).h(0.).grow(1.).scroll(Default::default())
        });
    body
}

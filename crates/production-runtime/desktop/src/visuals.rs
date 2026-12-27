//! Immutable native visual preparation. Rasterization/upload happens on the
//! control worker; render/audio only reads typed records and retained textures.
/// Both descriptors identify the portable system UI face in native playback.
pub(crate) const DEFAULT_SYSTEM_FONT: &str = "0000000000000000000000000000000000000000000000000000000000000000";
pub(crate) fn is_system_font(hash: &str) -> bool {
    hash == DEFAULT_SYSTEM_FONT || hash == "de6b5f13575bf711d64495f34b9248020c7fc281d0d56f3bf768d7c8fa363530"
}

use crate::{
    model::{CanvasTransform, RoomProject, SetCamera, StageLook, STAGE_LOOK_HOME},
    platform::{Draw, Frame, TextCache, TextSpec},
    speaker_split::{Region, CENTER},
};
use anyhow::{bail, Result};
use producer_native_media::boundary::OutputSize;
use producer_production_contract::{GraphInput, GraphPass, Fit, Ink, Paint, Property, TextAlign};
use producer_production_core::compile::{CompactValue, Plan, Sample};
use sha2::{Digest, Sha256};
use std::{ffi::CString, sync::Arc};

pub const MAX_DRAWS: usize = 1024;
mod controller;
mod liveness;
// Budget for intermediate color, layer and depth surfaces per output. An
// eight-pass 1080p graph also needs space for its layer textures.
const MAX_GRAPH_SURFACE_PIXELS: u64 = 32 * 1024 * 1024;
pub struct VisualCache {
    root: std::path::PathBuf,
    entries: std::collections::VecDeque<(String, Arc<Visuals>)>,
    profile_labels: bool,
    graph_pixel_limit: u64,
}
impl VisualCache {
    pub fn new(root: &std::path::Path) -> Self {
        Self { root: root.to_owned(), entries: Default::default(), profile_labels: false, graph_pixel_limit: MAX_GRAPH_SURFACE_PIXELS }
    }

    pub(crate) fn for_inspection(root: &std::path::Path) -> Self {
        Self { profile_labels: true, ..Self::new(root) }
    }

    // Only the disposable offline renderer gets up to eight UHD surfaces per
    // orientation, including layers and depth. The live budget is unchanged.
    pub(crate) fn for_uhd_inspection(root: &std::path::Path) -> Self {
        Self { graph_pixel_limit: 8 * 3840 * 2160, ..Self::for_inspection(root) }
    }

    pub fn merge_warmed(&mut self, cache: Self) {
        for entry in cache.entries {
            if !self.entries.iter().any(|(key, _)| key == &entry.0) {
                // Keep the active layout at the head of the cache.
                self.entries.insert(self.entries.len().min(1), entry);
                self.entries.truncate(3);
            }
        }
    }

    pub fn prepare(&mut self, project: &RoomProject, plan: &Plan) -> Result<Arc<Visuals>> {
        self.prepare_layout(project, plan, true)
    }

    fn prepare_layout(&mut self, project: &RoomProject, plan: &Plan, follow_segment: bool) -> Result<Arc<Visuals>> {
        let pair = project.output_layout_pair();
        let host_shots = follow_segment && project.supports_host_shots();
        let schedule = if follow_segment && project.rendering_show && project.shot_override.is_none() {
            project.active_segment()?.filter(|s| !s.layout_changes.is_empty())
        } else { None };
        // Editorial cuts and panel changes do not invalidate static text or
        // surface resources. Node indices are included because render records
        // index the plan, rather than looking up string paths every frame.
        let prefixes=project.output_layouts().map(|(id,_)| format!("sets/{}/layouts/{id}/",project.scene));
        let selected: Vec<_> = plan
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| prefixes.iter().any(|p| n.path.starts_with(p)))
            .collect();
        let targets: Vec<_> = plan.sequences["main"]
            .tracks
            .iter()
            .map(|t| &plan.targets[t.target])
            
            .collect();
        let set = project.production.sets.get(&project.scene)
            .ok_or_else(|| anyhow::anyhow!("Set unavailable for output"))?;
        let layout_info = project.output_layouts().map(|(name, size)| {
            let layout = &set.layouts[name];
            (name, size, layout.width, layout.height, set.output_graphs.get(name))
        });
        let mut graph_ids = std::collections::BTreeSet::new();
        for (_, _, _, _, graph) in &layout_info {
            graph_ids.extend(graph.iter().copied());
        }
        for (_, node) in &selected {
            if let Some(Paint::Graph { graph }) = node.style.as_ref().and_then(|s| s.fill.as_ref()) {
                graph_ids.insert(graph);
            }
        }
        let graphs: std::collections::BTreeMap<_, _> = graph_ids.into_iter()
            .map(|name| (name, &set.graphs[name])).collect();
        let graph_fields = graphs.values().flat_map(|g| &g.passes).any(|pass|
            matches!(pass, GraphPass::Fragment { fields, .. } if fields.iter().flatten()
                .any(|id| !set.controller.fields.contains_key(id))));
        let fields = if graph_fields
            || selected.iter().any(|(_, node)| {
                node.style
                    .as_ref()
                    .and_then(|s| s.text.as_ref())
                    .is_some_and(|t| t.field.as_deref().is_some_and(|f| f != "dj-track"))
            }) {
            crate::weather::fields(&self.root)?
        } else {
            Default::default()
        };
        let weather_desk = project.production.sets.get(&project.scene)
            .is_some_and(|set| set.theme.contains_key("weather-desk"));
        // Device names and primary bindings do not affect GPU resources.
        // In a set with authored guest layouts, solo layouts intentionally omit the guest.
        let prefix = format!("sets/{}/layouts/", project.scene);
        let places_guest = plan.nodes.iter().any(|node|
            node.source.as_deref() == Some("rtc-guest") && node.path.starts_with(&prefix))
            || project.production.sets.get(&project.scene).is_some_and(|set|
                set.graphs.values().flat_map(|graph| &graph.passes).any(|pass|
                    pass.inputs().iter().any(|input| matches!(input, GraphInput::Source { id } if id == "rtc-guest"))));
        let camera_slots: Vec<_> = project.inputs.iter()
            .filter(|(id, binding)| id.as_str() != "camera" && binding.kind == "camera")
            .map(|(id, binding)| (id, binding.slot))
            .collect();
        let key = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&((&project.scene, crate::authored_set::motion::digest(project)), host_shots.then_some(&plan.digest), schedule.map(|s| (&s.layout_changes, &plan.digest)), layout_info, (&graphs, &set.controller, &set.camera_roles, set.canvas_fit, crate::headline::visible(set), project.rendering_show), weather_desk, places_guest, selected, targets, camera_slots, project.rtc_video_slot(), &project.production.assets, &fields))?)
        );
        if let Some(index) = self.entries.iter().position(|(cached, _)| cached == &key) {
            let prepared = self.entries[index].1.with_controls(project)?;
            self.entries.remove(index);
            self.entries.push_front((key, prepared.clone()));
            return Ok(prepared);
        }
        let mut prepared = Visuals::prepare(&self.root, project, plan, &fields, places_guest, self.profile_labels, self.graph_pixel_limit)?;
        if let Some(segment) = schedule {
            let mut pairs = std::collections::BTreeMap::new();
            for change in &segment.layout_changes {
                let next = if change.landscape == pair.landscape && change.vertical == pair.vertical {
                    None
                } else {
                    let key = (change.landscape.as_str(), change.vertical.as_str());
                    if !pairs.contains_key(&key) {
                        anyhow::ensure!(pairs.len() < 16, "Native output supports 16 distinct scheduled layout pairs per segment");
                        let mut alternate = project.clone();
                        alternate.mounted_set = Some(project.scene.clone());
                        alternate.mounted_layout = Some(crate::model::SetLayoutPair {
                            landscape: change.landscape.clone(), vertical: change.vertical.clone(),
                        });
                        pairs.insert(key, self.prepare_layout(&alternate, plan, false)?);
                    }
                    pairs.get(&key).cloned()
                };
                prepared.schedule.push((change.at, next));
            }
        }
        if host_shots {
            let mut alternate = project.clone();
            let mut prepare_host = |host: &str| -> Result<Option<Arc<Visuals>>> {
                let pair = crate::model::SetLayoutPair { landscape: format!("focus-{host}-landscape"), vertical: format!("focus-{host}-vertical") };
                if !pair.exists_in(&project.production.sets[&project.scene]) { return Ok(None); }
                alternate.mounted_layout = Some(pair);
                self.prepare_layout(&alternate, plan, false).map(Some)
            };
            prepared.host_shots = [prepare_host("shaan")?, prepare_host("sam")?];
        }
        let prepared = Arc::new(prepared);
        self.entries.push_front((key, prepared.clone()));
        self.entries.truncate(3);
        Ok(prepared)
    }
}
#[derive(Clone, Copy)]
struct PodcastPanel {
    side: usize,
    caption: bool,
}

impl PodcastPanel {
    fn for_node(key: &str) -> Option<Self> {
        let (name, part) = key.rsplit('/').next()?.split_once('-').unwrap_or((key.rsplit('/').next()?, ""));
        let side = match name { "host" => 0, "cohost" => 1, _ => return None };
        let caption = match part {
            "" | "backdrop" | "portrait" => false,
            "accent" | "name" | "nameplate" => true,
            _ => return None,
        };
        Some(Self { side, caption })
    }
}

struct PodcastPair {
    rects: [[f32; 4]; 2],
    slots: [Option<usize>; 2],
}

impl PodcastPair {
    fn solo(&self, available: impl Fn(usize) -> bool) -> Option<usize> {
        match self.slots.map(|slot| slot.is_some_and(&available)) {
            [true, false] => Some(0),
            [false, true] => Some(1),
            _ => None,
        }
    }

    fn reframe(&self, draw: &mut Draw, panel: PodcastPanel, inset: f32) {
        let [a,b] = self.rects;
        let left = a[0].min(b[0]);
        let top = a[1].min(b[1]);
        let right = (a[0]+a[2]).max(b[0]+b[2]);
        let bottom = (a[1]+a[3]).max(b[1]+b[3]) - inset * 0.18;
        let top = top + inset * 0.82;
        if panel.caption {
            let original = self.rects[panel.side];
            draw.rect[0] += left - original[0];
            draw.rect[1] += bottom - (original[1] + original[3]);
        } else {
            draw.rect = [left, top, right-left, bottom-top];
        }
    }
}

mod camera;
mod sheet;
pub(crate) use camera::{camera_mix, CameraSlew};
struct Element {
    sheet: Option<sheet::Sheet>,
    source_path: Option<Arc<str>>,
    cue: Option<String>,
    solo_headline: Option<(u32, u32)>,
    podcast_panel: Option<PodcastPanel>,
    key: String,
    wave_border: bool,
    framing_subject: Option<crate::model::MfmSubject>,
    zoom_role: Option<(String, u16)>,
    live_host_camera: bool,
    speaker_region: Option<Region>,
    depth: usize,
    tracks: Vec<(usize, Property)>,
    node: usize,
    fill: Option<Draw>,
    content: Option<Draw>,
}
pub struct Visuals {
    pub text: TextCache,
    pub host_shots: [Option<Arc<Visuals>>; 2],
    // None reuses the opening pair without introducing an Arc cycle.
    schedule: Vec<(producer_production_contract::Time, Option<Arc<Visuals>>)> ,
    bindings: Vec<controller::Binding>,
    shared: Arc<LayoutData>,
}
impl std::ops::Deref for Visuals {
    type Target = LayoutData;
    fn deref(&self) -> &Self::Target { &self.shared }
}

/// Layout assets are immutable and shared across every drag sample.
pub struct LayoutData {
    pub guest_path: [Arc<str>; 2],
    cue_inputs: std::collections::BTreeMap<String, u16>,
    podcast_pair: [Option<PodcastPair>; 2],
    pub pair: crate::model::SetLayoutPair,
    outputs: [Vec<Element>; 2],
    viewport: [CanvasTransform; 2],
    terminal: [Option<Draw>; 2],
    guest_slots: [[bool; 2]; 2],
    /// Studio inputs explicitly selected for a following role on this layout pair.
    pub(crate) role_inputs: [bool; 4],
    pub places_guest: bool,
    speaker_split: bool,
    pub(crate) resonance: Option<crate::render_graph::resonance::Controls>,
    pub(crate) motion_scene: Option<crate::render_graph::procedural::Scene>,
    pub(crate) motion_badge: Option<crate::authored_set::motion::Track>,
    pub(crate) pass_labels: Vec<String>,
}
fn ink(i: &Ink) -> [f32; 4] {
    let n = u32::from_str_radix(&i.color[1..], 16).expect("validated ink");
    [
        ((n >> 16) & 255) as f32 / 255.,
        ((n >> 8) & 255) as f32 / 255.,
        (n & 255) as f32 / 255.,
        i.opacity as f32,
    ]
}
fn image_slot(
    root: &std::path::Path,
    project: &RoomProject,
    asset: &str,
    slots: &mut std::collections::HashMap<String, (u32, u32, u32)>,
    images: &mut Vec<image::RgbaImage>,
    specs: &mut Vec<TextSpec>,
    pixels: &mut u64,
) -> Result<(u32, u32, u32)> {
    let digest = &project.production.assets[asset].hash;
    if let Some(&entry) = slots.get(digest) {
        return Ok(entry);
    }
    let path = root.join("assets").join(format!("{digest}.png"));
    let file = std::fs::File::open(path)?;
    use std::io::Read;
    let mut bytes = Vec::new();
    file.take(16 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
    anyhow::ensure!(
        bytes.len() <= 16 * 1024 * 1024 && format!("{:x}", Sha256::digest(&bytes)) == *digest,
        "Image asset digest or size mismatch"
    );
    let reader =
        image::ImageReader::with_format(std::io::Cursor::new(&bytes), image::ImageFormat::Png);
    let (w, h) = reader.into_dimensions()?;
    *pixels += u64::from(w) * u64::from(h);
    anyhow::ensure!(
        w <= 4096 && h <= 4096 && *pixels <= 8_388_608 && specs.len() < 128,
        "Image exceeds visual texture budget"
    );
    let rgba = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)?.into_rgba8();
    let entry = (specs.len() as u32, w, h);
    specs.push(TextSpec {
        rgba: rgba.as_ptr(),
        value: std::ptr::null(),
        width: w,
        height: h,
        font_size: 0.,
        weight: 0,
        align: 0,
        single_line: 0,
    });
    images.push(rgba);
    slots.insert(digest.clone(), entry);
    Ok(entry)
}

/// An authored camera can exist before a device is connected. Leave its surface
/// empty until that input owns a slot, including when the guest is already live.
pub(crate) fn live_slot(project: &RoomProject, source: &str) -> Result<Option<u32>> {
    use producer_production_contract::{Role, Source};
    Ok(match source {
        "camera" => Some(0),
        "screen" => Some(1),
        "movie" => Some(2),
        "take" => Some(3),
        id if crate::model::GUEST_SOURCES.contains(&id) => crate::model::GUEST_SOURCES.iter()
            .position(|&source| source == id)
            .and_then(|index| project.guest_video_slots()[index])
            .map(|slot| slot as u32),
        _ if matches!(project.production.sources.get(source), Some(Source::Live { role: Role::HostCamera })) =>
            project.inputs.get(source).map(|binding| binding.slot),
        _ => bail!("Unavailable visual source: {source}"),
    })
}
impl Visuals {
    pub fn at(self: &Arc<Self>, time: producer_production_contract::Time) -> &Arc<Self> {
        let end = self.schedule.partition_point(|(at, _)| *at <= time);
        self.schedule[..end].last().and_then(|(_, pair)| pair.as_ref()).unwrap_or(self)
    }
    pub fn has_guest_slot(&self, output: usize) -> bool { self.guest_slots[output][0] }
    pub fn browser_guest_slots(&self) -> [bool; 2] {
        std::array::from_fn(|index| self.guest_slots.iter().any(|output| output[index]))
    }
    pub fn has_speaker_split(&self) -> bool { self.speaker_split }
    fn prepare(root: &std::path::Path, project: &RoomProject, plan: &Plan, fields: &crate::weather::Fields, places_guest: bool, profile_labels: bool, graph_pixel_limit: u64) -> Result<Self> {
        let weather_desk = project.production.sets.get(&project.scene)
            .is_some_and(|set| set.theme.contains_key("weather-desk"));
        let mut cue_inputs = std::collections::BTreeMap::<String, u16>::new();
        let mut programs = std::collections::HashMap::new();
        let mut graph_specs = Vec::<crate::platform::GraphSpec>::new();
        let mut clips = crate::glb::ClipArena::default();
        let mut bindings = Vec::new();
        let mut pass_labels = Vec::new();
        let mut terminal = [None; 2];
        let mut viewport = [CanvasTransform::IDENTITY; 2];
        let mut guest_slots = [[false; 2]; 2];
        let mut role_inputs = [false; 4];
        let mut speaker_split = false;
        let output_pair = project.output_layout_pair();
        let mut outputs: [Vec<Element>; 2] = std::array::from_fn(|_| Vec::new());
        let mut strings = Vec::<CString>::new();
        let mut specs = Vec::<TextSpec>::new();
        let mut pixels = 0u64;
        let mut images = Vec::<image::RgbaImage>::new();
        let mut image_slots = std::collections::HashMap::new();
        for (out, (name, size)) in project.output_layouts()
        .into_iter()
        .enumerate()
        {
            let prefix = format!("sets/{}/layouts/{name}/", project.scene);
            let mut count = 0;
            let set=project.production.sets.get(&project.scene).ok_or_else(||anyhow::anyhow!("Set unavailable for output"))?;
            viewport[out] = project.canvas.transform(set, &set.layouts[name]);
            let groups: std::collections::BTreeMap<_,_>=set.layouts.get(name).into_iter().flat_map(|layout|layout.root.children.iter()).enumerate().map(|(i,n)|(n.id.as_str(),i as u32+1)).collect();
            let mut jobs=Vec::new();
            let mut graph_pixels=0u64;
            for (index, n) in plan
                .nodes
                .iter()
                .enumerate()
                .filter(|(_, n)| n.path.starts_with(&prefix))
            {
                let tracks: Vec<_> = plan.sequences["main"].tracks.iter().enumerate().filter_map(|(slot, track)| {
                    let target = &plan.targets[track.target];
                    (target.path == n.path).then_some((slot, target.property))
                }).collect();
                let depth = n.path[prefix.len()..].bytes().filter(|&b| b == b'/').count();
                if depth > producer_production_contract::SPATIAL_DEPTH { bail!("Visual hierarchy too deep"); }
                let parent_prefix = format!("{}/", n.path);
                for property in n.bound.iter().map(|(p, _)| p).chain(tracks.iter().map(|(_, p)| p)) {
                    match property {
                        Property::TranslateX | Property::TranslateY | Property::Rotation | Property::Scale | Property::Visibility => {},
                        Property::Opacity if !plan.nodes.iter().any(|child| child.path.starts_with(&parent_prefix)) => {},
                        _ => bail!("Unsupported native animation at {}: {property:?}", n.path),
                    }
                }
                // The headline occupies a fixed region in the output graph's
                // text atlas. Preserve that UV region at every target size.
                let (width, height) = if depth == 1 && n.path.ends_with("/headline")
                    && set.canvas_fit == producer_production_contract::CanvasFit::Reflow
                    && crate::headline::supports(set, name)
                {
                    (set.layouts[name].width, set.layouts[name].height)
                } else {
                    (size.width, size.height)
                };
                let frame = viewport[out].rect(n.frame);
                let rect = [
                    frame.x as f32 / width as f32,
                    frame.y as f32 / height as f32,
                    frame.width as f32 / width as f32,
                    frame.height as f32 / height as f32,
                ];
                let mut base = Draw::solid(rect, [0.; 4]);
                base.group=n.path[prefix.len()..].split('/').nth(1).and_then(|n|groups.get(n)).copied().unwrap_or(0);
                base.metrics = [0., n.frame.width as f32, n.frame.height as f32, 0.];
                let mut fill = None;
                let mut sheet = None;
                if let Some(style) = &n.style {
                    base.metrics[0] = style.radius as f32;
                    base.surface[1] = style.grain as f32;
                    if let Some(border) = &style.border {
                        base.border = ink(&border.ink);
                        base.metrics[3] = border.width as f32;
                    }
                    if let Some(paint) = &style.fill {
                        match paint {
                            Paint::Graph {graph} => {
                                jobs.push((Some(outputs[out].len()),graph.as_str(),n.frame.width.ceil() as u32,n.frame.height.ceil() as u32));
                                base.kind=4;
                            }
                            Paint::Contours { ink: color, width, period } => {
                                base.color = ink(color);
                                base.material = [3., *width as f32, *period as f32, 0.];
                            }
                            // Previously authored Atmosphere rooms reference this exact generated foil.
                            Paint::Image { asset, .. } if weather_desk && asset == "contour-foil"
                                && project.production.assets[asset].hash == "9e8e67a0d7bc82fef4d42b38411cb4e11b3061be05235bc7ddfa924f1e78f31d" => {
                                base.color = [215./255., 184./255., 128./255., 0.51];
                                base.material = [3., 1.6, 14., 0.];
                            }
                            Paint::FrameSheet { asset, vertical, columns, frames, fps, looping } => {
                                let id = if out == 1 { vertical.as_ref().unwrap_or(asset) } else { asset };
                                let (slot,w,h) = image_slot(root,project,id,&mut image_slots,&mut images,&mut specs,&mut pixels)?;
                                sheet = Some(sheet::Sheet::new(w,h,*columns,*frames,*fps,*looping)?);
                                base.kind = 3;
                                base.source = slot;
                            }
                            Paint::Image { asset, fit } => {
                                let (slot,w,h)=image_slot(root,project,asset,&mut image_slots,&mut images,&mut specs,&mut pixels)?;
                                base.kind = 3;
                                base.source = slot;
                                fit_source(&mut base,Some(*fit),w as usize,h as usize,size);
                            }
                            Paint::Solid { ink: i } => {
                                base.color = ink(i);
                                base.color_to = base.color;
                            }
                            Paint::Linear { from, to, angle } => {
                                base.color = ink(from);
                                base.color_to = ink(to);
                                base.surface[0] = (*angle as f32).to_radians();
                            }
                            Paint::Veil {
                                from,
                                to,
                                glow,
                                cell,
                                motion,
                            } => {
                                base.color = ink(from);
                                base.color_to = ink(to);
                                base.accent = ink(glow);
                                base.material = [1., *cell as f32, *motion as f32, 0.];
                            }
                        }
                    }
                    if style.fill.is_some() || style.border.is_some() {
                        fill = Some(base);
                    }
                }
                let mut solo_headline = None;
                let mut content = None;
                if let Some(text) = &n.text {
                    // The current adapter has one explicit portable system-font
                    // asset. Other fonts must gain a real loader, never silently substitute.
                    if !n.font.as_deref().is_some_and(is_system_font) {
                        bail!("Native text requires the qualified system-font asset");
                    }
                    let (w, h) = (n.frame.width.ceil() as u32, n.frame.height.ceil() as u32);
                    let style = n.style.as_ref().and_then(|s| s.text.as_ref());
                    let name = style.and_then(|s| s.field.as_ref());
                    let mut d = Draw::solid(rect, style.map_or([1.; 4], |s| ink(&s.ink)));
                    d.metrics = [0., w as f32, h as f32, 0.];
                    d.group = base.group;
                    d.kind = 2;
                    if name.is_some_and(|key| key == "dj-track") {
                        d.source = u32::MAX;
                    } else {
                        pixels += w as u64 * h as u64;
                        if specs.len() >= 128 || pixels > 8_388_608 || w > 4096 || h > 4096 {
                            bail!("Native text cache budget exceeded; working output retained");
                        }
                        let value = name.and_then(|k| fields.get(k)).unwrap_or(text);
                        // A saved Brand Review tile can contain a wide count such as
                        // "👁️ 146.2K". Fit its footer as one line in the existing frame.
                        let grid_stat = n.path.rsplit_once("/tiktok-review-grid/review-grid-")
                            .or_else(|| n.path.rsplit_once("/aic-brand-review-profile/review-grid-"))
                            .is_some_and(|(_, field)| field.starts_with("views-")
                                || field.starts_with("reactions-") || field.starts_with("actions-"));
                        let font_size = style.map_or(48., |s| s.font_size);
                        let question_size = crate::aic_layout::question_font_size(
                            &n.path, value, font_size, w as f64, h as f64,
                        )?;
                        strings.push(CString::new(value.as_str())?);
                        d.source = specs.len() as u32;
                        specs.push(TextSpec {
                            rgba: std::ptr::null(),
                            value: strings.last().unwrap().as_ptr(),
                            width: w,
                            height: h,
                            font_size: question_size.unwrap_or(font_size) as f32,
                            weight: style.map_or(600, |s| s.weight as u32),
                            // Field-bound titles use the authored height for multiline copy.
                            single_line: u32::from(question_size.is_some() || grid_stat || style.is_some_and(|s|
                                name.is_some() && (h as f64) < 2. * s.font_size)),
                            align: style.map_or(0, |s| match s.align {
                                TextAlign::Left => 0,
                                TextAlign::Center => 1,
                                TextAlign::Right => 2,
                            }),
                        });
                        if out == 1 && name.is_some() && n.path.ends_with("/episode-topic")
                            && (project.scene == "useful-information" || project.scene.starts_with("useful-information-copy"))
                            && project.output_layout_pair().vertical == "vertical" {
                            let font_size = specs.last().unwrap().font_size * 1.60;
                            let height = (font_size * 2.65).ceil() as u32;
                            pixels += u64::from(w) * u64::from(height);
                            if specs.len() >= 128 || pixels > 8_388_608 || height > 4096 {
                                bail!("Native text cache budget exceeded; working output retained");
                            }
                            solo_headline = Some((specs.len() as u32, height));
                            specs.push(TextSpec {
                                rgba: std::ptr::null(), value: strings.last().unwrap().as_ptr(),
                                width: w, height, font_size, weight: style.map_or(700, |s| s.weight as u32),
                                align: specs.last().unwrap().align, single_line: 0,
                            });
                        }
                    }
                    content = Some(d);
                } else if let Some(source) = &n.source {
                    if let Some(index) = crate::model::GUEST_SOURCES.iter().position(|&id| id == source) {
                        guest_slots[out][index] = true;
                    }
                    if let Some(slot) = live_slot(project, source)? {
                        let mut d = base;
                        d.kind = 1;
                        d.source = slot;
                        d.surface[1] = 0.; // Grain belongs to authored surfaces, never raw video.
                        content = Some(d);
                    }
                }
                let wave_border = weather_desk && is_presenter_edge(&n.path);
                let key = &n.path[prefix.len()..];
                let speaker_region = Region::from_path(key);
                speaker_split |= speaker_region.is_some();
                count += usize::from(fill.is_some()) + usize::from(content.is_some());
                if count > MAX_DRAWS {
                    bail!("Native visual draw budget exceeded; working output retained");
                }
                let framing_subject = if project.scene == "my-first-million" {
                    use crate::model::MfmSubject;
                    n.source.as_ref().and_then(|_| MfmSubject::from_slot(key.rsplit('/').next()?)).or_else(|| {
                        match n.style.as_ref()?.fill.as_ref()? {
                            Paint::Image { asset, .. } if asset == "my-first-million-shaan" => Some(MfmSubject::Shaan),
                            Paint::Image { asset, .. } if asset == "my-first-million-sam" => Some(MfmSubject::Sam),
                            _ => None,
                        }
                    })
                } else { None };
                let camera_role = set.camera_role_for_path(key);
                if camera_role.is_some_and(|(_, role)| role.follow_camera) {
                    if let Some(draw) = content.as_ref().filter(|d| d.kind == 1) {
                        if let Some(slot) = role_inputs.get_mut(draw.source as usize) {
                            *slot = true;
                        }
                    }
                }
                let mut parts = key.split('/').skip(1);
                let cue = if parts.next() == Some("show-cues") {
                    parts.next().and_then(|id| {
                        if n.source.is_some() {
                            let bit = content.as_ref().filter(|d| d.kind == 1 && d.source < 8)
                                .map_or(1 << 8, |d| 1u16 << d.source);
                            *cue_inputs.entry(id.to_owned()).or_default() |= bit;
                        }
                        parts.next().is_none().then(|| id.to_owned())
                    })
                } else { None };
                outputs[out].push(Element {
                    sheet,
                    source_path: n.source.as_ref().map(|source| format!("{out}/{}/{source}", n.path).into()),
                    cue,
                    solo_headline, podcast_panel: PodcastPanel::for_node(key),
                    framing_subject,
                    live_host_camera: camera_role.map_or_else(
                        || project.rendering_show && matches!(key.rsplit('/').next(), Some("host" | "host-camera")),
                        |(_, role)| role.follow_camera,
                    )
                        && n.source.as_ref().is_some_and(|id| id == "camera"
                            || project.inputs.get(id).is_some_and(|binding| binding.kind == "camera")),
                    zoom_role: camera_role.filter(|(_, role)| role.adjustable_zoom).map(|(id, role)| (id.clone(), role.default_zoom(&output_pair.vertical))),
                    key: key.to_owned(), wave_border, speaker_region, node: index, depth, tracks,
                    fill,
                    content,
                });
            }
            if let Some(graph) = set.output_graphs.get(name).filter(|id| !set.graphs[*id].is_composite()) {
                anyhow::ensure!(count < MAX_DRAWS, "no room for output graph");
                jobs.push((None, graph.as_str(), size.width, size.height));
            }
            for (element, graph, width, height) in jobs {
                let definition = &set.graphs[graph];
                let first = graph_specs.len();
                anyhow::ensure!(
                    width > 0 && height > 0 && width <= 4096 && height <= 4096,
                    "invalid graph surface size at {}",
                    graph
                );
                let live = liveness::required(&definition.passes);
                let pass_count = live.iter().filter(|&&needed| needed).count();
                graph_pixels += u64::from(width) * u64::from(height) * pass_count as u64;
                anyhow::ensure!(
                    graph_pixels <= graph_pixel_limit && first + pass_count <= 64,
                    "graph target budget exceeded at {}",
                    graph
                );
                let mut layers = std::collections::BTreeMap::<u64, i32>::new();
                let mut produced = std::collections::HashMap::new();
                for (pass, needed) in definition.passes.iter().zip(live) {
                    if !needed { continue; }
                    let inputs=pass.inputs();
                    let (id, geometry, source, entry, mut params) = match pass {
                        GraphPass::Composite { .. } => bail!("composite must be a terminal layout graph"),
                        GraphPass::Geometry { id,scene,.. } => {
                            graph_pixels += u64::from(width) * u64::from(height);
                            anyhow::ensure!(graph_pixels <= graph_pixel_limit,"geometry depth target exceeds graph budget");
                            strings.push(CString::new(crate::glb::prepare(root, scene, &mut clips)?)?);
                            (id,strings.last().unwrap().as_ptr(),c_geometry_shader(),std::ptr::null(),[0.;4])
                        }
                        GraphPass::Fragment {id,shader,params,fields:bindings,..} => {
                            let params=std::array::from_fn(|i| bindings[i].as_ref()
                                .and_then(|key|fields.get(key)).and_then(|v|v.parse::<f32>().ok())
                                .filter(|v|v.is_finite()).unwrap_or(params[i]));
                            let key=(shader.as_str(),inputs.len());
                            if !programs.contains_key(&key) {
                                programs.insert(key,crate::render_graph::compile(shader,inputs.len())
                                    .map_err(|e|anyhow::anyhow!("{graph}/{id}: {e}"))?);
                            }
                            let program=&programs[&key];
                            (id,std::ptr::null(),program.source.as_ptr(),program.entry.as_ptr(),params)
                        }
                    };
                    let mut reads = [-1; 2];
                    for (index, input) in inputs.iter().enumerate() {
                        if matches!(input, GraphInput::Pass { .. }) && !liveness::reads(pass, index) {
                            continue;
                        }
                        reads[index] = match input {
                            GraphInput::Layers { nodes } => {
                                anyhow::ensure!(
                                    element.is_none(),
                                    "layer input requires a layout output graph"
                                );
                                let mask =
                                    nodes.iter().try_fold(0u64, |mask, id| -> Result<u64> {
                                        let slot = *groups
                                            .get(id.as_str())
                                            .ok_or_else(|| anyhow::anyhow!("unknown layer {id}"))?;
                                        Ok(mask
                                            | 1u64.checked_shl(slot).ok_or_else(|| {
                                                anyhow::anyhow!("layer mask exceeds 63 branches")
                                            })?)
                                    })?;
                                if let Some(index) = layers.get(&mask) {
                                    136 + *index
                                } else {
                                    graph_pixels += u64::from(width) * u64::from(height);
                                    anyhow::ensure!(
                                        graph_pixels <= graph_pixel_limit && graph_specs.len() < 64,
                                        "output graph exceeds texture budget"
                                    );
                                    let index = graph_specs.len() as i32;
                                    if profile_labels { pass_labels.push(format!("{graph}/{id}/layers[{}]", nodes.join(","))); }
                                    graph_specs.push(crate::platform::GraphSpec {
                                        geometry: std::ptr::null(),
                                        source: std::ptr::null(),
                                        entry: std::ptr::null(),
                                        width,
                                        height,
                                        inputs: [-1; 2],
                                        params: [0.; 4],
                                        groups: mask, clips: std::ptr::null(), clip_count: 0,
                                    });
                                    layers.insert(mask, index);
                                    136 + index
                                }
                            }
                            GraphInput::Source { id } => {
                                if let Some(index) = crate::model::GUEST_SOURCES.iter().position(|&source| source == id) {
                                    guest_slots[out][index] = true;
                                }
                                live_slot(project, id)?.map_or(-1, |slot| slot as i32)
                            }
                            GraphInput::Image { asset } => {
                                let image = image_slot(
                                    root,
                                    project,
                                    asset,
                                    &mut image_slots,
                                    &mut images,
                                    &mut specs,
                                    &mut pixels,
                                )?
                                .0 as i32;
                                // -1 is unbound. Encode the fallback slot on this
                                // input only, even if other assets share its digest.
                                if asset == "audience-seat" { -2 - image } else { 8 + image }
                            }
                            GraphInput::Pass { id } => 136 + produced[id],
                        };
                    }
                    anyhow::ensure!(graph_specs.len() < 64, "too many native graph targets");
                    if let GraphPass::Fragment { fields, .. } = pass {
                        if let Some(bound) = controller::Binding::new(project, graph_specs.len() as u32, fields, params) {
                            params = bound.values;
                            bindings.push(bound);
                        }
                    }
                    produced.insert(id.clone(), graph_specs.len() as i32);
                    if profile_labels { pass_labels.push(format!("{graph}/{id}")); }
                    graph_specs.push(crate::platform::GraphSpec {
                        geometry, source, entry,
                        width,
                        height,
                        inputs: reads,
                        params,
                        groups: 0, clips: std::ptr::null(), clip_count: 0,
                    });
                }
                let mut marker = Draw::solid([0., 0., 1., 1.], [0.; 4]);
                let base = if let Some(index) = element {
                    outputs[out][index].fill.as_mut().expect("graph fill")
                } else {
                    &mut marker
                };
                base.kind = if element.is_some() { 4 } else { 5 };
                use producer_production_contract::GraphClock;
                base.accent[0] = match definition.clock {
                    GraphClock::Live => 0.,
                    GraphClock::Timeline => 1.,
                    GraphClock::Layout => 2.,
                };
                base.source = (graph_specs.len() - 1) as u32;
                base.reserved = first as u32;
                if element.is_none() {
                    marker.opacity = f32::from(crate::headline::visible(set));
                    // An explicit graph may predate the global cue branch. Composite it
                    // over the result only when the graph does not already sample it.
                    if let Some(&slot) = groups.get("show-cues") {
                        let bit = 1u64.checked_shl(slot).ok_or_else(|| anyhow::anyhow!("cue layer exceeds graph mask"))?;
                        if !layers.keys().any(|mask| mask & bit != 0) {
                            marker.group = slot;
                        }
                    }
                    terminal[out] = Some(marker);
                }
            }
        }
        let pair = project.output_layout_pair();
        let podcast_pair = std::array::from_fn(|out| {
            if !(project.scene == "useful-information" || project.scene.starts_with("useful-information-copy"))
                || pair.landscape != "landscape" || pair.vertical != "vertical" { return None; }
            let find = |name: &str| outputs[out].iter().find(|entry| entry.key.rsplit('/').next() == Some(name));
            let rects = [find("host-backdrop")?.fill?.rect, find("cohost-backdrop")?.fill?.rect];
            let slots = [find("host")?,find("cohost")?].map(|entry| entry.content.filter(|d| d.kind == 1).map(|d| d.source as usize));
            Some(PodcastPair { rects, slots })
        });
        let clip_views = clips.views();
        for spec in &mut graph_specs {
            spec.clips = clip_views.as_ptr();
            spec.clip_count = clip_views.len();
        }
        let text = TextCache::with_graphs(&specs, &graph_specs)?;
        drop(clips);
        Ok(Self {
            schedule: Vec::new(),
            host_shots: [None, None],
            text,
            bindings,
            shared: Arc::new(LayoutData {
                resonance: crate::authored_set::motion::resonance(project)?,
                motion_scene: crate::authored_set::motion::prepare_scene(project)?,
                motion_badge: crate::authored_set::motion::prepare(project)?,
                guest_path: pair.ids().map(|id| format!("fallback/{}/{id}/rtc-guest",project.scene).into()),
                cue_inputs,
                pair: project.output_layout_pair(),
                podcast_pair,
                outputs,
                viewport,
                guest_slots,
                role_inputs,
                places_guest,
                speaker_split,
                terminal,
                pass_labels,
            }),
        })
    }
    pub fn update_cue_readiness(&self, set: &str, frames: &[Option<Arc<Frame>>; 8], active: [bool; 8],
        status: &mut Option<(String, crate::global_cues::Visibility)>) {
        if self.cue_inputs.is_empty() { *status = None; return; }
        if status.as_ref().is_none_or(|(id, _)| id != set) { *status = Some((set.into(), Default::default())); }
        let ready = &mut status.as_mut().unwrap().1;
        ready.retain(|cue, _| self.cue_inputs.contains_key(cue));
        let available = (0..8).fold(0u16, |mask, i| mask | (u16::from(active[i] && frames[i].is_some()) << i));
        for (cue, required) in &self.cue_inputs {
            let value = required & !available == 0;
            if let Some(old) = ready.get_mut(cue) { *old = value; } else { ready.insert(cue.clone(), value); }
        }
    }
    pub fn draws(
        &self,
        plan: &Plan,
        samples: &[Option<Sample>],
        output: usize,
        size: OutputSize,
        frames: &[Option<Arc<Frame>>; 8],
        active: [bool; 8],
        production_seconds: f64,
        camera_wave: bool,
        out: &mut Vec<Draw>,
    ) {
        self.draw_transition(plan,samples,output,size,frames,active,production_seconds,production_seconds,production_seconds,camera_wave,out,None,None,CENTER,[100; 3],None,None,None,None,None)
    }
    pub fn draw_transition(
        &self,
        plan: &Plan,
        samples: &[Option<Sample>],
        output: usize,
        size: OutputSize,
        frames: &[Option<Arc<Frame>>; 8],
        active: [bool; 8],
        production_seconds: f64,
        timeline_seconds: f64,
        set_motion_seconds: f64,
        camera_wave: bool,
        out: &mut Vec<Draw>,
        transition: Option<(&LayoutBlend,f32)>,
        graph_progress: Option<f32>,
        speaker_share: f32,
        framing: [u16; 3],
        camera_zoom: Option<&std::collections::BTreeMap<String, u16>>,
        cue_visibility: Option<&crate::global_cues::Visibility>,
        mut live: Option<&mut crate::live_sources::FrameEdits>,
        set_camera: Option<SetCamera>,
        stage_look: Option<StageLook>,
    ) {
        out.clear();
        let progress = graph_progress.unwrap_or_else(|| transition.map_or(1., |(_, p)| p));
        let (w,h) = (size.width as f32,size.height as f32);
        let mut poses = [Pose::IDENTITY; producer_production_contract::SPATIAL_DEPTH + 2];
        let solo = self.podcast_pair[output].as_ref().and_then(|pair| {
            let now = crate::platform::host_time();
            pair.solo(|i| active[i] && frames[i].as_ref().is_some_and(|frame| now - frame.at < 2.0))
                .map(|side| (pair, side))
        });
        // On the phone canvas, reserve the recovered height for the question.
        // Narrow sources already fit the full solo window.
        let inset = solo.filter(|_| output == 1).and_then(|(pair, side)| {
            let frame = frames[pair.slots[side]?].as_ref()?;
            let [a,b] = pair.rects;
            let height = (a[1]+a[3]).max(b[1]+b[3]) - a[1].min(b[1]);
            let width = ((a[0]+a[2]).max(b[0]+b[2]) - a[0].min(b[0])) * w / h;
            let aspect = (frame.width as f32 / frame.height.max(1) as f32).min(1.0);
            Some((height - width / aspect).max(0.0))
        }).unwrap_or(0.0);
        for (index,e) in self.outputs[output].iter().enumerate() {
            let node = &plan.nodes[e.node];
            let mut opacity = 1.;
            let mut tx = 0.;
            let mut ty = 0.;
            let mut visible = true;
            let mut scale = 1.;
            let mut angle = 0.;
            let mut property = |p, v| match (p, v) {
                (Property::Opacity, CompactValue::Number(v)) => opacity = v as f32,
                (Property::TranslateX, CompactValue::Number(v)) => {
                    tx = v as f32
                }
                (Property::TranslateY, CompactValue::Number(v)) => {
                    ty = v as f32
                }
                (Property::Scale, CompactValue::Number(v)) => scale = v as f32,
                (Property::Rotation, CompactValue::Number(v)) => angle = (v as f32).to_radians(),
                (Property::Visibility, CompactValue::Bool(v)) => visible = v,
                _ => {}
            };
            for (p, v) in &node.bound {
                property(*p, *v);
            }
            for &(slot, prop) in &e.tracks {
                if let Some(Some(sample)) = samples.get(slot) { property(prop,sample.value); }
            }
            if let Some(value) = e.cue.as_ref().and_then(|id| cue_visibility?.get(id)) { visible = *value; }
            let fit = self.viewport[output];
            let frame = fit.rect(node.frame);
            let pivot = [(frame.x + node.pivot.x * frame.width) as f32,
                         (frame.y + node.pivot.y * frame.height) as f32];
            let motion = fit.scale as f32;
            let pose = poses[e.depth].child(pivot,[tx * motion, ty * motion],scale,angle,visible);
            poses[e.depth + 1] = pose;
            if !pose.visible || opacity <= 0. {
                continue;
            }
            let first_draw = out.len();
            for mut d in [e.fill, e.content].into_iter().flatten() {
                if let (Some((pair, side)), Some(panel)) = (solo, e.podcast_panel) {
                    if panel.side != side { continue; }
                    pair.reframe(&mut d, panel, inset);
                    d.metrics[1] = d.rect[2] * w;
                    d.metrics[2] = d.rect[3] * h;
                }
                if inset > 0.0 {
                    let offset = inset * 0.82;
                    match e.key.rsplit('/').next() {
                        Some("masthead") => {
                            d.rect[3] += offset;
                            d.metrics[2] = d.rect[3] * h;
                        }
                        Some("topic-label" | "episode-topic") => {
                            d.rect[1] += offset * 0.36;
                            if let Some((texture, height)) = e.solo_headline.filter(|_| d.kind == 2) {
                                let expanded = d.rect[3] * height as f32 / d.metrics[2];
                                if expanded - d.rect[3] <= offset * 0.64 {
                                    d.rect[3] = expanded;
                                    d.metrics[2] = height as f32;
                                    d.source = texture;
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(region) = e.speaker_region {
                    d.rect = region.rect(speaker_share, size, output == 1);
                    d.metrics[1] = d.rect[2] * w;
                    d.metrics[2] = d.rect[3] * h;
                }
                if let Some((blend,phase))=transition {
                    if let Some(prior)=blend.from[output].get(index).copied().flatten() {
                        for (v,start) in d.rect.iter_mut().zip(prior.rect) {*v=start+(*v-start)*phase;}
                        d.metrics[0]=prior.radius+(d.metrics[0]-prior.radius)*phase;
                        d.metrics[1]=d.rect[2]*w;d.metrics[2]=d.rect[3]*h;
                    }
                }
                if d.kind == 1 {
                    let i = d.source as usize;
                    if !active[i] && !e.live_host_camera {
                        continue;
                    }
                    let Some(frame) = frames[i].as_ref() else {
                        continue;
                    };
                    fit_source(&mut d, node.fit, frame.width, frame.height, size);
                }
                if d.kind == 3 {
                    if let Some(sheet) = e.sheet {
                        d.uv = sheet.uv(set_motion_seconds);
                    }
                }
                let percent = if let Some((role, default)) = e.zoom_role.as_ref().filter(|_| d.kind == 1) {
                    camera_zoom.and_then(|values| values.get(role)).copied().unwrap_or(*default)
                } else {
                    e.framing_subject.filter(|_| matches!(d.kind, 1 | 3))
                        .map_or(100, |subject| framing[subject as usize])
                };
                if percent > 100 {
                    let factor = 100. / f32::from(percent.min(300));
                    let [x, y, width, height] = d.uv;
                    d.uv = [x + width * (1. - factor) * 0.5, y + height * (1. - factor) * 0.5,
                        width * factor, height * factor];
                }
                let center = pose.point([(d.rect[0]+0.5*d.rect[2])*w,(d.rect[1]+0.5*d.rect[3])*h]);
                d.rect[2] *= pose.scale;
                d.rect[3] *= pose.scale;
                d.rect[0] = center[0]/w-0.5*d.rect[2];
                d.rect[1] = center[1]/h-0.5*d.rect[3];
                d.surface[2] = pose.angle;
                d.surface[3] = w/h;
                d.opacity = opacity;
                if d.material[0] == 1. {
                    d.material[3] = production_seconds as f32;
                } else if d.material[0] == 3. {
                    let period = f64::from(d.material[2]);
                    d.material[3] = (production_seconds.rem_euclid(period) / period
                        * std::f64::consts::TAU) as f32;
                }
                if d.kind == 4 { set_graph_frame(&mut d, active, production_seconds, timeline_seconds, transition.map_or(1.,|(_,p)|p), set_camera, stage_look); }
                if camera_wave && e.wave_border {
                    d.material = [2., 0., 0., production_seconds.rem_euclid(4.) as f32];
                }
                if d.kind == 1 {
                    if let (Some(edits), Some(path), Some(frame)) = (live.as_deref_mut(), &e.source_path, &frames[d.source as usize]) {
                        let aspect = frame.width as f32 / frame.height.max(1) as f32;
                        if edits.apply(output, size, path, aspect, &mut d) {
                            // A fill on this exact node is its backing plate.
                            // Siblings and the authored set stay untouched.
                            if self.terminal[output].is_some() {
                                // A terminal shader may crop its input to a
                                // fixed window. Lift edited video above that
                                // shader, before the global cue overlay.
                                d.group = u32::MAX;
                            } else if let Some(plate) = out.get_mut(first_draw) {
                                plate.rect = d.rect;
                                plate.metrics = d.metrics;
                                plate.surface[2] = d.surface[2];
                            }
                        }
                    }
                }
                out.push(d);
            }
        }
        if let Some(mut d)=self.terminal[output] {
            let seconds = match &self.motion_badge {
                Some(track) => match track.geometry_seconds(set_motion_seconds) {
                    Some(local) => local,
                    None => return,
                },
                None => set_motion_seconds,
            };
            set_graph_frame(&mut d,active,production_seconds,seconds,progress,set_camera,stage_look);
            out.push(d);
        }
    }
}
fn set_graph_frame(d: &mut Draw, active: [bool; 8], live: f64, timeline: f64, progress: f32,
                   camera: Option<SetCamera>, stage_look: Option<StageLook>) {
    // Only video clips use clip_grade. Graph markers carry stage uniforms
    // here until Metal resolves the graph to its texture for composition.
    d.clip_grade = stage_look.unwrap_or(STAGE_LOOK_HOME);
    // Graph draws (4 and 5) have no gradient. Reuse its two vec4s without
    // changing NRDraw's stride or touching layer masks, UVs or live controls.
    if let Some(camera) = camera {
        let [x, y, z] = camera.eye;
        d.color = [x, y, z, camera.fov];
        let [x, y, z] = camera.target;
        d.color_to = [x, y, z, 0.];
    } else {
        d.color = [0.; 4];
        d.color_to = [0.; 4];
    }
    d.accent[1] = active
        .iter()
        .enumerate()
        .fold(0u32, |m, (i, on)| m | (u32::from(*on) << i)) as f32;
    d.accent[2] = if d.accent[0] == 1. { timeline } else { live } as f32;
    d.accent[3] = progress;
}
// The inset video mask and the surrounding bezel share a center in every
// Atmosphere layout. Animate both edges with the same production-clock phase.
fn is_presenter_edge(path: &str) -> bool {
    path.ends_with("/presenter/bezel") || path.ends_with("/presenter/host-camera")
}

#[derive(Clone,Copy)]
struct Bounds { rect:[f32;4],radius:f32 }
pub struct LayoutBlend {from:[Vec<Option<Bounds>>;2], pub start:f64, duration:f64}
impl LayoutBlend {
    pub fn phase(&self,now:f64)->f32 {
        let t=((now-self.start)/self.duration).clamp(0.,1.) as f32;
        t*t*(3.-2.*t)
    }
    pub fn begin(old:&Visuals,next:&Visuals,prior:Option<&Self>,now:f64,ms:u16)->Self{
        let from=std::array::from_fn(|out|{
            let mut previous=std::collections::HashMap::new();
            for (index,element) in old.outputs[out].iter().enumerate(){
                if let Some(draw)=element.content.or(element.fill){
                    let mut b=Bounds{rect:draw.rect,radius:draw.metrics[0]};
                    if let Some((start,phase))=prior.and_then(|p|Some((p.from[out].get(index).copied().flatten()?,p.phase(now)))){
                        for (v,a) in b.rect.iter_mut().zip(start.rect){*v=a+(*v-a)*phase;}
                        b.radius=start.radius+(b.radius-start.radius)*phase;
                    }
                    previous.insert(&element.key,b);
                }
            }
            next.outputs[out].iter().map(|e|previous.get(&e.key).copied()).collect()
        });
        Self{from,start:now,duration:f64::from(ms.max(1))/1000.}
    }
}
#[derive(Clone, Copy)]
struct Pose { offset: [f32;2], scale: f32, angle: f32, visible: bool, cos: f32, sin: f32 }
impl Pose {
    const IDENTITY: Self = Self { offset:[0.;2],scale:1.,angle:0.,visible:true,cos:1.,sin:0. };
    fn point(self,[x,y]:[f32;2]) -> [f32;2] {
        [self.offset[0]+self.scale*(self.cos*x-self.sin*y),self.offset[1]+self.scale*(self.sin*x+self.cos*y)]
    }
    fn child(self,pivot:[f32;2],delta:[f32;2],scale:f32,angle:f32,visible:bool) -> Self {
        let angle=self.angle+angle;
        let (sin,cos)=angle.sin_cos();
        let mut child=Self {offset:[0.;2],scale:self.scale*scale,angle,visible:self.visible&&visible,cos,sin};
        let at=self.point([pivot[0]+delta[0],pivot[1]+delta[1]]);
        let moved=child.point(pivot);
        child.offset=[at[0]-moved[0],at[1]-moved[1]];
        child
    }
}
pub(crate) fn fit_source(d: &mut Draw, fit: Option<Fit>, width: usize, height: usize, size: OutputSize) {
    let aspect = width as f32 / height.max(1) as f32;
    let dest = d.rect[2] * size.width as f32 / (d.rect[3] * size.height as f32);
    if fit == Some(Fit::Contain) {
        if aspect > dest {
            let h = d.rect[2] * size.width as f32 / aspect / size.height as f32;
            d.rect[1] += (d.rect[3] - h) / 2.;
            d.rect[3] = h;
        } else {
            let w = d.rect[3] * size.height as f32 * aspect / size.width as f32;
            d.rect[0] += (d.rect[2] - w) / 2.;
            d.rect[2] = w;
        }
        d.metrics[1] = d.rect[2] * size.width as f32;
        d.metrics[2] = d.rect[3] * size.height as f32;
    } else if fit == Some(Fit::Cover) {
        if aspect > dest {
            let f = dest / aspect;
            d.uv = [(1. - f) / 2., 0., f, 1.];
        } else {
            let f = aspect / dest;
            d.uv = [0., (1. - f) / 2., 1., f];
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_offline_uhd_has_a_larger_graph_budget() {
        let root = std::path::Path::new(".");
        assert_eq!(VisualCache::new(root).graph_pixel_limit, 32 * 1024 * 1024);
        assert_eq!(VisualCache::for_inspection(root).graph_pixel_limit, MAX_GRAPH_SURFACE_PIXELS);
        assert_eq!(VisualCache::for_uhd_inspection(root).graph_pixel_limit, 8 * 3840 * 2160);
    }

    #[test]
    fn unbound_cohost_camera_stays_empty_and_binds_independently_of_host_and_guest() {
        use producer_production_contract::{Role, Source};
        let mut project = RoomProject::demo();
        project.production.sources.insert("camera-2".into(), Source::Live { role: Role::HostCamera });
        project.production.sources.insert("rtc-guest".into(), Source::Live { role: Role::Guest });
        assert_eq!(live_slot(&project, "camera-2").unwrap(), None);
        assert_eq!(live_slot(&project, "rtc-guest").unwrap(), Some(4));

        project.configure_input("camera", "camera", "front", "Host camera").unwrap();
        assert!(project.configure_input("camera-2", "camera", "front", "Already used").is_err());
        project.configure_input("camera-2", "camera", "side", "Co-host camera").unwrap();
        let reopened: RoomProject = serde_json::from_slice(&serde_json::to_vec(&project).unwrap()).unwrap();
        assert_eq!(live_slot(&reopened, "camera").unwrap(), Some(0));
        assert_eq!(live_slot(&reopened, "camera-2").unwrap(), Some(4));
        assert_eq!(live_slot(&reopened, "rtc-guest").unwrap(), Some(5));
        assert!(reopened.lanes.iter().any(|lane| lane.source == "camera-2"));
        assert!(reopened.production.sequences["main"].placements.iter().any(|p| p.source == "camera-2"));
        let mut full = reopened.clone();
        for number in 3..=5 {
            full.add_input("camera", &format!("device-{number}"), "Existing camera").unwrap();
        }
        assert_eq!(live_slot(&full, "rtc-guest").unwrap(), None);
        full.remove_source("camera-4").unwrap();
        assert_eq!(live_slot(&full, "rtc-guest").unwrap(), Some(6));
        assert_eq!(live_slot(&full, "camera-2").unwrap(), Some(4));
        project.remove_source("camera-2").unwrap();
        assert_eq!(live_slot(&project, "camera-2").unwrap(), None);
        assert_eq!(live_slot(&project, "rtc-guest").unwrap(), Some(4));
    }

    #[test]
    fn camera_wave_targets_the_bezel_and_its_video_mask() {
        for layout in ["landscape", "vertical", "presenter-landscape", "presenter-vertical"] {
            let root = format!("sets/atmosphere/layouts/{layout}/root");
            assert!(is_presenter_edge(&format!("{root}/presenter/bezel")));
            assert!(is_presenter_edge(&format!("{root}/presenter/host-camera")));
            assert!(!is_presenter_edge(&format!("{root}/presenter/placeholder")));
            assert!(!is_presenter_edge(&format!("{root}/forecast/bezel")));
        }
    }
    #[test]
    fn contain_and_cover_preserve_media_aspect_and_pixel_metrics() {
        let mut d = Draw::solid([0., 0., 1., 1.], [1.; 4]);
        d.metrics = [24., 1920., 1080., 2.];
        fit_source(
            &mut d,
            Some(Fit::Contain),
            1080,
            1920,
            OutputSize {
                width: 1920,
                height: 1080,
            },
        );
        assert!((d.metrics[1] / d.metrics[2] - 1080. / 1920.).abs() < 0.0001);
        assert_eq!(d.metrics[0], 24.);
        assert_eq!(d.metrics[3], 2.);
        let mut d = Draw::solid([0., 0., 1., 1.], [1.; 4]);
        fit_source(
            &mut d,
            Some(Fit::Cover),
            1920,
            1080,
            OutputSize {
                width: 1080,
                height: 1920,
            },
        );
        assert!((d.uv[2] - 0.31640625).abs() < 0.0001);
    }
    #[test]
    fn graph_camera_preserves_clocks_and_existing_compositor_controls() {
        let camera = SetCamera { eye: [1., 2., 3.], target: [4., 5., 6.], fov: 44. };
        for (kind, clock, seconds) in [(4, 1., 5.), (5, 2., 8.)] {
            let mut draw = Draw::solid([0., 0., 1., 1.], [0.; 4]);
            draw.kind = kind;
            draw.accent[0] = clock;
            draw.material = [0.3, 0.4, 0.5, 0.6];
            draw.uv = [0.1, 0.2, 0.3, 0.4];
            draw.opacity = 0.7;
            draw.surface = [1., 2., 3., 4.];
            let before = draw;
            let look = [1.2, 0.35, 0.75, 3.];
            set_graph_frame(&mut draw, [true; 8], 8., 5., 0.5, Some(camera), Some(look));
            assert_eq!(draw.accent, [clock, 255., seconds, 0.5]);
            assert_eq!(draw.color, [1., 2., 3., 44.]);
            assert_eq!(draw.color_to, [4., 5., 6., 0.]);
            assert_eq!(draw.clip_grade, look);
            assert_eq!(draw.material, before.material);
            assert_eq!(draw.uv, before.uv);
            assert_eq!(draw.opacity, before.opacity);
            assert_eq!(draw.surface, before.surface);
            set_graph_frame(&mut draw, [false; 8], 9., 6., 0.6, None, None);
            assert_eq!(draw.clip_grade, [1., 0., 0., 0.]);
            assert_eq!(draw.color, [0.; 4]);
            assert_eq!(draw.color_to, [0.; 4]);
        }
    }

    #[test]
    fn draw_matches_native_shader_prefix_and_compositor_stride() {
        use std::mem::{offset_of, size_of};
        assert_eq!(offset_of!(Draw, clip_grade), 144);
        assert_eq!(offset_of!(Draw, opacity), 160);
        assert_eq!(offset_of!(Draw, group), 176);
        assert_eq!(size_of::<Draw>(), 180);
    }
}

#[cfg(test)]
mod resource_tests {
    use super::*;
    #[test]
    fn speaker_split_deforms_the_authored_host_and_guest_slots_on_both_outputs() {
        let directory = tempfile::tempdir().unwrap();
        crate::starter_sets::install(directory.path()).unwrap();
        let mut project: RoomProject =
            serde_json::from_slice(&std::fs::read(directory.path().join("room.json")).unwrap()).unwrap();
        project.mount_set(Some(crate::speaker_split::ID.into()), None).unwrap();
        let project = project.live_set().unwrap();
        let plan = project.compile().unwrap();
        let visuals = VisualCache::new(&crate::root()).prepare(&project, &plan).unwrap();
        assert!(visuals.has_speaker_split());
        let mut draws = Vec::new();
        for (output, (_, size)) in project.output_layouts().into_iter().enumerate() {
            assert!(visuals.has_guest_slot(output));
            visuals.draw_transition(
                &plan, &[], output, size, &std::array::from_fn(|_| None), [false; 8],
                0., 0., 0., false, &mut draws, None, None, 0.64, [100; 3], None, None, None, None, None,
            );
            assert_eq!(draws.len(), 3);
            for region in [Region::Host, Region::Guest, Region::Divider] {
                let expected = region.rect(0.64, size, output == 1);
                assert!(draws.iter().any(|draw| {
                    draw.metrics[3] == 0. &&
                        draw.rect.iter().zip(expected).all(|(&actual, expected)| (actual - expected).abs() < 1e-6)
                }));
            }
        }
    }

    #[test]
    fn changing_the_primary_camera_reuses_prepared_visuals() {
        let mut project = crate::visual_fixture::project(false);
        let mut cache = VisualCache::new(&crate::root());
        let original = cache.prepare(&project, &project.compile().unwrap()).unwrap();
        project.configure_input("camera", "camera", "facetime", "FaceTime").unwrap();
        let rebound = cache.prepare(&project, &project.compile().unwrap()).unwrap();
        assert!(Arc::ptr_eq(&original, &rebound));
        let removed_plan = project.remove_source("camera").unwrap();
        assert!(Arc::ptr_eq(&original, &cache.prepare(&project, &removed_plan).unwrap()));
    }
    #[test]
    fn prepared_text_is_reused_for_editorial_and_dock_changes() {
        let mut p = crate::visual_fixture::project(false);
        let mut cache = VisualCache::new(&crate::root());
        let a = cache.prepare(&p, &p.compile().unwrap()).unwrap();
        p.workspace
            .apply(crate::workspace::WorkspaceCommand::Visibility {
                panel: crate::workspace::PanelId::Sources,
                visible: false,
            })
            .unwrap();
        p.production.sequences.get_mut("main").unwrap().placements[0]
            .range
            .start = producer_production_contract::Time::seconds(1);
        p.production.sequences.get_mut("main").unwrap().placements[0]
            .range
            .duration = producer_production_contract::Time::seconds(29);
        let b = cache.prepare(&p, &p.compile().unwrap()).unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        let mut out = Vec::with_capacity(MAX_DRAWS);
        b.draws(
            &p.compile().unwrap(),
            &[],
            0,
            p.canvas.landscape,
            &std::array::from_fn(|_| None),
            [false; 8],
            0.,
            false,
            &mut out,
        );
        assert_eq!(out.iter().filter(|d| d.kind == 2).count(), 6);
        assert!(out.iter().any(|d| d.kind == 0 && d.material[0] == 1.));
        let before = out.capacity();
        b.draws(
            &p.compile().unwrap(),
            &[],
            1,
            p.canvas.vertical,
            &std::array::from_fn(|_| None),
            [false; 8],
            0.,
            false,
            &mut out,
        );
        assert_eq!(out.capacity(), before);
    }
    #[test]
    fn returning_to_a_layout_reuses_its_prepared_visuals() {
        let mut project = crate::visual_fixture::project(false);
        let set = project.production.sets.get_mut("studio").unwrap();
        for orientation in ["landscape", "vertical"] {
            set.layouts.insert(format!("alternate-{orientation}"), set.layouts[orientation].clone());
        }
        let plan = project.compile().unwrap();
        let mut cache = VisualCache::new(&crate::root());
        let original = cache.prepare(&project, &plan).unwrap();
        let selection = project.mounted_layout.clone();
        project.mount_set(Some("studio".into()), Some(crate::model::SetLayoutPair {
            landscape: "alternate-landscape".into(), vertical: "alternate-vertical".into(),
        })).unwrap();
        let alternate = cache.prepare(&project, &plan).unwrap();
        assert!(!Arc::ptr_eq(&original, &alternate));
        project.mounted_layout = selection;
        assert!(Arc::ptr_eq(&original, &cache.prepare(&project, &plan).unwrap()));
    }

    #[test]
    fn unknown_font_is_refused_and_previous_resources_survive() {
        let mut p = crate::visual_fixture::project(false);
        let mut cache = VisualCache::new(&crate::root());
        let before = cache.prepare(&p, &p.compile().unwrap()).unwrap();
        let node = &mut p
            .production
            .sets
            .get_mut("studio")
            .unwrap()
            .layouts
            .get_mut("landscape")
            .unwrap()
            .root
            .children[1]
            .children[0];
        if let producer_production_contract::Content::Text { font, .. } = &mut node.content {
            *font = "f".repeat(64);
        }
        assert!(cache.prepare(&p, &p.compile().unwrap()).is_err());
        assert!(Arc::ptr_eq(&before, &cache.entries.front().unwrap().1));
    }
}

#[cfg(test)]
mod admission_tests {
    use super::*;
    #[test]
    fn cached_scene_does_not_hide_new_unsupported_animation() {
        use producer_production_contract::*;
        let mut p = crate::visual_fixture::project(false);
        let mut cache = VisualCache::new(&crate::root());
        let before = cache.prepare(&p, &p.compile().unwrap()).unwrap();
        p.production
            .sequences
            .get_mut("main")
            .unwrap()
            .tracks
            .push(Track {
                id: "unsupported-parent".into(),
                target: Target {
                    path: "sets/studio/layouts/landscape/root/glass".into(),
                    property: Property::Opacity,
                },
                range: Range {
                    start: Time::ZERO,
                    duration: Time::seconds(1),
                },
                keys: vec![
                    Key {
                        at: Time::ZERO,
                        value: Value::Number(0.),
                    },
                    Key {
                        at: Time::seconds(1),
                        value: Value::Number(1.),
                    },
                ],
                interpolation: Interpolation::Linear,
            });
        assert!(cache.prepare(&p, &p.compile().unwrap()).is_err());
        assert!(Arc::ptr_eq(&before, &cache.entries.front().unwrap().1));
    }
}

#[cfg(test)]
mod group_motion_tests {
    use super::*;

    #[test]
    fn inherited_pose_rotates_about_pixel_pivot_and_preserves_child_offset() {
        let pose = Pose::IDENTITY.child([100., 200.], [30., -20.], 2., std::f32::consts::FRAC_PI_2, true);
        let child = pose.child([110., 200.], [5., 0.], 1., 0., true);
        let mapped = child.point([110., 200.]);
        assert!((mapped[0] - 130.).abs() < 0.001 && (mapped[1] - 210.).abs() < 0.001);
        assert!(!pose.child([0.;2],[0.;2],1.,0.,false).child([0.;2],[0.;2],1.,0.,true).visible);
    }
}

fn c_geometry_shader() -> *const std::ffi::c_char {
    concat!(include_str!("../native/geometry.metal"), "\0").as_ptr().cast()
}

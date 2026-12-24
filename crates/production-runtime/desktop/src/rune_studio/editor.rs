use super::*;
mod hotkeys;
use crate::model::SetLayoutPair;
use producer_production_contract::{Content, Fit, Flow, Node, Rect, Set, Size};
fn node_at_mut<'a>(set: &'a mut Set, layout: &str, path: &[usize]) -> Option<&'a mut Node> {
    let mut node = &mut set.layouts.get_mut(layout)?.root;
    for &index in path {
        node = node.children.get_mut(index)?;
    }
    Some(node)
}

pub(super) fn control_label(id: &str) -> String {
    match id {
        "mov" => "Media".into(),
        "classic-title" => "On-screen title".into(),
        "host-camera" => "Host".into(),
        "guest-camera" | "stage-guest" => "Guest".into(),
        _ => id
            .split(['-', '_'])
            .filter(|word| !word.is_empty())
            .map(|word| {
                let mut letters = word.chars();
                match letters.next() {
                    Some(first) => format!("{}{}", first.to_uppercase(), letters.as_str()),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" "),
    }
}

fn visit_layout(
    node: &Node,
    path: &mut Vec<usize>,
    key: &str,
    visit: &mut impl FnMut(&Node, &[usize], &str),
) {
    visit(node, path, key);
    for (index, child) in node.children.iter().enumerate() {
        path.push(index);
        visit_layout(child, path, &format!("{key}/{}", child.id), visit);
        path.pop();
    }
}

fn assign_slot(set: &mut Set, layout: &str, path: &[usize], source: &str) {
    fn assign(node: &mut Node, key: &[String], source: &str) {
        match key {
            [] => {
                if let Content::Source {
                    source: binding, ..
                } = &mut node.content
                {
                    *binding = source.to_owned();
                }
            }
            [id, rest @ ..] => {
                if let Some(child) = node.children.iter_mut().find(|child| child.id == *id) {
                    assign(child, rest, source);
                }
            }
        }
    }
    let Some(selected) = set.layouts.get(layout) else {
        return;
    };
    let mut node = &selected.root;
    let mut key = Vec::new();
    for &index in path {
        let Some(child) = node.children.get(index) else {
            return;
        };
        key.push(child.id.clone());
        node = child;
    }
    if !matches!(node.content, Content::Source { .. }) {
        return;
    }
    let root = selected.root.id.clone();
    // A repeated authored slot keeps its source assignment across outputs.
    for layout in set
        .layouts
        .values_mut()
        .filter(|layout| layout.root.id == root)
    {
        assign(&mut layout.root, &key, source);
    }
}

fn update_set_text(set: &mut Set, pair: &SetLayoutPair, path: &[String], field: Option<&str>, value: &str) {
    fn update(node: &mut Node, path: Option<&[String]>, field: Option<&str>, value: &str) {
        let path = path.and_then(|p| p.split_first()).and_then(|(id, rest)| (id == &node.id).then_some(rest));
        let bound = node.style.as_ref().and_then(|s| s.text.as_ref()).and_then(|s| s.field.as_deref());
        if (field.is_some() && field == bound) || (field.is_none() && path.is_some_and(|p| p.is_empty())) {
            if let Content::Text { value: text, .. } = &mut node.content { value.clone_into(text); }
        }
        for child in &mut node.children { update(child, path, field, value); }
    }
    for (id, output) in &mut set.layouts {
        if field.is_some() || pair.ids().contains(&id.as_str()) || path.last().is_some_and(|id| id == "classic-title") {
            update(&mut output.root, Some(path), field, value);
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct HeadlineField {
    path: Vec<String>,
    field: Option<String>,
    shader: bool,
    pub value: String,
}

impl HeadlineField {
    pub fn for_pair(set: &Set, pair: &SetLayoutPair) -> Option<Self> {
        if pair.ids().iter().any(|id| crate::headline::supports(set, id)) {
            return Some(Self {
                path: Vec::new(),
                field: None,
                shader: true,
                value: crate::headline::text(set).unwrap_or_default().into(),
            });
        }

        let ids = ["headline", "episode-topic", "classic-title", "title"];
        let mut found = None;
        for id in pair.ids() {
            let Some(layout) = set.layouts.get(id) else { continue; };
            visit_layout(&layout.root, &mut vec![], "", &mut |node, indexes, _| {
                let Content::Text { value, .. } = &node.content else { return; };
                let field = node.style.as_ref().and_then(|style| style.text.as_ref())
                    .and_then(|style| style.field.clone());
                let rank = if field.as_deref() == Some("headline") { Some(0) } else {
                    ids.iter().position(|id| *id == node.id)
                };
                let Some(rank) = rank else { return; };
                if found.as_ref().is_some_and(|(current, _)| *current <= rank) { return; }
                let mut parent = &layout.root;
                let mut path = vec![parent.id.clone()];
                for &index in indexes {
                    parent = &parent.children[index];
                    path.push(parent.id.clone());
                }
                found = Some((rank, Self { path, field, shader: false, value: value.clone() }));
            });
        }
        found.map(|(_, field)| field)
    }

    pub fn apply(&self, set: &mut Set, pair: &SetLayoutPair, value: &str) -> anyhow::Result<()> {
        if self.shader {
            crate::headline::apply(set, Some(value), None, None)?;
        } else {
            update_set_text(set, pair, &self.path, self.field.as_deref(), value);
        }
        Ok(())
    }
}

struct Field {
    path: Vec<usize>,
    label: String,
    input: TextEdit,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum InspectorPage {
    Layout,
    Hotkeys,
    Sources,
    Fields,
    Dock,
}

pub(super) struct Editor {
    id: String,
    saved: Set,
    draft: Set,
    pair: SetLayoutPair,
    output: usize,
    fields: Vec<Field>,
    opened: Instant,
    draft_version: u64,
    pub(super) picker: bool,
    inspector: InspectorPage,
    layout_search: TextEdit,
    source_picker: Option<Vec<usize>>,
    due: Option<Instant>,
    bounds: crate::engine::SetSlotBounds,
    inflight: Option<mpsc::Receiver<anyhow::Result<serde_json::Value>>>,
    saving: bool,
    ready: bool,
    error: String,
    assistant_draft: bool,
    assistant_saved: bool,
}
impl Editor {
    fn new(id: String, saved: Set, draft: Set, pair: SetLayoutPair) -> Self {
        let mut editor = Self {
            id, saved, draft, pair,
            opened: Instant::now(),
            draft_version: 0,
            picker: false,
            inspector: InspectorPage::Layout,
            layout_search: TextEdit::new(""),
            output: 0,
            fields: vec![],
            source_picker: None,
            due: Some(Instant::now()),
            bounds: Default::default(),
            inflight: None,
            saving: false,
            ready: false,
            error: String::new(),
            assistant_draft: false,
            assistant_saved: false,
        };
        editor.fields();
        editor
    }
    pub(super) fn assistant_review_state(&self) -> Option<serde_json::Value> {
        self.assistant_draft.then(|| json!({
            "set":self.id,"layout":self.pair,"displayed":self.ready.then_some(&self.pair),
            "ready":self.ready,"error":(!self.error.is_empty()).then_some(&self.error)
        }))
    }
    pub(super) fn take_assistant_save(&mut self) -> bool {
        std::mem::take(&mut self.assistant_saved)
    }
    fn fields(&mut self) {
        self.fields.clear();
        self.source_picker = None;
        if let Some(layout) = self.draft.layouts.get(self.pair.ids()[self.output]) {
            visit_layout(&layout.root, &mut vec![], "", &mut |node, path, _| {
                if let Content::Text { value, .. } = &node.content {
                    if !matches!(
                        node.id.as_str(),
                        "camera-placeholder" | "role-label" | "discussion-label"
                    ) {
                        self.fields.push(Field {
                            path: path.into(),
                            label: control_label(&node.id),
                            input: TextEdit::new(value.clone()),
                        });
                    }
                }
            });
        }
    }
    fn changed(&mut self) {
        self.draft_version = self.draft_version.wrapping_add(1);
        self.refresh_preview();
    }
    fn refresh_preview(&mut self) {
        self.ready = false;
        self.due = Some(Instant::now() + Duration::from_millis(140));
    }
    fn text_changes(&mut self) {
        let layout = self.pair.ids()[self.output];
        let mut changed = false;
        // A field identifies the same authored copy in every shot and output.
        // Unbound copy is shared only by matching nodes in the paired composition.
        let mut edits = Vec::new();
        let Some(selected) = self.draft.layouts.get(layout) else { return };
        for f in &self.fields {
            let node = f.path.iter().fold(&selected.root, |node, &index| &node.children[index]);
            if matches!(&node.content, Content::Text { value, .. } if value != &f.input.text) {
                let mut node = &selected.root;
                let mut path = vec![node.id.clone()];
                for &index in &f.path {
                    node = &node.children[index];
                    path.push(node.id.clone());
                }
                let field = node.style.as_ref().and_then(|s| s.text.as_ref()).and_then(|s| s.field.clone());
                edits.push((path, field, f.input.text.clone()));
            }
        }
        for (path, field, value) in edits {
            update_set_text(&mut self.draft, &self.pair, &path, field.as_deref(), &value);
            changed = true;
        }
        if changed {
            self.changed();
        }
    }
    fn preview(&self) -> RoomCommand {
        RoomCommand::SetEditPreview {
            id: Some(self.id.clone()),
            draft: Some(self.draft.clone()),
            layout: Some(self.pair.clone()),
        }
    }
    fn run(&mut self, handle: Arc<Handle>, cmd: RoomCommand) {
        let (tx, rx) = mpsc::channel();
        self.inflight = Some(rx);
        std::thread::spawn(move || {
            let result = handle.request(cmd).and_then(|v| {
                anyhow::ensure!(
                    v["ok"] == true,
                    "{}",
                    v["error"].as_str().unwrap_or("Studio rejected edit")
                );
                Ok(v)
            });
            let _ = tx.send(result);
        });
    }
    fn save(&mut self, handle: Arc<Handle>) {
        self.text_changes();
        if self.inflight.is_some() || !self.ready {
            return;
        }
        self.saving = true;
        self.run(
            handle,
            RoomCommand::SetEditSave {
                id: self.id.clone(),
                expected: self.saved.clone(),
                draft: self.draft.clone(),
                layout: Some(self.pair.clone()),
            },
        );
    }
    pub(super) fn tick(&mut self, live: &Live) -> bool {
        if !self.saving {
            self.text_changes();
        }
        if let Some(rx) = &self.inflight {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return false,
                result => {
                    self.inflight = None;
                    match result
                        .unwrap_or_else(|_| Err(anyhow::anyhow!("Editor worker disconnected")))
                    {
                        Ok(_) if self.saving => {
                            self.saved = self.draft.clone();
                            self.error.clear();
                            self.ready = true;
                            self.assistant_saved = self.assistant_draft;
                        }
                        Ok(reply) => {
                            self.bounds =
                                serde_json::from_value(reply["slots"].clone()).unwrap_or_default();
                            self.error.clear();
                            self.ready = self.due.is_none();
                            live.reviewing.store(true, Ordering::Release);
                        }
                        Err(e) if !self.saving && e.is::<crate::engine::RoomQueueFull>() => {
                            // No command was accepted. Retry the newest draft after the queue drains.
                            self.due = Some(Instant::now() + Duration::from_millis(250));
                            self.ready = false;
                        }
                        Err(e) => {
                            self.error = e.to_string();
                            self.ready = false;
                        }
                    }
                    self.saving = false;
                }
            }
        }
        if self.due.is_some_and(|at| Instant::now() >= at) {
            self.due = None;
            self.run(live.handle.clone(), self.preview());
        }
        false
    }
}
pub(super) fn open(s: &mut Studio) {
    let Some(l) = &s.live else {
        return;
    };
    let Some(target) = panels::set_control_target(s, &l.snapshot) else {
        return;
    };
    let (id, pair) = (target.key, target.pair);
    open_selection(s, id, pair);
}
#[derive(Clone)]
pub(super) struct ControllerSelection {
    pub scene: String,
    pub set: String,
    pub layout: SetLayoutPair,
    pub show: Option<String>,
}

impl ControllerSelection {
    pub fn new(scene: String, set: String, layout: SetLayoutPair, show: Option<String>) -> Self {
        Self { scene, set, layout, show }
    }
}

pub(super) fn controller_show<'a>(s: &'a Studio, snap: &'a Snapshot, set: &str) -> Option<&'a str> {
    let project = &snap.project;
    let selected = s.set_selection.as_ref().filter(|sel| {
        sel.scene == project.active_scene && sel.set == set
            && !(project.entry_show_for_set(set).is_some() && snap.program_kind == "show" && sel.show.is_none())
    });
    let id = match selected {
        Some(sel) => sel.show.as_deref()?,
        None if snap.program_kind == "show" => snap.program_segment.as_ref()?.0.as_str(),
        None if project.mounted_set.as_deref() == Some(set) =>
            project.room_scenes.get(&project.active_scene)?.mounted_show.as_deref()?,
        None => return None,
    };
    project.production.shows.get(id).filter(|show| show.set == set).map(|_| id)
}

pub(super) fn selection(
    s: &Studio,
    p: &crate::model::RoomProject,
) -> Option<(String, SetLayoutPair)> {
    if let Some(sel) = &s.set_selection {
        if sel.scene == p.active_scene && p.production.sets.get(&sel.set).is_some_and(|set| sel.layout.exists_in(set)) {
            return Some((sel.set.clone(), sel.layout.clone()));
        }
    }
    let id = p.mounted_set.as_ref()
        .or_else(|| p.last_output_set.as_ref().filter(|id| p.production.sets.contains_key(*id) && id.as_str() != "room-scene"))
        .or_else(|| {
        p.production
            .sets
            .keys()
            .find(|id| id.as_str() != "room-scene")
    })?;
    Some((id.clone(), p.default_set_selection(id)))
}
pub(super) fn open_selection(s: &mut Studio, id: String, pair: SetLayoutPair) {
    let l = s.live.as_ref().unwrap();
    let p = &l.snapshot.project;
    let Some(set) = p.production.sets.get(&id) else {
        return;
    };
    if s.chat.busy() {
        s.error = "The assistant is preparing a draft.".into();
        return;
    }
    s.editor = Some(Editor::new(id, set.clone(), set.clone(), pair));
}

pub(super) fn assistant_draft(live: &Live, id: String, old: Set, draft: Set, pair: SetLayoutPair) -> anyhow::Result<Editor> {
    anyhow::ensure!(live.handle.snapshot().project.production.sets.get(&id) == Some(&old),
        "This set changed. Ask for a fresh draft.");
    let mut editor = Editor::new(id, old, draft, pair);
    editor.assistant_draft = true;
    Ok(editor)
}
pub(super) fn close(s: &mut Studio) {
    if let Some(e) = s.editor.as_mut() {
        e.text_changes();
        if e.saved != e.draft {
            e.error = "Save or discard your changes before closing.".into();
            return;
        }
    }
    if s.editor.as_ref().is_some_and(|e| e.saving) {
        return;
    }
    if let Some(l) = &s.live {
        l.reviewing.store(false, Ordering::Release);
        let _ = l.handle.send(RoomCommand::SetEditPreview {
            id: None,
            draft: None,
            layout: None,
        });
    }
    s.editor = None;
}
pub(super) fn back_to_editor(s: &mut Studio) {
    if let Some(editor) = &mut s.editor {
        editor.picker = false;
    }
}

fn modal_frame(width: f32, height: f32, mw: f32, mh: f32, body: El) -> El {
    let frame = col().key("set-editor").role("dialog").label("Set editor")
        .absolute((width - mw) / 2., (height - mh) / 2.)
        .fill(color(PANEL)).size(mw, mh).radius(14.).clip_rounded(14.)
        .border(1., color(theme::SEAM)).padding(1.).hit().child(body);
    el().key("set-modal-backdrop").absolute(0., 0.).size(width, height).hit()
        .fill(Color::BLACK.alpha(0.45)).child(frame)
}

pub(super) fn view(s: &Studio, width: f32, height: f32) -> El {
    let l = s.live.as_ref().unwrap();
    let e = s.editor.as_ref().unwrap();
    let p = &l.snapshot.project;
    let margin = if width < 850. { 6. } else { 16. };
    let mw = (width - margin * 2.).max(1.);
    let mh = (height - margin * 2.).max(1.);
    let stacked = mw < 780.;
    let inspector = (mw * 0.24).clamp(226., 312.);
    let library_width = if mw >= 960. { 220. } else { 0. };
    if e.picker {
        return modal_frame(width, height, mw, mh, super::set_library::view(s, mw - 2., &e.id).fill(color(PANEL)));
    }
    let dirty = e.draft != e.saved;
    let mut root = col().w_full().h_full().min_h(0.);
    let mut header = row().gap(8.).px(4.).flex_wrap().items_center()
        .child(title("SET EDITOR", 10., 650., MINT))
        .child(title(crate::model::set_label(&e.id), 18., 650., TEXT))
        .child(button("inspect-hotkeys", "Hotkeys", e.inspector == InspectorPage::Hotkeys, |s| {
            if let Some(e) = &mut s.editor { e.inspector = InspectorPage::Hotkeys; }
        }))
        .child(button("set-picker", "Library", false, |s| {
            let e = s.editor.as_mut().unwrap();
            if e.saved == e.draft && !e.saving {
                e.picker = true;
                super::set_library::browse(s);
            }
        }).disabled(dirty || e.saving))
        .child(el().grow(1.));
    let selected_show = controller_show(s, &l.snapshot, &e.id);
    let running_segment = l.snapshot.program_segment.as_ref().filter(|(id, _)|
        l.snapshot.program_kind == "show" && Some(id.as_str()) == selected_show);
    let mounted = (running_segment.is_some() || (selected_show.is_none() && l.snapshot.program_kind == "set"))
        && p.mounted_set.as_ref() == Some(&e.id)
        && l.snapshot.program_layout.as_ref().unwrap_or(&p.output_layout_pair()) == &e.pair;
    if dirty {
        header = header.child(button("discard-set", "Discard edits", false, |s| {
            let e = s.editor.as_mut().unwrap();
            if !e.saving {
                e.draft = e.saved.clone();
                e.fields();
                e.changed();
            }
        }));
    }
    if dirty {
        header = header.child(button("save-set", "Save set", true, |s| {
            if let (Some(l), Some(e)) = (&s.live, &mut s.editor) {
                e.save(l.handle.clone());
            }
        }).disabled(!e.ready || e.saving));
    }
    header = header.child(title(
        if e.saving {
            "Working…"
        } else if dirty {
            "Unsaved changes"
        } else if mounted {
            "✓ On output"
        } else if e.ready {
            "Private preview"
        } else {
            "Preparing preview"
        },
        11.,
        500.,
        if mounted { MINT } else { MUTED },
    ));
    if !mounted {
        let action = if let Some((id, segment)) = running_segment {
            Some(RoomCommand::ShowLayout {
                show: id.clone(), segment: segment.clone(), layout: Some(e.pair.clone()),
            })
        } else if let Some(id) = selected_show {
            p.show_entry_segment(id).map(|segment| RoomCommand::RunSegment {
                show: id.into(), segment: segment.id.clone(), paused: true, restart: true,
                layout: Some(e.pair.clone()),
            })
        } else {
            Some(RoomCommand::SetMount { id: Some(e.id.clone()), layout: Some(e.pair.clone()) })
        };
        if let Some(cmd) = action {
            header = header.child(button("show-set", "Take to Program", true, move |s| {
                s.set_selection = None;
                s.send(cmd.clone());
            }).disabled(!e.ready || dirty || e.saving));
        }
    }
    header = header.child(button("close-editor", "Done", false, close));
    let horizontal_rule = || el().w_full().h(1.).fill(color(theme::SEAM));
    let vertical_rule = || el().w(1.).h_full().fill(color(theme::SEAM));
    root = root.child(theme::frosted(col()).padding(10.).child(header)).child(horizontal_rule());
    let wide = library_width > 0.;
    let mut layouts = row().key("set-layouts").min_w(0.).gap(5.);
    layouts = if wide { layouts.flex_wrap() } else { layouts.items_center() };
    let choices = p.draft_layout_choices(&e.id, &e.draft);
    let current_label = choices.iter().find(|choice| choice.pair == e.pair)
        .map(|choice| choice.label.as_str()).unwrap_or(&e.pair.landscape).to_owned();
    let query = e.layout_search.text.trim().to_lowercase();
    // An edited draft must use its own composition for layout thumbnails.
    let poster_id = if dirty && !e.ready { "" } else { e.id.as_str() };
    let draft_version = dirty.then_some((e.opened, e.draft_version));
    let mut visible = 0;
    for choice in choices {
        if wide && !query.is_empty() && !choice.label.to_lowercase().contains(&query) {
            continue;
        }
        visible += 1;
        let pair = choice.pair;
        let thumb_w = if wide { 85. } else { 42. };
        let image = s.set_library.shot_image(l, poster_id, &e.draft, draft_version, &pair.landscape, thumb_w, thumb_w * 9. / 16.);
        let status = panels::LayoutStatus::for_pair(&l.snapshot, &e.draft, &pair);
        let key = format!("editor-layout-{}", pair.landscape);
        layouts = layouts.child(panels::layout_tile(key, &choice.label, image, status, pair == e.pair, wide)
            .w(if wide { 95. } else { 146. }).disabled(e.saving).on_press(move |s: &mut Studio| {
                let e = s.editor.as_mut().unwrap();
                if !e.saving && e.pair != pair {
                    e.text_changes();
                    e.pair = pair.clone();
                    e.fields();
                    e.refresh_preview();
                }
            }));
    }
    if visible == 0 && wide {
        layouts = layouts.child(title("No matching layouts", 12., 500., MUTED));
    }
    let layout_browser = if wide {
        theme::frosted(col()).key("editor-library").w(library_width).min_h(0.).padding(11.).gap(10.)
            .child(title(format!("Layouts   {}",visible), 14., 650., TEXT))
            .child(text_input(&e.layout_search, TextStyle::new(12., 450.)).key("editor-layout-search")
                .label("Search layouts").placeholder("Search layouts", color(MUTED)).px(6.).h(27.)
                .radius(5.).fill(color(SURFACE)).color(color(TEXT))
                .on_edit(|s: &mut Studio| &mut s.editor.as_mut().unwrap().layout_search))
            .child(col().grow(1.).min_h(0.).scroll(Default::default()).child(layouts))
    } else {
        layouts.h(45.).px(8.).fill(color(PANEL)).scroll_x()
    };
    let mut center = col().min_w(0.).min_h(0.).fill(color(BG));
    let ratios = [
        p.canvas.landscape.width as f32 / p.canvas.landscape.height.max(1) as f32,
        p.canvas.vertical.width as f32 / p.canvas.vertical.height.max(1) as f32,
    ];
    let preview_width = if stacked { mw } else { mw - inspector - library_width };
    let h = ((preview_width - 50.).max(1.) / (ratios[0] + ratios[1]))
        .min((mh * if stacked { 0.31 } else { 0.70 }).max(1.))
        .max(1.);
    let mut monitors = row().gap(12.).padding(12.).self_center();
    for (i, label) in ["Landscape", "Portrait"].iter().enumerate() {
        let mut screen = el()
            .size(h * ratios[i], h)
            .fill(color(BG))
            .border(1., color(if e.output == i { MINT } else { theme::SEAM }))
            .native_surface(&l.surfaces[i], SurfaceFit::Fit);
        let layout_id = e.pair.ids()[i];
        if let (Some(layout), Some(bounds)) =
            (e.draft.layouts.get(layout_id), e.bounds.get(layout_id))
        {
            let size = [p.canvas.landscape, p.canvas.vertical][i];
            let sx = h * ratios[i] / size.width.max(1) as f32;
            let sy = h / size.height.max(1) as f32;
            visit_layout(
                &layout.root,
                &mut vec![],
                &layout.root.id,
                &mut |node, path, key| {
                    if matches!(node.content, Content::Source { .. }) {
                        if let Some(rect) = bounds.get(key) {
                            let path = path.to_vec();
                            let selected = i == e.output && e.source_picker.as_ref() == Some(&path);
                            let mut guide = el()
                                .key(format!("guide-{i}-{key}"))
                                .role("button")
                                .label(control_label(&node.id))
                                .absolute(rect.x as f32 * sx, rect.y as f32 * sy)
                                .size(rect.width as f32 * sx, rect.height as f32 * sy);
                            if selected {
                                guide = guide.border(1., color(TEXT));
                            }
                            screen = std::mem::replace(&mut screen, el()).child(guide.on_press(
                                move |s: &mut Studio| {
                                    let e = s.editor.as_mut().unwrap();
                                    if !e.saving {
                                        e.text_changes();
                                        if e.output != i {
                                            e.output = i;
                                            e.fields();
                                        }
                                        e.inspector = InspectorPage::Sources;
                                        e.source_picker = Some(path.clone());
                                    }
                                },
                            ));
                        }
                    }
                },
            );
        }
        monitors = monitors.child(
            col()
                .gap(4.)
                .key(format!("editor-output-{i}"))
                .role("button")
                .focusable(true)
                .label(*label)
                .child(screen)
                .child(title(
                    *label,
                    11.,
                    550.,
                    if e.output == i { TEXT } else { MUTED },
                ))
                .on_press(move |s: &mut Studio| {
                    let e = s.editor.as_mut().unwrap();
                    if !e.saving && e.output != i {
                        e.text_changes();
                        e.output = i;
                        e.fields();
                    }
                }),
        );
    }
    center = center.center().child(monitors);
    if !e.error.is_empty() {
        root = root.child(col().px(12.).py(5.).child(text(e.error.clone()).font(TextStyle::new(12., 500.)).color(color(0xffadb3)).wrap()));
    }
    if e.saving {
        root = root.child(title("Saving…", 12., 500., MUTED));
    }
    let mut fields = col()
        .key("editor-fields")
        .grow(1.)
        .min_h(0.)
        .gap(9.)
        .padding(13.)
        .child(title("On-screen text", 13., 600., TEXT));
    for (i, f) in e.fields.iter().enumerate() {
        fields = fields.child(
            col()
                .gap(4.)
                .child(title(&f.label, 11., 500., MUTED))
                .child(
                    text_input(&f.input, TextStyle::new(13., 450.))
                        .key(format!("editor-text-{i}"))
                        .label(&*f.label)
                        .h(30.)
                        .w_full()
                        .border(1., color(0x263443))
                        .py(6.)
                        .radius(5.)
                        .px(6.)
                        .fill(color(SURFACE))
                        .color(color(TEXT))
                        .on_edit(move |s: &mut Studio| {
                            &mut s.editor.as_mut().unwrap().fields[i].input
                        }),
                ),
        );
    }
    let mut sources = col()
        .key("set-inspector")
        .w_full()
        .padding(10.)
        .gap(7.)
        .child(title("Source assignments", 13., 600., TEXT));
    if e.fields.is_empty() {
        fields = fields.child(title("No text fields in this layout", 12., 500., MUTED));
    }
    let mut framing = col().padding(12.).gap(8.).min_w(0.);
    let layout = e.pair.ids()[e.output];
    if let Some(auth) = e.draft.layouts.get(layout) {
        let mut slots = Vec::new();
        visit_layout(&auth.root, &mut vec![], "", &mut |n, path, _| {
            if let Content::Source { source, fit } = &n.content {
                slots.push((path.to_vec(), control_label(&n.id), source.clone(), *fit))
            }
        });
        framing = framing.child(title(
            format!("{}   ·   {} × {}", ["Landscape", "Portrait"][e.output], auth.width, auth.height),
            12., 500., MUTED,
        ));
        if !slots.is_empty() {
            framing = framing.child(title("Source framing", 13., 600., TEXT));
        }
        if slots.is_empty() {
            sources = sources.child(title("No source slots in this layout", 12., 500., MUTED));
        }
        let has_guest = slots.iter().any(|(_, _, source, _)| source == "rtc-guest")
            || auth.root.children.iter().any(|n| n.id == "stage-guest");
        for (i, (path, label, source, fit)) in slots.into_iter().enumerate() {
            let mut line = col()
                .padding(8.)
                .border(1., color(0x263443))
                .fill(color(0x111b25))
                .radius(7.)
                .gap(5.)
                .child(title(&label, 12., 550., MUTED).w(135.));
            let picker = path.clone();
            line = line.child(button(
                format!("editor-slot-{i}"),
                source_name(p, &source),
                false,
                move |s| {
                    let e = s.editor.as_mut().unwrap();
                    e.source_picker = if e.source_picker.as_ref() == Some(&picker) {
                        None
                    } else {
                        Some(picker.clone())
                    };
                },
            ));
            let mut fits = row().gap(3.).flex_wrap();
            for mode in [Fit::Contain, Fit::Cover, Fit::Stretch] {
                let path = path.clone();
                fits = fits.child(button(
                    format!("fit-{i}-{mode:?}"),
                    format!("{mode:?}"),
                    mode == fit,
                    move |s| {
                        let e = s.editor.as_mut().unwrap();
                        if let Some(Node {
                            content: Content::Source { fit, .. },
                            ..
                        }) = node_at_mut(&mut e.draft, e.pair.ids()[e.output], &path)
                        {
                            *fit = mode;
                            e.changed();
                        }
                    },
                ));
            }
            framing = framing.child(title(&label, 12., 500., MUTED)).child(fits);
            sources = sources.child(line);
            if e.source_picker.as_ref() == Some(&path) {
                let mut choices = col().gap(4.);
                for source in p
                    .production
                    .sources
                    .keys()
                    .filter(|key| key.as_str() != "rtc-guest" && crate::set_slots::visual_source(p, key))
                    .map(String::as_str)
                    .chain(std::iter::once("rtc-guest"))
                {
                    let source = source.to_owned();
                    let path = path.clone();
                    choices =
                        choices.child(button(format!("assign-{i}-{source}"), source_name(p, &source), false, {
                            let source = source.to_owned();
                            move |s| {
                                let e = s.editor.as_mut().unwrap();
                                assign_slot(&mut e.draft, e.pair.ids()[e.output], &path, &source);
                                e.source_picker = None;
                                e.changed();
                            }
                        }));
                }
                sources = sources
                    .child(choices);
                if path.len() == 1 && auth.root.children[path[0]].id == "stage-guest" {
                    let index = path[0];
                    sources = sources.child(button(
                        "remove-stage-guest",
                        "Remove slot",
                        false,
                        move |s| {
                            let e = s.editor.as_mut().unwrap();
                            if let Some(l) = e.draft.layouts.get_mut(e.pair.ids()[e.output]) {
                                l.root.children.remove(index);
                                if let Flow::Row { sizes, .. } | Flow::Column { sizes, .. } =
                                    &mut l.root.flow
                                {
                                    sizes.remove(index);
                                }
                                e.fields();
                                e.changed();
                            }
                        },
                    ));
                }
            }
        }
        if !has_guest {
            sources = sources.child(button("add-stage-guest", "Add guest slot", false, |s| {
                let e = s.editor.as_mut().unwrap();
                let Some(layout) = e.draft.layouts.get_mut(e.pair.ids()[e.output]) else {
                    return;
                };
                let root = &mut layout.root;
                let frame = match &mut root.flow {
                    Flow::Overlay => Some(Rect {
                        x: layout.width as f64 * 0.08,
                        y: layout.height as f64 * 0.12,
                        width: layout.width as f64 * 0.40,
                        height: layout.height as f64 * 0.60,
                    }),
                    Flow::Grid { .. } => None,
                    Flow::Row { sizes, .. } | Flow::Column { sizes, .. } => {
                        sizes.push(Size::Weight {
                            weight: 1.,
                            min: 1.,
                            max: 65536.,
                        });
                        None
                    }
                };
                root.children.push(Node {
                    id: "stage-guest".into(),
                    style: None,
                    placement: None,
                    frame,
                    flow: Default::default(),
                    content: Content::Source {
                        source: "rtc-guest".into(),
                        fit: Fit::Contain,
                    },
                    children: vec![],
                    bindings: vec![],
                });
                e.changed();
            }));
        }
    }
    let mut tabs = controls::segmented_group("Set inspector");
    for (id, label, page) in [
        ("inspect-layout", "Layout", InspectorPage::Layout),
        ("inspect-sources", "Sources", InspectorPage::Sources),
        ("inspect-content", "Fields", InspectorPage::Fields),
        ("inspect-dock", "Dock", InspectorPage::Dock),
    ] {
        tabs = tabs.child(controls::segment(id, label, e.inspector == page, move |s| {
            s.editor.as_mut().unwrap().inspector = page;
        }));
    }
    let content = match e.inspector {
        InspectorPage::Hotkeys => hotkeys::view(e),
        InspectorPage::Layout => framing,
        InspectorPage::Sources => sources,
        InspectorPage::Fields => fields,
        InspectorPage::Dock => {
            crate::workspace::DockControl::ALL.into_iter().fold(
                col().padding(10.).gap(5.).child(title("Compact Set Controls", 13., 650., TEXT))
                    .child(title("Saved for this set in this studio", 11., 500., MUTED)),
                |panel, control| {
                    let visible = p.workspace.dock_control_visible(&e.id, control);
                    panel.child(command(format!("configure-{}", control.key()),
                        format!("{}   {}", if visible { "✓" } else { "○" }, control.label()), visible,
                        RoomCommand::Workspace { command: WorkspaceCommand::SetDockControl {
                            set: e.id.clone(), control, visible: !visible,
                        }}).checked(visible))
                })
        },
    };
    let inspector_body = theme::frosted(col()).key("editor-inspector").min_h(0.).min_w(0.)
        .child(col().padding(10.).gap(8.).child(title(current_label, 16., 630., TEXT)).child(title(if e.output==0 {"Landscape  ·  16:9"} else {"Portrait  ·  9:16"},11.,560.,MINT)).child(tabs))
        .child({
            let content = content.grow(1.).min_h(0.).scroll(Default::default());
            if e.saving { content.inert() } else { content }
        });
    let mut body = if stacked { col() } else { row() };
    if wide {
        body = body.child(layout_browser).child(vertical_rule());
    } else {
        root = root.child(layout_browser).child(horizontal_rule());
    }
    body = if stacked {
        body.child(center.h(h + 48.).min_h(h + 48.)).child(horizontal_rule()).child(inspector_body.grow(1.))
    } else {
        body.child(center.grow(1.)).child(vertical_rule()).child(inspector_body.w(inspector))
    };
    root = root.child(body.grow(1.).min_h(0.));
    modal_frame(width, height, mw, mh, root)
}

pub(super) fn source_name(p: &crate::model::RoomProject, id: &str) -> String {
    if id == "rtc-guest" {
        return "Stage guest".into();
    }
    p.lanes
        .iter()
        .find(|l| l.source == id)
        .map_or_else(|| {
            if let Some(number) = id.strip_prefix("camera-") {
                format!("Camera {number}")
            } else {
                id.into()
            }
        }, |l| l.label.clone())
}

pub(super) fn escape(s: &mut Studio) {
    if let Some(e) = s.editor.as_mut() {
        if e.picker {
            e.picker = false;
            return;
        }
    }
    close(s)
}

#[cfg(test)]
mod workbench_tests {
    use super::panels::LayoutStatus;
    use crate::model::SetLayoutPair;
    use producer_production_contract::{Role, Set, Source};

    #[test]
    fn layout_selection_and_browsing_preserve_the_running_show() {
        use super::{el, view, Editor, Live, NativeSurface, RoomCommand, Studio, StudioPerformance};
        use std::time::{Duration, Instant};

        type View = fn(&Studio, &mut rune::Cx<Studio>) -> rune::El;
        let sizes: [(f32, f32, View); 2] = [
            (1330., 800., |s, _| if s.editor.is_some() { view(s, 1330., 800.) } else { el() }),
            (600., 570., |s, _| if s.editor.is_some() { view(s, 600., 570.) } else { el() }),
        ];
        for (width, height, view) in sizes {
            let root = tempfile::tempdir().unwrap();
            let (handle, commands, _plan) = crate::engine::initial_room(root.path()).unwrap();
            let mut snapshot = handle.snapshot();
            let fixture: serde_json::Value =
                serde_json::from_str(include_str!("../../starter-sets/classic.json")).unwrap();
            let set: Set = serde_json::from_value(fixture["set"].clone()).unwrap();
            snapshot.project.production.sets.insert("classic".into(), set.clone());
            snapshot.project.production.shows.insert(
                "classic".into(), serde_json::from_value(fixture["show"].clone()).unwrap(),
            );
            snapshot.project.mount_set(Some("classic".into()), None).unwrap();
            snapshot.program_kind = "show".into();
            snapshot.program_segment = Some(("classic".into(), "interview".into()));
            snapshot.program_layout = Some(SetLayoutPair::default());
            let mut studio = Studio::new(root.path().into());
            studio.live = Some(Live {
                handle, snapshot, performance: StudioPerformance::new(0),
                clip_view: None, broadcast_view: Default::default(),
                surfaces: std::array::from_fn(|_| NativeSurface::new()),
                guest_thumbnail: NativeSurface::new(), worker: None, reviewing: Default::default(),
                previewing: Default::default(), guest_view: Default::default(), updated: Instant::now(),
            });
            let mut editor = Editor::new("classic".into(), set.clone(), set, SetLayoutPair::default());
            editor.opened = Instant::now() - Duration::from_secs(1);
            studio.editor = Some(editor);
            let mut rt = rune::Runtime::new(studio, view, (width, height), rune::Env::default());
            rt.frame(0.);
            let landscape = rt.presented("editor-output-0").unwrap().0;
            let portrait = rt.presented("editor-output-1").unwrap().0;
            let inspector = rt.presented("editor-inspector").unwrap().0;
            assert!(landscape[0] >= 0. && portrait[0] + portrait[2] <= width);
            assert!(inspector[2] > 0. && inspector[3] > 0.);
            if width > 960. {
                assert!(rt.find("editor-layout-search").is_some());
                assert!(inspector[0] >= portrait[0] + portrait[2] - 1.);
            } else {
                assert!(rt.find("editor-layout-search").is_none());
                assert!(inspector[1] >= portrait[1] + portrait[3] - 1.);
            }
            let (x, y) = rt.find("editor-layout-host-landscape").unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.05);
            let editor = rt.state.editor.as_ref().unwrap();
            assert_eq!(editor.pair.landscape, "host-landscape");
            assert!(matches!(editor.preview(), RoomCommand::SetEditPreview { layout: Some(pair), .. }
                if pair == editor.pair));
            assert!(commands.try_recv().is_err(), "A private selection sent a command to the room");

            let mut click = |id| {
                let (x, y) = rt.find(id).unwrap();
                rt.pointer_down(x, y);
                rt.pointer_up(x, y);
                rt.frame(0.05);
            };
            click("set-picker");
            click("select-classic");
            click("close-editor");
            assert!(rt.state.editor.is_none());
            let saved = &rt.state.live.as_ref().unwrap().snapshot;
            let target = super::panels::set_control_target(&rt.state, saved).unwrap();
            assert_eq!(target.show_id, Some("classic"));
            assert!(target.running);
            assert_eq!(target.pair, SetLayoutPair::default());
            assert!(matches!(commands.try_recv().unwrap().command,
                RoomCommand::SetEditPreview { id: None, draft: None, layout: None }));
            assert!(commands.try_recv().is_err(), "The editor changed Program while closing");
        }
    }

    #[test]
    fn layout_readiness_reports_both_orientations_and_only_relevant_failures() {
        let room = tempfile::tempdir().unwrap();
        let (handle, _, _) = crate::engine::initial_room(room.path()).unwrap();
        let mut snapshot = handle.snapshot();
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../starter-sets/classic.json")).unwrap();
        let set: Set = serde_json::from_value(fixture["set"].clone()).unwrap();
        let opening = SetLayoutPair {
            landscape: "opening-landscape".into(),
            vertical: "opening-vertical".into(),
        };
        let vertical_guest = SetLayoutPair {
            landscape: opening.landscape.clone(),
            vertical: "vertical".into(),
        };
        snapshot.project.production.sources.insert(
            "rtc-guest".into(),
            Source::Live { role: Role::Guest },
        );
        assert_eq!(LayoutStatus::for_pair(&snapshot, &set, &opening), LayoutStatus::Ready);
        assert_eq!(LayoutStatus::for_pair(&snapshot, &set, &vertical_guest), LayoutStatus::NeedsSource);
        snapshot.producer_rtc["phase"] = "failed".into();
        assert_eq!(LayoutStatus::for_pair(&snapshot, &set, &vertical_guest), LayoutStatus::GuestFailed);
        assert_eq!(LayoutStatus::for_pair(&snapshot, &set, &opening), LayoutStatus::Ready);
        let missing = SetLayoutPair { vertical: "deleted".into(), ..opening };
        assert_eq!(LayoutStatus::for_pair(&snapshot, &set, &missing), LayoutStatus::InvalidLayout);
    }
}

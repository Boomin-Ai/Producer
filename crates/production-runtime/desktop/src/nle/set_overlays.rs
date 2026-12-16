//! Read-only import of a named Set cue into the existing editorial protocol.
//! Titles are copies, not live references. No cue action, source read, custom
//! shader, path or controller command crosses into the edit.
use crate::model::{RoomProject, SetLayoutPair};
use anyhow::{bail, ensure, Context, Result};
use producer_production_contract::{
    controller::FieldProperty,
    editorial::{Edit, Motion, Op, Title, TitlePlacement, TitlePlate},
    Action, Content, ControlScope, Expr, Flow, Layout, Node, Property, Set, TextAlign, Value,
};

#[derive(Clone, Debug)]
pub(crate) struct Choice {
    pub set: String,
    pub cue: String,
    pub label: String,
    pub unsupported: Option<String>,
    titles: Vec<Title>,
}

impl Choice {
    pub(crate) fn operations(
        &self,
        start: u64,
        duration: u64,
        batch: uuid::Uuid,
    ) -> Result<Vec<Op>> {
        if let Some(reason) = &self.unsupported {
            bail!("{reason}");
        }
        ensure!(
            duration > 0 && start.checked_add(duration).is_some(),
            "Invalid overlay range"
        );
        Ok(self
            .titles
            .iter()
            .cloned()
            .enumerate()
            .map(|(i, mut value)| {
                value.id = format!("cue-{}-{i}", batch.simple());
                value.start = start;
                value.duration = duration;
                Op::Title { value }
            })
            .collect())
    }
}

fn mounted(project: &RoomProject) -> (&str, SetLayoutPair) {
    let id = project.mounted_set.as_deref().unwrap_or(&project.scene);
    let pair = project
        .shot_override
        .as_ref()
        .or(project.mounted_layout.as_ref())
        .filter(|p| {
            project
                .production
                .sets
                .get(id)
                .is_some_and(|set| p.exists_in(set))
        })
        .cloned()
        .unwrap_or_else(|| project.default_set_selection(id));
    (id, pair)
}

pub(crate) fn catalog(project: &RoomProject) -> Vec<Choice> {
    let (set, pair) = mounted(project);
    choices(project, set, &pair)
}

pub(crate) fn operations(
    project: &RoomProject,
    edit: &Edit,
    set: &str,
    cue: &str,
    start: u64,
    duration: u64,
) -> Result<Vec<Op>> {
    let choice = catalog(project)
        .into_iter()
        .find(|c| c.set == set && c.cue == cue)
        .context("The Set or cue changed. Choose it again.")?;
    let ops = choice.operations(start, duration, uuid::Uuid::new_v4())?;
    edit.apply(edit.revision, &ops)
        .map_err(anyhow::Error::msg)?;
    Ok(ops)
}

pub(crate) fn choices(project: &RoomProject, id: &str, pair: &SetLayoutPair) -> Vec<Choice> {
    let Some(set) = project.production.sets.get(id) else {
        return vec![];
    };
    let mut seen = std::collections::BTreeSet::new();
    set.controls
        .iter()
        .filter_map(|control| {
            if !matches!(control.scope, ControlScope::EntireSet) {
                return None;
            }
            let [Action::EmitCue { cue }] = set.actions.get(&control.action)?.as_slice() else {
                return None;
            };
            if !seen.insert(cue) {
                return None;
            }
            let (titles, unsupported) = match extract(project, id, set, pair, cue) {
                Ok(titles) => (titles, None),
                Err(e) => (vec![], Some(e.to_string())),
            };
            Some(Choice {
                set: id.into(),
                cue: cue.clone(),
                label: control.label.clone(),
                titles,
                unsupported,
            })
        })
        .collect()
}

fn extract(
    room: &RoomProject,
    id: &str,
    set: &Set,
    pair: &SetLayoutPair,
    cue: &str,
) -> Result<Vec<Title>> {
    ensure!(
        pair.exists_in(set),
        "Choose a complete landscape and portrait layout"
    );
    let one = |layout: &str| {
        let canvas = &set.layouts[layout];
        // Mirror the terminal overlay rule in visuals.rs. An independent
        // background pass is fine, but if a shader or geometry pass samples
        // the cue branch it can change every pixel of the text.
        if let Some(key) = set.output_graphs.get(layout) {
            let graph = set.graphs.get(key).context("Missing Set output graph")?;
            ensure!(
                !graph
                    .passes
                    .iter()
                    .flat_map(|pass| pass.inputs())
                    .any(|input| {
                        matches!(input, producer_production_contract::GraphInput::Layers { nodes }
                        if nodes.iter().any(|name| name == "show-cues"))
                    }),
                "This cue is processed by the Set renderer"
            );
        }
        let group = crate::global_cues::layer(canvas, cue)
            .context("This cue has no authored text group")?;
        let container = canvas
            .root
            .children
            .iter()
            .find(|n| n.id == "show-cues")
            .context("Missing cue container")?;
        ensure!(
            (1..=63).contains(&group.children.len()),
            "Choose a cue with 1 to 63 text layers"
        );
        for node in [&canvas.root, container, group] {
            let aligned = node.frame.as_ref().is_none_or(|r| {
                r.x == 0.
                    && r.y == 0.
                    && r.width == canvas.width as f64
                    && r.height == canvas.height as f64
            });
            ensure!(
                aligned
                    && matches!(node.flow, Flow::Overlay)
                    && matches!(node.content, Content::Group)
                    && node.placement.is_none(),
                "Cue uses a custom layout"
            );
            ensure!(
                node.bindings.is_empty()
                    || (std::ptr::eq(group, node)
                        && node
                            .bindings
                            .iter()
                            .all(|b| b.property == Property::Visibility
                                && matches!(
                                    b.expression,
                                    Expr::Literal {
                                        value: Value::Bool(_)
                                    }
                                ))),
                "Cue has live bindings"
            );
        }
        ensure!(
            group.style.is_none() && container.style.is_none(),
            "Styled cue containers require the Set renderer"
        );
        // Ignore material passes behind the cue. A track targeting its tree
        // or an ancestor would affect the imported text and cannot be copied.
        let root = format!("sets/{id}/layouts/{layout}/{}", canvas.root.id);
        let parent = format!("{root}/show-cues");
        let target = format!("{parent}/{cue}");
        let prefix = format!("{target}/");
        ensure!(
            !room
                .production
                .sequences
                .values()
                .flat_map(|s| &s.tracks)
                .any(|t| {
                    let path = &t.target.path;
                    path == &root || path == &parent || path == &target || path.starts_with(&prefix)
                }),
            "Animated Set layers require the Set renderer"
        );
        group
            .children
            .iter()
            .map(|node| {
                let mut node = node.clone();
                let path = format!("show-cues/{cue}/{}", node.id);
                // Match apply_controller for this node without cloning the
                // room's GPU graphs on every paint of the Assets panel.
                for (key, field) in &set.controller.fields {
                    for binding in &field.bindings {
                        if binding.path != path
                            || (!binding.layouts.is_empty()
                                && !binding.layouts.iter().any(|l| l == layout))
                        {
                            continue;
                        }
                        let current = room
                            .controller_values
                            .get(id)
                            .and_then(|m| m.get(key))
                            .filter(|v| field.input.accepts(v))
                            .cloned()
                            .unwrap_or_else(|| field.input.default_value());
                        match (binding.property, current) {
                            (FieldProperty::Text, Value::Text(text)) => {
                                if let Content::Text { value, .. } = &mut node.content {
                                    *value = text;
                                }
                            }
                            (FieldProperty::FontSize, Value::Number(size)) => {
                                if let Some(text) =
                                    node.style.as_mut().and_then(|s| s.text.as_mut())
                                {
                                    text.font_size = size;
                                }
                            }
                            _ => bail!("Unsupported cue control"),
                        }
                    }
                }
                title(canvas, &node)
            })
            .collect::<Result<Vec<_>>>()
    };
    let mut wide = one(&pair.landscape)?;
    let tall = one(&pair.vertical)?;
    ensure!(
        wide.len() == tall.len(),
        "Cue uses different portrait layers"
    );
    // Preserve authored placement in both views. Text and style are still
    // shared and the entire cue must be representable before any edit.
    for (w, mut t) in wide.iter_mut().zip(tall) {
        let portrait = TitlePlacement {
            x: t.x,
            y: t.y,
            size: t.size,
        };
        (t.x, t.y, t.size) = (w.x, w.y, w.size);
        ensure!(*w == t, "Cue uses different text or styles in portrait");
        if (w.x, w.y, w.size) != (portrait.x, portrait.y, portrait.size) {
            w.style.portrait = Some(portrait);
        }
    }
    Ok(wide)
}

/// The graphic travels with its title across trim, undo and project export.
/// Keep its geometry procedural so the snapshot needs no external media.
pub(crate) fn lower_third(t: &mut Title) {
    t.x = 0.082;
    t.y = 0.816;
    t.size = 0.052;
    t.color = "#FAFBFD".into();
    t.background = false;
    t.style.align = "left".into();
    t.style.plate = Some(TitlePlate::default());
    t.style.portrait = Some(TitlePlacement {
        x: 0.072,
        y: 0.775,
        size: 0.032,
    });
    t.style.animation.enter = Some(Motion {
        kind: "left".into(),
        frames: 10,
    });
    t.style.animation.exit = Some(Motion {
        kind: "fade".into(),
        frames: 6,
    });
}

/// The preset becomes ordinary title data as soon as it is inserted.
/// No preset name, view state or external resource is needed to edit it.
pub(crate) fn artwork(t: &mut Title, name: &str) {
    lower_third(t);
    t.style.plate = crate::render_graph::overlay::preset(name);
    t.style.font = "bold".into();
    let portrait = t.style.portrait.as_mut().unwrap();
    match name {
        "Beacon" => {
            t.text = "FIELD CAM".into();
            t.x = 0.177;
            t.y = 0.105;
            t.size = 0.032;
            t.style.align = "center".into();
            *portrait = TitlePlacement { x: 0.23, y: 0.105, size: 0.0175 };
            t.style.animation.enter.as_mut().unwrap().kind = "fade".into();
        }
        "Chapter" => {
            t.text = "ON THE ROAD".into();
            t.x = 0.5;
            t.y = 0.5;
            t.size = 0.096;
            t.style.align = "center".into();
            *portrait = TitlePlacement { x: 0.5, y: 0.5, size: 0.048 };
            t.style.animation.enter.as_mut().unwrap().kind = "zoomIn".into();
        }
        _ => {
            t.text = match name {
                "Aerie" => "Alpine Pass",
                "Meridian" => "On the road",
                _ => "Mission control",
            }.into();
            t.size = 0.057;
            portrait.size = 0.031;
        }
    }
}

fn title(layout: &Layout, node: &Node) -> Result<Title> {
    let Content::Text { value, font } = &node.content else {
        bail!(
            "{} contains artwork or a live source. Only text cues can be copied.",
            node.id
        )
    };
    ensure!(
        crate::visuals::is_system_font(font),
        "{} requires a custom font",
        node.id
    );
    ensure!(
        node.children.is_empty() && node.bindings.is_empty() && node.placement.is_none(),
        "{} uses nested layers or bindings",
        node.id
    );
    let r = node
        .frame
        .as_ref()
        .context("Text layer needs an explicit frame")?;
    let style = node.style.as_ref();
    ensure!(
        style.is_none_or(|s| s.fill.is_none()
            && s.border.is_none()
            && s.grain == 0.
            && s.radius == 0.),
        "{} has a styled surface. Only plain text is supported.",
        node.id
    );
    let text = style.and_then(|s| s.text.as_ref());
    ensure!(
        text.is_none_or(|s| s.field.is_none()),
        "{} depends on a live field",
        node.id
    );
    ensure!(
        value.len() <= 512
            && value.split('\n').count() <= 3
            && value
                .split('\n')
                .all(|line| !line.trim().is_empty() && !line.chars().any(char::is_control)),
        "{} needs one to three short lines of plain text",
        node.id
    );
    let (align, anchor) = match text.map_or(TextAlign::Left, |s| s.align) {
        TextAlign::Left => ("left", 0.),
        TextAlign::Center => ("center", 0.5),
        TextAlign::Right => ("right", 1.),
    };
    let mut title = Title {
        id: node.id.clone(),
        text: value.clone(),
        kind: "title".into(),
        background: false,
        x: (r.x + r.width * anchor) / layout.width as f64,
        y: (r.y + r.height * 0.5) / layout.height as f64,
        size: text.map_or(48., |s| s.font_size) / layout.height as f64,
        color: text.map_or_else(|| "#FFFFFF".into(), |s| s.ink.color.clone()),
        ..Title::default()
    };
    ensure!(
        (0.0..=1.).contains(&title.x)
            && (0.0..=1.).contains(&title.y)
            && (0.01..=0.30).contains(&title.size),
        "{} is outside the title placement or size range",
        node.id
    );
    title.style.align = align.into();
    title.style.font = if text.is_none_or(|s| s.weight >= 600) {
        "bold"
    } else {
        "sans"
    }
    .into();
    title.style.opacity = text.map_or(1., |s| s.ink.opacity);
    Ok(title)
}

#[cfg(test)]
pub(crate) fn example() -> Result<RoomProject> {
    use serde_json::json;
    let mut room = RoomProject::demo();
    let design = json!({"op":"authorSet","id":"panel-set","looks":[{"id":"duo","layers":[]}],
        "controller":{"fields":{"person":{"label":"Guest","input":{"kind":"text","default":"Guest name"},
            "bindings":[{"path":"show-cues/guest/name","property":"text"}]}}},
        "globalCues":[{"id":"guest","label":"Guest label","layers":[
            {"id":"name","landscape":[0.1,0.7,0.8,0.1],"vertical":[0.1,0.4,0.8,0.1],
                "content":{"kind":"text","value":"Guest name"},
                "style":{"text":{"fontSize":54,"weight":700,"ink":{"color":"#FFDD55","opacity":0.8},"align":"center"}}},
            {"id":"role","landscape":[0.1,0.8,0.8,0.1],"vertical":[0.1,0.6,0.8,0.1],
                "content":{"kind":"text","value":"Host"}}]},
            {"id":"mixed","label":"Mixed badge","layers":[
              {"id":"title","landscape":[0.1,0.6,0.8,0.1],"vertical":[0.1,0.6,0.8,0.1],"content":{"kind":"text","value":"Live badge"}},
              {"id":"art","landscape":[0.2,0.6,0.8,0.1],"vertical":[0.1,0.6,0.8,0.1],"content":{"kind":"group"}}]}]});
    crate::authored_set::prepare(&room, design)?.install(&mut room)?;
    room.mount_set(Some("panel-set".into()), None)?;
    room.controller_values
        .entry("panel-set".into())
        .or_default()
        .insert("person".into(), Value::Text("Guest on this episode".into()));
    Ok(room)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_graph_can_supply_a_background_but_cannot_process_copied_text() -> Result<()> {
        use producer_production_contract::{GraphInput, GraphPass};
        let mut room = example()?;
        let layout = room.mounted_layout.as_ref().unwrap().vertical.clone();
        let set = room.production.sets.get_mut("panel-set").unwrap();
        let graph = set.graphs.get_mut(&set.output_graphs[&layout]).unwrap();
        graph.passes = vec![GraphPass::Fragment {
            id: "art".into(),
            shader: String::new(),
            inputs: vec![],
            params: Default::default(),
            fields: Default::default(),
        }];
        assert!(catalog(&room)[0].unsupported.is_none());
        let set = room.production.sets.get_mut("panel-set").unwrap();
        let graph = set.graphs.get_mut(&set.output_graphs[&layout]).unwrap();
        if let GraphPass::Fragment { inputs, .. } = &mut graph.passes[0] {
            inputs.push(GraphInput::Layers {
                nodes: vec!["show-cues".into()],
            });
        }
        assert!(catalog(&room)[0]
            .unsupported
            .as_deref()
            .is_some_and(|message| message.contains("Set renderer")));
        Ok(())
    }

    #[test]
    fn set_text_copy_is_editable_atomic_and_never_mutates_room() -> Result<()> {
        let room = example()?;
        let before = serde_json::to_vec(&room)?;
        let choices = catalog(&room);
        assert_eq!(choices.len(), 2);
        assert!(
            choices[0].unsupported.is_none(),
            "{:?}",
            choices[0].unsupported
        );
        assert!(choices[1].unsupported.is_some());
        let first = Edit::default();
        for cue in ["mixed", "unknown"] {
            assert!(operations(&room, &first, "panel-set", cue, 5, 24).is_err());
        }
        assert!(operations(&room, &first, "panel-set", "guest", 5, 0).is_err());
        assert!(operations(&room, &first, "different", "guest", 5, 24).is_err());
        let ops = operations(&room, &first, "panel-set", "guest", 5, 24)?;
        let draft = first
            .apply(first.revision, &ops)
            .map_err(anyhow::Error::msg)?;
        assert_eq!(draft.titles.len(), 2);
        let name = &draft.titles[0];
        assert_eq!(name.text, "Guest on this episode");
        assert_eq!(name.color, "#FFDD55");
        assert_eq!(name.style.opacity, 0.8);
        assert!((name.y - 0.75).abs() < 0.00001);
        let tall = name.projected(true);
        assert!((tall.y - 0.45).abs() < 0.00001);
        assert!((tall.size * room.canvas.vertical.height as f64 - 54.).abs() < 0.00001);
        assert_eq!(name.style.align, "center");
        assert_eq!(name.start, 5);
        assert_eq!(name.duration, 24);
        let mut changed = name.clone();
        changed.text = "Edited in post".into();
        let draft = draft
            .apply(draft.revision, &[Op::Title { value: changed }])
            .map_err(anyhow::Error::msg)?;
        assert_eq!(draft.titles[0].text, "Edited in post");
        assert_eq!(draft.titles[1].text, "Host");
        assert_eq!(before, serde_json::to_vec(&room)?);
        Ok(())
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires a detached six-shot fixture and its operator-provided SHA256"]
fn private_plate_and_cue_on_camera_frames() -> Result<()> {
    use super::{ffmpeg, render, storage};
    use sha2::{Digest, Sha256};
    use std::{
        env, fs,
        io::Write,
        path::PathBuf,
        process::{Command, Stdio},
    };
    let root = PathBuf::from(
        env::var_os("PRODUCER_MONITOR_FIXTURE").context("Choose a detached private edit")?,
    );
    let expected = env::var("PRODUCER_MONITOR_SHA256")?;
    ensure!(root.is_absolute());
    let path = root.join("Editorial/current.json");
    let digest = || -> Result<String> { Ok(format!("{:x}", Sha256::digest(fs::read(&path)?))) };
    ensure!(digest()? == expected, "Detached fixture changed");
    let (edit, paths) = storage::load(&root)?.context("Missing fixture")?;
    ensure!(edit.clips.len() == 6 && edit.titles.is_empty());
    let room = example()?;
    let mut ops = operations(&room, &edit, "panel-set", "guest", 0, edit.duration())?;
    // Independent copied titles. Move the two cue lines into a heading and
    // keep the native lower third on the bottom edge of each composition.
    for (i, op) in ops.iter_mut().enumerate() {
        let Op::Title { value: t } = op else {
            bail!("Unexpected cue operation");
        };
        // The image can be nearly white under either label. Draw an opaque
        // two-tone corner bug from the same editable plate primitive.
        t.y = [0.093, 0.143][i];
        t.text = ["FIELD NOTES", "ROAD TRIP"][i].into();
        t.size = [0.026, 0.024][i];
        t.x = 0.077;
        t.color = ["#142033", "#F9FBFF"][i].into();
        t.style.font = "bold".into();
        t.style.opacity = 1.;
        t.style.align = "left".into();
        t.style.plate = Some(TitlePlate {
            graph: None,
            width: 0.235,
            height: 0.051,
            opacity: 1.,
            fill: ["#76E0C2", "#101A2E"][i].into(),
            accent: ["#76E0C2", "#101A2E"][i].into(),
        });
        t.style.portrait = Some(TitlePlacement {
            x: 0.08,
            y: [0.085, 0.135][i],
            size: [0.016, 0.015][i],
        });
    }
    let mut plate = Title {
        id: "road-name".into(),
        text: "On the road together".into(),
        start: 0,
        duration: edit.duration(),
        ..Default::default()
    };
    lower_third(&mut plate);
    ops.push(Op::Title { value: plate });
    let draft = edit
        .apply(edit.revision, &ops)
        .map_err(anyhow::Error::msg)?;
    for (index, c) in edit.clips.iter().enumerate() {
        let at = c.start + c.duration / 2;
        for portrait in [false, true] {
            let (w, h) = render::size(portrait, true);
            let frame = |e: &Edit| -> Result<Vec<u8>> {
                let output =
                    render::command(e, &paths, at, 1, render::Target::FullPicture(portrait))?
                        .output()?;
                ensure!(
                    output.status.success() && output.stdout.len() == w * h * 3 / 2,
                    "Missing HD frame {at}, portrait={portrait}"
                );
                Ok(output.stdout)
            };
            let camera = frame(&edit)?;
            let overlay = frame(&draft)?;
            let changes = |top: usize, bottom: usize| {
                let range = (top * h / 100 * w)..(bottom * h / 100 * w);
                overlay[range.clone()]
                    .iter()
                    .zip(&camera[range])
                    .filter(|(a, b)| a.abs_diff(**b) > 5)
                    .count()
            };
            let heading = changes(5, 22);
            let band = changes(69, 90);
            ensure!(
                heading > 240 && band > w * h / 35 && changes(25, 66) == 0,
                "Unexpected composite at {at}, portrait={portrait}, heading={heading}, band={band}"
            );
            eprintln!("Frame {at} {w}x{h}: {heading} cue pixels, {band} lower-third pixels, center unchanged");
            if let (3, Some(dir)) = (index, env::var_os("PRODUCER_INSPECTOR_TEST_PNG_DIR")) {
                let dir = PathBuf::from(dir);
                ensure!(dir.is_absolute() && dir.symlink_metadata()?.is_dir());
                let file = dir.join(if portrait {
                    "road-title-tall.png"
                } else {
                    "road-title-wide.png"
                });
                let mut encoder = Command::new(ffmpeg())
                    .args([
                        "-nostdin",
                        "-v",
                        "error",
                        "-n",
                        "-f",
                        "rawvideo",
                        "-pixel_format",
                        "nv12",
                        "-video_size",
                        &format!("{w}x{h}"),
                        "-i",
                        "pipe:0",
                        "-vf",
                        "scale=iw/2:ih/2",
                        "-frames:v",
                        "1",
                        "-threads",
                        "1",
                        "-f",
                        "image2",
                        "-update",
                        "1",
                    ])
                    .arg(file)
                    .stdin(Stdio::piped())
                    .spawn()?;
                let write = encoder.stdin.take().unwrap().write_all(&overlay);
                ensure!(encoder.wait()?.success());
                write?;
            }
        }
    }
    ensure!(digest()? == expected && edit.titles.is_empty());
    Ok(())
}

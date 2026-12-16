//! Assistant dock. All pictures reuse studio monitor textures; none imply
//! approval to attach a frame to a conversation.
use super::*;
use crate::rune_studio::{
    panel_frame as frame,
    panels::{clips, glyph, scenes},
    rehearsal,
};

fn column_width(w: f32, h: f32) -> Option<f32> {
    (w >= 640. && h >= 262.).then(|| (w * 0.40).clamp(240., 460.).min((h - 110.) * 16. / 9.))
}

pub(super) fn layout(s: &Studio, w: f32, h: f32) -> El {
    if h <= 92. {
        return compact(s);
    }
    if s.compact_view(PanelId::Assistant) || s.panel_view(PanelId::Assistant)==crate::workspace::PanelView::Focus {
        return conversation(s, false, w, h);
    }
    let context = column_width(w, h).and_then(|width| {
        let live = s.live.as_ref()?;
        let project = &live.snapshot.project;
        let scene = project.room_scenes.get(&project.active_scene)?;
        let inner = width - 2. * frame::INSET;
        let mut panel = col()
            .key("assistant-context")
            .min_w(0.)
            .gap(frame::GAP)
            .padding(frame::INSET)
            .w(width)
            .child(
                row()
                    .h(24.)
                    .items_center()
                    .gap(frame::GAP)
                    .child(glyph("screen", 15., MUTED))
                    .child(title("Studio", 12., 650., TEXT).grow(1.))
                    .child(title(
                        format!("{} scenes", project.room_scenes.len()),
                        11.,
                        500.,
                        MUTED,
                    )),
            );
        // Without a Program monitor, reuse the low-rate scene taps where
        // available. Do not hold or display a stale Program frame.
        let show_scene = (live.handle.monitor_outputs.load(Ordering::Relaxed) & 1 != 0
            || rehearsal::active_live(live)
            || project.workspace.panel_mounted(PanelId::Scenes))
            && !live.snapshot.edit_on_output
            && !live.snapshot.previewing;
        let mut remaining = h - 130.;
        if show_scene {
            panel = panel.child(scenes::picture(
                s,
                &project.active_scene,
                inner,
                inner * 9. / 16.,
            ));
            remaining -= inner * 9. / 16.;
        }
        panel = panel.child(
            row()
                .items_center()
                .gap(frame::GAP)
                .child(title(&scene.name, 14., 660., TEXT).grow(1.))
                .child(frame::status("Current scene", true)),
        );
        if let Some((state, _)) = &live.clip_view {
            let status = if state.enabled && state.ready {
                format!("Rolling · {}:{:02}", state.elapsed / 60, state.elapsed % 60)
            } else if state.enabled {
                "Buffering…".to_owned()
            } else {
                "Buffer off".to_owned()
            };
            panel = panel.child(
                row()
                    .items_center()
                    .h(26.)
                    .gap(frame::GAP)
                    .child(glyph("clip", 14., MUTED))
                    .child(
                        title(
                            format!("{} recent clips", state.recent.len()),
                            11.,
                            500.,
                            MUTED,
                        )
                        .grow(1.),
                    )
                    .child(frame::status(&status, state.enabled && state.ready)),
            );
        }
        if project.workspace.panel_mounted(PanelId::Clips) {
            if let Some(selection) = clips::context(s, inner, remaining) {
                panel = panel.child(selection);
            }
        }
        Some((
            width,
            col()
                .w(width)
                .min_h(0.)
                .fill(color(theme::ROW))
                .radius(frame::RADIUS)
                .clip_rounded(frame::RADIUS)
                .child(panel)
                .scroll(Default::default()),
        ))
    });
    match context {
        Some((width, side)) => row()
            .key("assistant-wide")
            .min_h(0.)
            .h(0.)
            .grow(1.)
            .min_w(0.)
            .gap(frame::GAP)
            .child(side)
            .child(col().w(0.).grow(1.).min_w(0.).min_h(0.).child(conversation(
                s,
                false,
                w - width - frame::GAP,
                h,
            ))),
        None => conversation(s, false, w, h),
    }
}

pub(super) fn prompts(choices: &[(&str, &str)], full: bool) -> El {
    let mut body = (if full { col() } else { row() })
        .key("assistant-suggestions")
        .gap(frame::GAP)
        .min_w(0.);
    for (index, &(label, prompt)) in choices.iter().enumerate() {
        let key = format!("suggest-{index}");
        let value = prompt.to_owned();
        let pick = move |s: &mut Studio| {
            let existing = s.chat.input.text.trim();
            if !existing.contains(value.as_str()) {
                s.chat.input = TextEdit::new(if existing.is_empty() {
                    value.clone()
                } else {
                    format!("{existing} {value}")
                });
            }
        };
        body = body.child(if full {
            row()
                .key(key)
                .role("button")
                .label(label.to_owned())
                .focusable(true)
                .min_w(0.)
                .items_center()
                .padding(frame::INSET)
                .gap(frame::INSET)
                .radius(frame::RADIUS)
                .fill(color(theme::ROW))
                .hover_fill(color(theme::GRIP_HOVER))
                .focus_ring(2., 2., color(MINT))
                .child(
                    col()
                        .w(0.)
                        .grow(1.)
                        .min_w(0.)
                        .gap(3.)
                        .child(title(label, 12., 630., TEXT))
                        .child(paragraph(prompt, 11., MUTED)),
                )
                .child(glyph("chevron-right", 13., MINT))
                .on_press(pick)
        } else {
            action(key, label, false, pick).help(prompt.to_owned())
        });
    }
    if full {
        body
    } else {
        body.scroll_x()
    }
}

// The private studio can rehearse the same review/apply path with no account,
// tool call or mock response. Choosing a shot never changes Program by itself.
fn draft_scene(s: &mut Studio, id: &str) {
    if !rehearsal::active(s) || s.chat.busy() || s.chat.proposal.is_some() {
        return;
    }
    let Some(live) = &s.live else { return };
    let snap = &live.snapshot;
    let project = &snap.project;
    if id == project.active_scene || !project.room_scenes.contains_key(id) {
        return;
    }
    s.chat.generation += 1;
    s.chat.status.clear();
    s.chat.room_reviewed = false;
    s.chat.proposal = Some(Proposal::Room {
        revision: snap.revision,
        previews: Vec::new(),
        command: RoomCommand::SceneTake {
            from: project.active_scene.clone(),
            id: id.to_owned(),
            mix_ms: 0,
        },
    });
}

pub(super) fn shots(s: &Studio, w: f32, h: f32) -> El {
    let Some(live) = s.live.as_ref() else {
        return el();
    };
    let project = &live.snapshot.project;
    let shelf = h < 230. && w >= 440.;
    let mut choices = (if shelf { row() } else { col() })
        .key("assistant-shots")
        .min_w(0.)
        .gap(frame::GAP);
    let ids = project.ordered_scenes();
    let rows = s.compact_view(PanelId::Assistant);
    let large = !rows && w >= 290. && (h > 360. || (shelf && w >= 840. && h >= 182.));
    let thumb = if large { 104. } else { 64. };
    for id in ids.iter().filter(|id| **id != project.active_scene) {
        let scene = &project.room_scenes[id];
        let target = id.clone();
        let mut item = row()
            .key(format!("assistant-draft-{id}"))
            .role("button")
            .label(format!("Draft a cut to {}", scene.name))
            .focusable(true)
            .min_w(0.)
            .padding(frame::GAP)
            .gap(frame::INSET)
            .items_center()
            .radius(frame::RADIUS)
            .fill(color(theme::ROW))
            .hover_fill(color(theme::GRIP_HOVER))
            .focus_ring(2., 2., color(MINT))
            .on_press(move |s: &mut Studio| draft_scene(s, &target));
        if !rows { item = item.child(scenes::picture(s, id, thumb, thumb * 9. / 16.)); }
        if shelf {
            let count = ids.len().saturating_sub(1).max(1) as f32;
            item = item.w(((w - 20. - (count - 1.) * frame::GAP) / count).max(170.));
        }
        let mut caption =
            col()
                .min_w(0.)
                .w(0.)
                .grow(1.)
                .gap(3.)
                .child(title(&scene.name, 13., 640., TEXT));
        if large {
            let instruction = match id.as_str() {
                "host" => "Introduce the next question",
                "guest" => "Stay with the answer",
                "route" => "Cut away to the road",
                "studio" => "Frame both speakers",
                _ => "Preview this shot",
            };
            caption = caption.child(title(instruction, 11., 480., MUTED));
        }
        choices = choices.child(item.child(caption).child(glyph("chevron-right", 13., MINT)));
    }
    let mut body = col().min_w(0.).gap(frame::INSET);
    if !shelf && h > 200. {
        body = body
            .child(title(
                "Choose the next shot",
                if large { 18. } else { 14. },
                680.,
                TEXT,
            ))
            .child(paragraph(
                "Review a cut before it goes to Program.",
                12.,
                MUTED,
            ));
    }
    if ids.len() < 2 {
        return body.child(paragraph("Add another scene to draft a cut.", 12., MUTED));
    }
    body.child(if shelf { choices.scroll_x() } else { choices })
}

pub(super) fn shot_review(s: &Studio, id: &str, from: &str, revision: u64, w: f32, h: f32) -> El {
    let mut card = col()
        .key("assistant-proposal")
        .min_w(0.)
        .padding(frame::INSET)
        .gap(frame::GAP)
        .radius(frame::RADIUS)
        .fill(color(theme::ROW));
    let cancel = action("assistant-close-review", "Discard", false, |s| {
        if s.chat.busy() {
            return;
        }
        s.chat.dismiss_review(&mut s.nle);
        s.chat.proposal = None;
        s.chat.status.clear();
    })
    .disabled(s.chat.busy());
    let Some(live) = &s.live else {
        return card.child(cancel);
    };
    let p = &live.snapshot.project;
    if revision != live.snapshot.revision
        || from != p.active_scene
        || !p.room_scenes.contains_key(id)
    {
        return card
            .child(paragraph(
                "Studio changed. Discard this draft and pick another shot.",
                12.,
                TEXT,
            ))
            .child(cancel);
    }
    let name = &p.room_scenes[id].name;
    let reviewed = s.chat.room_reviewed;
    let mut details =
        col()
            .min_w(0.)
            .gap(frame::GAP)
            .child(title(format!("Cut to {name}"), 14., 650., TEXT));
    let primary = if reviewed {
        details = details.child(title(
            "Private preview · Program unchanged",
            11.,
            500.,
            MINT,
        ));
        action("apply-proposal", "Take to Program", true, apply)
    } else {
        if h > 200. {
            details = details.child(paragraph(
                "Preview the new scene before switching Program.",
                12.,
                MUTED,
            ));
        }
        action("review-edits", "Preview cut", true, |s| {
            s.chat.review(&mut s.nle);
        })
    };
    details = details.child(
        row()
            .gap(frame::GAP)
            .child(primary.disabled(s.chat.busy()))
            .child(cancel)
            .scroll_x(),
    );
    if reviewed {
        if h <= 240. && w >= 416. {
            let width = ((h - 90.) * 16. / 9.).clamp(80., 144.);
            return card.child(
                row()
                    .gap(frame::INSET)
                    .items_center()
                    .min_w(0.)
                    .child(scenes::picture(s, id, width, width * 9. / 16.))
                    .child(details.w(0.).grow(1.)),
            );
        }
        let width = (w - 42.).clamp(56., (h - 175.).max(54.) * 16. / 9.);
        card = card.child(scenes::picture(s, id, width, width * 9. / 16.));
    }
    card.child(details)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assistant_prompts_prefill_without_sending_or_replacing_typed_work() {
        fn view<const W: u16, const H: u16>(s: &Studio, _: &mut Cx<Studio>) -> El {
            layout(s, W as f32, H as f32)
        }
        for (w, h, render) in [
            (
                266.,
                482.,
                view::<266, 482> as fn(&Studio, &mut Cx<Studio>) -> El,
            ),
            (784., 185., view::<784, 185>),
        ] {
            let mut studio = Studio::new(PathBuf::new());
            studio.chat.input = TextEdit::new("For Friday".to_owned());
            let mut rt = rune::Runtime::new(studio, render, (w, h), rune::Env::default());
            rt.frame(0.);
            rt.settle_all();
            for key in [
                "assistant-header",
                "assistant-logs",
                "assistant-input",
                "send-turn",
                "suggest-0",
            ] {
                let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
                assert!(x >= 0. && x < w && y >= 0. && y < h, "{key} at {x}, {y}");
            }
            let (x, y) = rt.find("suggest-0").unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.1);
            assert!(rt.state.chat.input.text.starts_with("For Friday "));
            assert!(rt.state.chat.history.is_empty());
            assert!(!rt.state.chat.busy());
        }
    }

    #[test]
    fn panel_chat_keeps_unsent_work_on_sign_in_and_receives_replies_in_the_same_thread() {
        let root = tempfile::tempdir().unwrap();
        let (handle, commands, _) = engine::initial_room(root.path()).unwrap();
        let mut studio = Studio::new(root.path().into());
        studio.live = Some(Live {
            snapshot: handle.snapshot(),
            handle,
            performance: StudioPerformance::new(0),
            clip_view: Some(Default::default()),
            broadcast_view: Default::default(),
            surfaces: std::array::from_fn(|_| NativeSurface::new()),
            guest_thumbnail: NativeSurface::new(),
            worker: None,
            reviewing: Default::default(),
            previewing: Default::default(),
            guest_view: Default::default(),
            updated: Instant::now(),
        });
        let message = "Suggest a cut.";
        studio.chat.input = TextEdit::new(message.to_owned());
        studio.chat.account = Account::Disconnected;
        studio.show_chat=true;
        submit(&mut studio);
        assert!(studio.show_chat && !studio.chat.busy());
        assert_eq!(studio.chat.input.text, message);
        assert!(studio.chat.history.is_empty());
        let live = studio.live.as_ref().unwrap();
        let chat = &mut studio.chat;
        // Simulate replies arriving through the ordinary worker channel. No network.
        let receive = |chat: &mut Chat, nle: &mut crate::nle::Session, result| {
            let (tx, rx) = mpsc::channel();
            chat.rx = Some(rx);
            chat.turn = Some(Arc::new(Turn::new(1)));
            assert!(tx.send(result).is_ok());
            assert!(chat.tick(live, None, false, None, nle));
        };
        chat.history.push(("user".into(), message.into()));
        chat.input = TextEdit::default();
        receive(
            chat,
            &mut studio.nle,
            Err(anyhow::anyhow!("Choose Connect ChatGPT first.")),
        );
        assert!(chat.history.is_empty());
        assert_eq!(chat.input.text, message);
        chat.account = Account::Connected;
        chat.history.push(("user".into(), message.into()));
        chat.input = TextEdit::new("Next question".to_owned());
        receive(
            chat,
            &mut studio.nle,
            Ok(Answer {
                reply: serde_json::from_value(json!({"message":"Stay on the guest."})).unwrap(),
                candidate: None,
            }),
        );
        assert_eq!(chat.input.text, "Next question");
        assert_eq!(chat.history.len(), 2);
        assert_eq!(chat.history[1].1, "Stay on the guest.");
        assert!(!chat.busy());
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn assistant_switches_from_quick_bar_to_context_without_touching_output() {
        let root = tempfile::tempdir().unwrap();
        let (handle, commands, _) = engine::initial_room(root.path()).unwrap();
        let mut snapshot = handle.snapshot();
        snapshot.project.remember_scene_set();
        let other = snapshot.project.add_scene().unwrap();
        let from = snapshot.project.active_scene.clone();
        let revision = snapshot.revision;
        let mut state = Studio::new(root.path().into());
        state.live = Some(Live {
            handle,
            snapshot,
            performance: StudioPerformance::new(0),
            clip_view: Some(Default::default()),
            broadcast_view: Default::default(),
            surfaces: std::array::from_fn(|_| NativeSurface::new()),
            guest_thumbnail: NativeSurface::new(),
            worker: None,
            reviewing: Default::default(),
            previewing: Default::default(),
            guest_view: Default::default(),
            updated: Instant::now(),
        });
        let mut rt = rune::Runtime::new(
            state,
            |s, _| {
                if let Some(Proposal::Room {
                    revision,
                    command: RoomCommand::SceneTake { id, from, .. },
                    ..
                }) = &s.chat.proposal
                {
                    shot_review(s, id, from, *revision, 500., 185.)
                } else if s.show_chat {
                    layout(s, 820., 410.)
                } else {
                    layout(s, 820., 48.)
                }
            },
            (820., 410.),
            rune::Env::default(),
        );
        rt.frame(0.);
        assert!(rt.find("assistant-open").is_some());
        assert!(rt.find("assistant-quick").is_none());
        assert!(rt.find("assistant-context").is_none());
        rt.update(|s, _| s.show_chat = true);
        rt.frame(0.1);
        assert!(rt.find("assistant-context").is_some());
        assert!(rt.find("assistant-input").is_some());
        assert!(rt.find("assistant-quick").is_none());
        rt.update(move |s, _| {
            s.chat.proposal = Some(Proposal::Room {
                revision,
                previews: Vec::new(),
                command: RoomCommand::SceneTake {
                    id: other,
                    from,
                    mix_ms: 0,
                },
            });
        });
        rt.frame(0.2);
        rt.settle_all();
        assert!(rt.find("apply-proposal").is_none());
        let (x, y) = rt.find("review-edits").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.3);
        assert!(rt.find("apply-proposal").is_some());
        rt.update(|s, _| s.live.as_mut().unwrap().snapshot.revision += 1);
        rt.frame(0.4);
        assert!(rt.find("apply-proposal").is_none());
        let (x, y) = rt.find("assistant-close-review").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.5);
        assert!(rt.state.chat.proposal.is_none());
        assert!(commands.try_recv().is_err());
    }
}

mod desk;
use super::*;
use super::panel_frame as frame;
use super::rehearsal;
use crate::assistant::{self, Reply, Turn};
use crate::assistant_image::Attachment;
use crate::model::SetLayoutPair;
use anyhow::{bail, Context as AnyContext, Result};
use producer_production_contract::Set;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
enum Proposal {
    Timeline(assistant::timeline::Proposal),
    Set {
        id: String,
        old: Set,
        draft: Set,
        layout: SetLayoutPair,
    },
    Room {
        revision: u64,
        previews: Vec<(String, rune::Pixels, rune::Pixels)>,
        command: RoomCommand,
    },
}
fn request(handle: &Handle, c: RoomCommand) -> Result<()> {
    let reply = handle.request(c)?;
    if reply["ok"] != true {
        bail!(
            "{}",
            reply["error"].as_str().unwrap_or("Studio rejected edit")
        )
    }
    Ok(())
}
fn register_image(handle: &Handle, image: &Attachment) -> Result<()> {
    if let Some((id, asset)) = &image.asset {
        use producer_production_core::commands::{Command, Operation};
        if handle.snapshot().project.production.assets.get(id) != Some(asset) {
            let result = request(
                handle,
                RoomCommand::Document {
                    command: Command::Transaction {
                        operations: vec![Operation::AddAsset {
                            id: id.clone(),
                            value: asset.clone(),
                        }],
                    },
                },
            );
            if result.is_err()
                && handle.snapshot().project.production.assets.get(id) != Some(asset)
            {
                result?;
            }
        }
    }
    Ok(())
}
fn prepare(
    room_root: &std::path::Path,
    s: &Snapshot,
    id: &str,
    pair: &SetLayoutPair,
    reply: &Reply,
    candidate: &mut Option<Value>,
    base: &Value,
    turn: &assistant::Turn,
) -> Result<Option<Proposal>> {
    if let Some(timeline) = &reply.timeline {
        return Ok(Some(Proposal::Timeline(timeline.clone())));
    }
    if let Some(v) = &reply.room_command {
        *candidate = Some(v.clone());
        let mut previews = Vec::new();
        let command = if matches!(v["op"].as_str(), Some("authorSet" | "editAuthoredSet" | "recoverAuthoredSet")) {
            let candidate = crate::authored_set::prepare(&s.project, v.clone())?;
            let mut project = s.project.clone();
            candidate.install(&mut project)?;
            let id = candidate.id();
            crate::render_graph::inspect(&project.production.sets[id])?;
            let scratch = tempfile::tempdir()?;
            for (label, dir) in crate::posters::authored_pairs_in(room_root,&project,id,scratch.path(),384,|label| {
                turn.check()?;
                turn.step(&format!("Render {label}"));
                Ok(())
            })? {
                let thumbnail = |file: &str| -> Result<rune::Pixels> {
                    let bitmap = image::open(dir.join(file))?.to_rgba8();
                    let pixels = rune::Pixels::new();
                    pixels.set(bitmap.width(),bitmap.height(),bitmap.into_raw());
                    Ok(pixels)
                };
                previews.push((label,thumbnail("landscape.png")?,thumbnail("portrait.png")?));
            }
            turn.record("rehearsal", serde_json::from_slice(&std::fs::read(scratch.path().join("rehearsal.json"))?)?)?;
            RoomCommand::ApplyAuthoredDesign { revision: s.revision, candidate: Arc::new(candidate) }
        } else {
            let command = assistant::room_action(v.clone())?;
            match &command {
                RoomCommand::Workspace { command } => { s.project.workspace.clone().apply_studio(command.clone())?; }
                RoomCommand::CameraGrade { source, grade } => s.project.validate_grade(source, *grade)?,
                RoomCommand::Document { command: transaction } => {
                    let mut project = s.project.clone();
                    project.command(transaction.clone())?;
                    for (id, set) in &project.production.sets {
                        if s.project.production.sets.get(id) != Some(set) {
                            crate::render_graph::inspect(set)?;
                        }
                    }
                }
                _ => {}
            }
            command
        };
        return Ok(Some(Proposal::Room {
            revision: s.revision,
            previews,
            command,
        }));
    }
    if reply.edits.is_empty() {
        return Ok(None);
    }
    let old = s
        .project
        .production
        .sets
        .get(id)
        .context("Select a set first")?
        .clone();
    let value = candidate.insert(if base.is_null() { serde_json::to_value(&old)? } else { base.clone() });
    for (i, edit) in reply.edits.iter().enumerate() {
        assistant::apply_edit(value, edit)
            .with_context(|| format!("Edit {} at {}", i + 1, edit.path))?;
    }
    let draft: Set = serde_json::from_value(value.clone())?;
    let choices = s.project.draft_layout_choices(id, &draft);
    let pair = choices
        .iter()
        .find(|c| {
            c.pair
                .ids()
                .iter()
                .any(|key| !old.layouts.contains_key(*key))
        })
        .or_else(|| choices.iter().find(|c| &c.pair == pair))
        .or_else(|| choices.first())
        .context("Draft needs a landscape and portrait preview")?;
    let pair = &pair.pair;
    turn.step("Check render graphs");
    crate::render_graph::inspect(&draft)?;
    let mut candidate_project = engine::set_edit_project(&s.project, id, &draft)?;
    candidate_project.mount_set(Some(id.into()), Some(pair.clone()))?;
    candidate_project.live_set()?.compile()?;
    Ok(Some(Proposal::Set {
        id: id.into(),
        old,
        draft,
        layout: pair.clone(),
    }))
}

struct Answer {
    reply: Reply,
    candidate: Option<Proposal>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Account {
    #[default]
    Unchecked,
    Checking,
    Connected,
    Disconnected,
    Waiting,
    Unavailable,
}
impl Account {
    fn label(self) -> &'static str {
        match self {
            Self::Unchecked | Self::Checking => "Checking account…",
            Self::Connected => "ChatGPT connected",
            Self::Disconnected => "Connect ChatGPT",
            Self::Waiting => "Signing in…",
            Self::Unavailable => "Retry account check",
        }
    }
}

fn receive<T>(job: &mut Option<mpsc::Receiver<Result<T>>>, ended: &str) -> Option<Result<T>> {
    let result = match job.as_ref()?.try_recv() {
        Ok(value) => value,
        Err(mpsc::TryRecvError::Empty) => return None,
        Err(mpsc::TryRecvError::Disconnected) => Err(anyhow::anyhow!("{ended}")),
    };
    *job = None;
    Some(result)
}

#[derive(Default)]
pub(super) struct Chat {
    pub input: TextEdit,
    pub(super) history: Vec<(String, String)>,
    pub(super) voice: super::voice::Voice,
    proposal: Option<Proposal>,
    chips: Vec<assistant::Chip>,
    receipts: BTreeMap<usize, Arc<Turn>>,
    expanded_checks: BTreeSet<usize>,
    started: Option<Instant>,
    status: String,
    progress: String,
    account: Account,
    account_job: Option<mpsc::Receiver<Result<(bool, bool, Option<String>)>>>,
    account_retry: Option<Instant>,
    account_error: String,
    log_job: Option<mpsc::Receiver<Result<()>>>,
    attachment_job: Option<mpsc::Receiver<Result<Attachment>>>,
    attachments: Vec<Attachment>,
    attachment_menu: bool,
    frame_approval: Option<crate::nle::review::Approval>,
    picking_image: bool,
    requested_review: bool,
    applying: Option<mpsc::Receiver<Result<Option<String>>>>,
    saved_authored_set: Option<String>,
    room_reviewed: bool,
    turn: Option<Arc<Turn>>,
    generation: u64,
    rx: Option<mpsc::Receiver<Result<Answer>>>,
}
impl Chat {
    pub(super) fn busy(&self) -> bool {
        self.turn.is_some() || self.applying.is_some() || self.requested_review
    }
    pub(super) fn attach_voice_receipt(&mut self, row: usize, turn: Arc<Turn>) {
        self.receipts.insert(row, turn);
    }
    fn latest(&self) -> Option<&Turn> {
        self.receipts.values().next_back().map(Arc::as_ref)
    }
    fn check_account(&mut self, connect: bool) {
        self.account_action(move || {
            if connect { assistant::connect().map(|_| ()) } else { Ok(()) }
        });
    }
    fn account_action(&mut self, operation: impl FnOnce() -> Result<()> + Send + 'static) {
        if self.account_job.is_some() {
            return;
        }
        self.account_retry = None;
        self.account_error.clear();
        self.account = Account::Checking;
        let (tx, rx) = mpsc::channel();
        self.account_job = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(operation().and_then(|_| assistant::account_status()));
        });
    }
    fn start(
        &mut self,
        live: &Live,
        selected: Option<(String, SetLayoutPair)>,
        nle: &mut crate::nle::Session,
    ) {
        if self.busy() || self.picking_image || self.attachment_job.is_some() {
            return;
        }
        let mut prompt = self.input.text.trim().to_owned();
        if prompt.is_empty() {
            if self.attachments.is_empty() {
                return;
            }
            prompt = if self.attachments.iter().any(|image| image.asset.is_some()) {
                "Place the attached production image in the set."
            } else {
                "Suggest a set design inspired by the attached image."
            }
            .into();
        }
        if matches!(self.account, Account::Waiting | Account::Disconnected | Account::Unavailable) {
            self.status = "Connect ChatGPT, then send your message. Your draft is still here.".into();
            return;
        }
        if prompt.len() > 4096 {
            self.status = "Shorten the prompt to 4,096 bytes and try again.".into();
            return;
        }
        let snapshot = live.handle.snapshot();
        let (id, pair) = selected
            .filter(|(id, _)| snapshot.project.production.sets.contains_key(id))
            .or_else(|| {
                snapshot.project.mounted_set.clone().map(|id| {
                    let pair = snapshot
                        .project
                        .mounted_layout
                        .clone()
                        .unwrap_or_else(|| snapshot.project.default_set_selection(&id));
                    (id, pair)
                })
            })
            .unwrap_or_default();
        // Approval belongs to this send only, tied to the exact frame and tab.
        let permission = self.frame_approval.take()
            .filter(|p| *p == crate::nle::review::Approval::capture(nle));
        let editorial = (nle.visible || permission.is_some() || assistant::timeline::relevant(&prompt)
            || matches!(self.proposal, Some(Proposal::Timeline(_))))
            .then(|| assistant::timeline::Snapshot {
                edit: nle.edit.clone(),
                playhead: nle.timeline_position(),
                selected: nle.selected.clone().or_else(|| {
                    nle.ui.selected_title_id()
                        .filter(|id| nle.edit.titles.iter().any(|title| title.id == *id))
                        .map(str::to_owned)
                }),
            });
        let permission_label = permission.as_ref().map(|p|p.label());
        let scope = editorial.as_ref().map(|_| assistant::timeline::Scope::new(nle,permission)
            .with_set_overlays(&snapshot.project,&id,&pair));
        self.generation += 1;
        let mut turn = Turn::new(self.generation);
        match crate::assistant_log::Journal::start(
            &live.handle.root,
            self.generation,
            json!({"setId":id,"prompt":prompt,"layout":pair,"scene":snapshot.project.active_scene,
                "roomRevision":snapshot.revision,"build":env!("CARGO_PKG_VERSION"),
                "attachments":self.attachments.iter().map(|image| json!({
                    "name":image.name,"assetId":image.asset.as_ref().map(|(id,_)| id)
                })).collect::<Vec<_>>()}),
        ) {
            Ok(j) => turn.journal = Some(j),
            Err(e) => {
                self.status = format!("{e:#}");
                return;
            }
        }
        self.dismiss_review(nle);
        let attachments = std::mem::take(&mut self.attachments);
        turn.attachment_labels = attachments
            .iter()
            .map(|image| {
                format!(
                    "{} · {}",
                    if image.asset.is_some() {
                        "Set asset"
                    } else {
                        "Inspiration"
                    },
                    image.name
                )
            })
            .collect();
        if let Some(label) = permission_label {
            turn.attachment_labels.push(format!("Approved this request · {label}"));
        }
        self.attachment_menu = false;
        self.history.push(("user".into(), prompt.to_owned()));
        self.input = TextEdit::new("");
        self.proposal = None;
        self.saved_authored_set = None;
        let turn = Arc::new(turn);
        self.turn = Some(turn.clone());
        self.receipts.insert(self.history.len() - 1, turn.clone());
        self.started = Some(Instant::now());
        self.chips.clear();
        self.status.clear();
        self.progress = "Connecting to ChatGPT".into();
        let mut snap = snapshot;
        let handle = live.handle.clone();
        let history = self.history[self.history.len().saturating_sub(24)..].to_vec();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        std::thread::spawn(move || {
            let result = (|| -> Result<Answer> {
                let mut ctx = assistant::context(&snap, &id);
                ctx["layout"] = json!(pair);
                if let Some(timeline) = &editorial {
                    ctx["timeline"] = scope.as_ref().map_or_else(||timeline.summary(),|context|context.annotate(timeline.summary()));
                }
                ctx["attachmentContent"] =
                    Value::Array(attachments.iter().flat_map(Attachment::content).collect());
                let desk = &handle.studio_audio;
                ctx["audioStatus"] = json!(desk.status());
                let count = desk.catalog(None, "", 0, 0).total;
                let audio = (0..count)
                    .step_by(64)
                    .flat_map(|offset| desk.catalog(None, "", offset, 64).items)
                    .collect::<Vec<_>>();
                ctx["resources"]["audio"] = json!(audio);
                let mut history = history;
                for attempt in 1..=2 {
                    turn.check()?;
                    turn.record("authoring_attempt", json!({"attempt":attempt}))?;
                    let reply = assistant::turn(&handle.root, &mut snap.project, &ctx, &history, &turn, editorial.as_ref(), scope.as_ref(), |image| register_image(&handle, image))?;
                    turn.check()?;
                    turn.record("proposal", json!({"attempt":attempt,"reply":reply}))?;
                    turn.step(if reply.timeline.is_some() {
                        "Prepare timeline draft"
                    } else if reply.room_command.is_some() {
                        "Validate studio change"
                    } else if reply.edits.is_empty() {
                        "Read reply"
                    } else {
                        "Prepare set draft"
                    });
                    let mut candidate = None;
                    match prepare(
                        &handle.root,
                        &snap,
                        &id,
                        &pair,
                        &reply,
                        &mut candidate,
                        &ctx["set"],
                        &turn,
                    ) {
                        Ok(p) => {
                            turn.check()?;
                            anyhow::ensure!(
                                attempt == 1 || p.is_some(),
                                "Repair returned no edits"
                            );
                            if p.is_some() {
                                turn.record("validation_passed", json!({"attempt":attempt}))?;
                            }
                            return Ok(Answer {
                                reply,
                                candidate: p,
                            });
                        }
                        Err(e) if attempt == 1 && !turn.recovered() => {
                            turn.step("Repair draft");
                            turn.record(
                                "validation_failed",
                                json!({"attempt":attempt,"error":e.to_string()}),
                            )?;
                            if reply.room_command.is_none() {
                                if let Some(doc) = candidate {
                                    ctx["set"] = doc;
                                }
                            }
                            if let Some(command) = reply.room_command.as_ref().filter(|v|matches!(v["op"].as_str(),Some("authorSet"|"editAuthoredSet"|"recoverAuthoredSet"))) {
                                ctx["resources"]["failedProposal"] = command.clone();
                                history.push(("validator".into(),format!("Validation failed: {e:#}. Your previous proposal is retained locally. Inspect failedProposal by JSON pointer as needed. Return room_command {{op:'repairProposal',edits:[...]}} with add/replace/remove patches relative to the retained command, or return a full corrected proposal.")));
                            } else {
                                history.push(("validator".into(),format!("Validation failed: {e:#}. Correct the proposed edits against the supplied draft.")));
                            }
                        }
                        Err(e) => return Err(e),
                    }
                }
                unreachable!()
            })();
            let err = result.as_ref().err().map(|e| format!("{e:#}"));
            turn.finish(err.as_deref());
            let stop = turn.stop_reason();
            let (outcome, error) = match &stop {
                Some((outcome, reason)) => (*outcome, Some(reason.as_str())),
                None => (
                    if err.is_some() { "failed" } else if turn.recovered() { "recovered" } else { "completed" },
                    err.as_deref(),
                ),
            };
            let receipt = turn.finish_log(outcome, error);
            let _ = tx.send(receipt.context("Finalize assistant log").and(result));
        });
    }
    fn cancel(&mut self, status: &str, outcome: &'static str) {
        if let Some(turn) = self.turn.take() {
            let reason = status.to_owned();
            turn.stop(outcome, status);
            std::thread::spawn(move || {
                let _ = turn.finish_log(outcome, Some(&reason));
            });
            self.generation += 1;
        }
        self.rx = None;
        self.started = None;
        self.progress.clear();
        self.status = status.into();
    }
    fn dismiss_review(&mut self, nle: &mut crate::nle::Session) {
        if matches!(self.proposal, Some(Proposal::Timeline(_))) && self.room_reviewed {
            nle.review(None);
        }
        self.room_reviewed = false;
    }
    fn review(&mut self, nle: &mut crate::nle::Session) -> bool {
        if self.busy() {
            return false;
        }
        match &mut self.proposal {
            Some(Proposal::Timeline(edit)) => {
                if !edit.prepare_review(nle) {
                    self.status = "Timeline changed. Ask for a fresh draft.".into();
                    return false;
                }
                nle.review_live(edit.review_media());
                nle.review(Some(edit.draft.clone()));
                self.room_reviewed = true;
                true
            }
            Some(Proposal::Set { .. }) => {
                self.requested_review = true;
                true
            }
            Some(Proposal::Room { .. }) => {
                self.room_reviewed = true;
                true
            }
            None => false,
        }
    }
    pub(super) fn take_review(&mut self, live: &Live) -> Option<super::editor::Editor> {
        if !std::mem::take(&mut self.requested_review) {
            return None;
        }
        let Some(Proposal::Set {
            id,
            old,
            draft,
            layout,
        }) = &self.proposal
        else {
            return None;
        };
        match super::editor::assistant_draft(
            live,
            id.clone(),
            old.clone(),
            draft.clone(),
            layout.clone(),
        ) {
            Ok(editor) => {
                self.status.clear();
                Some(editor)
            }
            Err(e) => {
                self.status = e.to_string();
                None
            }
        }
    }
    pub(super) fn saved_set(&mut self) {
        self.proposal = None;
        self.saved_authored_set = None;
        self.status = "Saved to studio".into();
    }
    fn apply(&mut self, live: &Live) {
        if self.busy() {
            return;
        }
        let Some(Proposal::Room { revision, command, .. }) = &self.proposal else {
            return;
        };
        if !self.room_reviewed {
            return;
        }
        let (revision, cmd) = (*revision, command.clone());
        let saved = match &cmd {
            RoomCommand::ApplyAuthoredDesign { candidate, .. } => Some(candidate.id().to_owned()),
            _ => None,
        };
        let h = live.handle.clone();
        let (tx, rx) = mpsc::channel();
        self.applying = Some(rx);
        self.status = "Saving to studio…".into();
        std::thread::spawn(move || {
            let result = (|| -> Result<Option<String>> {
                anyhow::ensure!(
                    h.snapshot().revision == revision,
                    "Studio changed. Ask for a fresh proposal."
                );
                request(&h, cmd)?;
                Ok(saved)
            })();
            let _ = tx.send(result);
        });
    }
    fn open_logs(&mut self, live: &Live, index: Option<usize>) {
        if self.log_job.is_some() {
            return;
        }
        let mut path = crate::assistant_log::directory(&live.handle.root);
        if let Some(id) = index
            .and_then(|i| self.receipts.get(&i))
            .and_then(|turn| turn.journal.as_ref())
            .map(|journal| &journal.id)
        {
            path.push(format!("{id}.jsonl"));
        }
        let (tx, rx) = mpsc::channel();
        self.log_job = Some(rx);
        std::thread::spawn(move || {
            let result = (|| -> Result<()> {
                anyhow::ensure!(
                    path.exists(),
                    "No assistant turns logged in this studio yet."
                );
                let mut command = std::process::Command::new("/usr/bin/open");
                if path.is_file() {
                    command.arg("-t");
                }
                anyhow::ensure!(
                    command.arg(path).status()?.success(),
                    "Could not open the assistant logs."
                );
                Ok(())
            })();
            let _ = tx.send(result);
        });
    }
    fn choose_image(&mut self, live: &Live, path: PathBuf, production: bool) {
        let handle = live.handle.clone();
        let (tx, rx) = mpsc::channel();
        self.attachment_job = Some(rx);
        std::thread::spawn(move || {
            let result = (|| -> Result<Attachment> {
                let image = crate::assistant_image::load(path, production, &handle.root)?;
                register_image(&handle, &image)?;
                Ok(image)
            })();
            let _ = tx.send(result);
        });
    }
    pub(super) fn tick(
        &mut self,
        live: &Live,
        editor: Option<&super::editor::Editor>,
        visible: bool,
        selected: Option<(String, SetLayoutPair)>,
        nle: &mut crate::nle::Session,
    ) -> bool {
        let mut changed = false;
        if self.room_reviewed && matches!(&self.proposal, Some(Proposal::Timeline(p))
            if nle.reviewed().is_none() || !p.matches_session(nle))
        {
            self.dismiss_review(nle);
            changed = true;
        }
        if visible
            // Browsing a local demo should never trigger a Keychain prompt.
            // A typed message, explicit connection, or sign-in retry opts in.
            && (!rehearsal::active_live(live) || !self.input.text.is_empty()
                || self.account != Account::Unchecked)
            && !rune::is_headless()
            && (self.account == Account::Unchecked
                || self
                    .account_retry
                    .is_some_and(|when| Instant::now() >= when))
        {
            self.check_account(false);
            changed = true;
        }
        if let Some(result) = receive(&mut self.account_job, "Assistant account check ended") {
            self.account = match result {
                Ok((true, _, _)) => {
                    if self.status.contains("Connect ChatGPT") {
                        self.status.clear();
                    }
                    Account::Connected
                },
                Ok((false, true, _)) => {
                    self.account_retry = Some(Instant::now() + Duration::from_secs(1));
                    Account::Waiting
                }
                Ok((false, false, error)) => {
                    self.account_error = error.unwrap_or_default();
                    Account::Disconnected
                }
                Err(e) => {
                    self.account_error = e.to_string();
                    Account::Unavailable
                }
            };
            changed = true;
        }
        if let Some(result) = receive(&mut self.attachment_job, "Assistant image import ended") {
            match result {
                Ok(image) => self.attachments.push(image),
                Err(e) => self.status = e.to_string(),
            }
            changed = true;
        }
        if let Some(result) = receive(&mut self.log_job, "Could not open the assistant logs.") {
            if let Err(e) = result {
                self.status = e.to_string();
            }
            changed = true;
        }
        let answer = receive(&mut self.rx, "Assistant connection ended");
        if let Some(reason) = self.turn.as_ref().and_then(|turn| turn.timeout()).filter(|_| answer.is_none()) {
            self.cancel(reason, "timed_out");
            changed = true;
        } else if let Some((started, turn)) = self.started.zip(self.turn.as_ref()) {
            let stage = turn.stage.lock().unwrap();
            let next = format!("{} · {:.1}s", *stage, started.elapsed().as_secs_f32());
            if self.progress != next {
                self.progress = next;
                changed = true;
            }
        }
        if let Some(result) = receive(&mut self.applying, "Assistant save ended") {
            match result {
                Ok(saved) => {
                    self.room_reviewed = false;
                    self.proposal = None;
                    self.status = saved.as_deref().map_or_else(
                        || "Saved to studio".into(),
                        |id| format!("Saved {} to studio", crate::model::set_label(id)),
                    );
                    self.saved_authored_set = saved;
                }
                Err(e) => self.status = e.to_string(),
            }
            changed = true;
        }
        if let Some(result) = answer {
            let turn = self.turn.take();
            self.started = None;
            self.progress.clear();
            match result {
                Ok(a) => {
                    self.chips = a.reply.suggestions;
                    self.history.push(("assistant".into(), a.reply.message));
                    self.proposal = a.candidate;
                    self.status.clear();
                }
                Err(e) => {
                    let error = e.to_string();
                    if let Some(turn) = turn {
                        turn.finish(Some(&error));
                        let cause = error.clone();
                        std::thread::spawn(move || {
                            let _ = turn.finish_log("failed", Some(&cause));
                        });
                    }
                    if error.contains("Connect ChatGPT") {
                        self.account = Account::Disconnected;
                        // The first submit can race a sign-in check. Allow a retry
                        // without entering the message twice or overwriting new typing.
                        if self.input.text.is_empty() && self.history.last().is_some_and(|(role, _)| role == "user") {
                            let (_, draft) = self.history.pop().unwrap();
                            self.receipts.remove(&self.history.len());
                            self.input = TextEdit::new(draft);
                        }
                    }
                    self.status = error;
                }
            }
            changed = true;
        }
        let queued = live
            .handle
            .assistant_requests
            .lock()
            .unwrap()
            .drain(..)
            .collect::<Vec<_>>();
        use crate::ipc::AssistantRequest::*;
        for (cmd, tx, received) in queued {
            if received.elapsed() >= Duration::from_secs(3) {
                continue;
            }
            let busy = self.busy() || editor.is_some();
            let reply = match cmd {
                AssistantStatus => {
                    let editor = editor.and_then(super::editor::Editor::assistant_review_state);
                    let timeline = match &self.proposal {
                        Some(Proposal::Timeline(edit)) => Some(json!({
                            "expected": edit.batch.expected, "operations": edit.batch.operations,
                            "duration": edit.draft.duration(), "fps": edit.draft.fps,
                            "previewing": self.room_reviewed,
                        })),
                        _ => None,
                    };
                    json!({"ok":true,"generation":self.generation,"busy":busy,"status":if self.progress.is_empty(){&self.status}else{&self.progress},"account":self.account.label(),"reviewReady":self.proposal.is_some(),"editor":editor,"timelineReview":timeline,
                        "steps":self.latest().map(|t|t.receipt()),"logTurnId":self.latest().and_then(|t|t.journal.as_ref()).map(|j|&j.id),
                        "voiceActive":self.voice.listening(),"voiceStatus":self.voice.status,"modelCalls":self.latest().map(|t|t.calls.load(Ordering::Relaxed)),
                        "reply":self.history.last().filter(|(role,_)|role=="assistant").map(|(_,msg)|msg)})
                }
                AssistantReview { generation }
                    if generation == self.generation && !busy && self.review(nle) =>
                {
                    changed = true;
                    json!({"ok":true,"status":self.status})
                }
                AssistantStop { generation }
                    if generation == self.generation && self.turn.is_some() =>
                {
                    self.cancel("Stopped", "cancelled");
                    changed = true;
                    json!({"ok":true})
                }
                AssistantSend { prompt }
                    if !busy && !prompt.trim().is_empty() && prompt.len() <= 4096 =>
                {
                    self.input = TextEdit::new(prompt);
                    self.start(live, selected.clone(), nle);
                    changed = true;
                    json!({"ok":self.turn.is_some(),"generation":self.generation})
                }
                _ => json!({"ok":false,"error":"Request is stale, busy, or invalid"}),
            };
            let _ = tx.send(reply);
        }
        changed
    }
}
impl Drop for Chat {
    fn drop(&mut self) {
        if self.turn.is_some() {
            self.cancel("Studio closed", "cancelled");
        }
    }
}

pub(super) fn target(s: &Studio, p: &crate::model::RoomProject) -> Option<(String, SetLayoutPair)> {
    let (id, pair) = super::editor::selection(s, p)?;
    let selected = s
        .set_selection
        .as_ref()
        .is_some_and(|selection| selection.scene == p.active_scene && selection.set == id);
    if selected {
        return Some((id, pair));
    }
    (p.mounted_set.as_ref() == Some(&id)).then(|| (id, p.mounted_layout.clone().unwrap_or(pair)))
}

pub(super) fn submit(s: &mut Studio) {
    if let Some(live) = &s.live {
        let selected = target(s, &live.snapshot.project);
        s.chat.start(live, selected, &mut s.nle);
    }
}

pub(super) fn close_popout(s: &mut Studio) {
    s.show_chat = false;
    s.chat.attachment_menu = false;
}

const LINE: u32 = theme::SEAM;

fn paragraph(value: &str, size: f32, ink: u32) -> El {
    text(value.to_owned())
        .font(TextStyle::new(size, 475.))
        .color(color(ink))
        .wrap()
        .min_w(0.)
}

fn action(
    key: impl Into<String>,
    label: impl Into<String>,
    active: bool,
    press: impl Fn(&mut Studio) + 'static,
) -> El {
    button(key, label, active, press)
        .h(24.)
        .hover_fill(color(if active { theme::SELECTED_HOVER } else { theme::GRIP_HOVER }))
}

fn composer(s: &Studio) -> El {
    let chat = &s.chat;
    let editing = chat.picking_image || chat.attachment_job.is_some();
    let enabled = !chat.busy()
        && !editing
        && (!chat.input.text.trim().is_empty() || !chat.attachments.is_empty());
    let mut input = field(
        "assistant-input",
        &chat.input,
        |s| &mut s.chat.input,
    )
    .single_line()
    .on_submit(move |s: &mut Studio, _| submit(s))
    .w(0.)
    .grow(1.)
    .h(28.)
    .border(1., color(LINE));
    if s.show_chat {
        input = input.autofocus();
    }
    let send = if chat.turn.is_some() {
        super::panels::tool("stop-turn", "stop", "Stop request", false, |s| {
            s.chat.cancel("Stopped", "cancelled")
        })
    } else {
        super::panels::tool(
            "send-turn",
            "stage-in",
            "Send message",
            enabled,
            move |s| submit(s),
        )
        .disabled(!enabled)
    }
    .size(28., 28.);
    row()
        .key("assistant-composer")
        .gap(5.)
        .items_center()
        .min_w(0.)
        .grow(1.)
        .child(input)
        .child(super::voice::control(s))
        .child(send)
}

pub(super) fn compact(s: &Studio) -> El {
    let label = if s.chat.turn.is_some() {
        "Working…"
    } else if s.chat.proposal.is_some() {
        "Review draft"
    } else {
        "Assistant"
    };
    let trigger = action("assistant-open", label, s.show_chat, |s| {
        if s.show_chat {
            close_popout(s);
        } else {
            s.show_chat = true;
        }
    })
    .help("Open Assistant conversation");
    row().h(34.).items_center().min_w(0.).child(trigger)
}

pub(super) fn popout(s: &Studio, from_bottom: bool, w: f32, h: f32) -> Option<El> {
    if !s.show_chat || s.editing_docks {
        return None;
    }
    let side = if from_bottom { rune::Side::Top } else { rune::Side::Bottom };
    let width = (w - 20.).clamp(180., 390.);
    let height = (h - 128.).clamp(110., 580.);
    Some(
        super::theme::overlay_surface(col())
            .key("assistant-popout")
            .role("dialog")
            .label("Studio Assistant")
            .anchored_fit("assistant-open", side, rune::Align::Start, 7.)
            .size(width, height)
            .radius(10.)
            .clip_rounded(10.)
            .modal(true, close_popout)
            .focus_return("assistant-open")
            .child(conversation(s, true, width, height)),
    )
}

fn attachment_choice(key: &str, label: &str, production: bool) -> El {
    el().key(key.to_string())
        .role("button")
        .label(label.to_string())
        .focusable(true)
        .px(8.)
        .h(24.)
        .center()
        .radius(5.)
        .fill(color(SURFACE))
        .hover_fill(color(0x223542))
        .child(title(label, 11., 500., TEXT))
        .on_press_tx(move |s: &mut Studio, tx| {
            let Some(handle) = s.live.as_ref().map(|live| live.handle.clone()) else {
                return;
            };
            if s.chat.busy()
                || s.chat.picking_image
                || s.chat.attachment_job.is_some()
                || s.chat.attachments.len() >= 3
            {
                return;
            }
            s.chat.attachment_menu = false;
            s.chat.picking_image = true;
            tx.open_file(
                rune::FileDialogOptions::default()
                    .filter("Image", &["png", "jpg", "jpeg", "webp", "gif"]),
                move |s: &mut Studio, result, _| {
                    let Some(live) = &s.live else { return };
                    if !Arc::ptr_eq(&handle, &live.handle) {
                        return;
                    }
                    s.chat.picking_image = false;
                    match result {
                        Ok(Some(path)) => s.chat.choose_image(live, path, production),
                        Ok(None) => {}
                        Err(e) => s.chat.status = e.to_string(),
                    }
                },
            );
        })
}

fn context_check(step: &Value) -> bool {
    let label = step["label"].as_str().unwrap_or_default();
    step["state"] != "failed"
        && (label.starts_with("Inspect ")
            || matches!(label, "Read ChatGPT account" | "Load available models"))
}

fn receipt(chat: &Chat, index: usize, turn: &Turn) -> El {
    let steps = turn.receipt();
    let expanded = chat.expanded_checks.contains(&index);
    let mut stack = col()
        .key(format!("assistant-turn-{index}"))
        .gap(4.)
        .min_w(0.)
        .px(5.);
    for label in &turn.attachment_labels {
        stack = stack.child(title(label, 11., 500., MUTED));
    }
    let checks: Vec<_> = steps.iter().filter(|step| context_check(step)).collect();
    let mut controls = row().gap(5.).items_center().min_w(0.);
    if !checks.is_empty() {
        let running = checks.iter().any(|step| step["state"] == "active");
        let ms = checks
            .iter()
            .filter_map(|step| step["ms"].as_u64())
            .sum::<u64>();
        let label = format!(
            "{}  Context checks ({}) · {:.1}s  {}",
            if running { "◌" } else { "✓" },
            checks.len(),
            ms as f64 / 1000.,
            if expanded { "▾" } else { "▸" }
        );
        controls = controls.child(action(
            format!("assistant-context-checks-{index}"),
            label,
            expanded,
            move |s| {
                if !s.chat.expanded_checks.remove(&index) {
                    s.chat.expanded_checks.insert(index);
                }
            },
        ));
    }
    if turn.journal.is_some() {
        controls = controls.child(
            action(
                format!("assistant-turn-log-{index}"),
                "Log",
                false,
                move |s| {
                    if let Some(live) = &s.live {
                        s.chat.open_logs(live, Some(index));
                    }
                },
            )
            .help("Open this turn's local log"),
        );
    }
    stack = stack.child(controls);
    for (step_index, step) in steps.iter().enumerate() {
        let label = step["label"].as_str().unwrap_or_default();
        if label.starts_with("Model call ") || (!expanded && context_check(step)) {
            continue;
        }
        let (mark, tint) = match step["state"].as_str() {
            Some("failed") => ("×", 0xff9185),
            Some("done") => ("✓", MINT),
            _ => ("◌", MUTED),
        };
        let label = format!(
            "{mark}  {label} · {:.1}s",
            step["ms"].as_u64().unwrap_or_default() as f64 / 1000.
        );
        stack = stack.child(
            paragraph(&label, 11., tint).key(format!("assistant-step-{index}-{step_index}")),
        );
    }
    stack
}

fn proposal_card(s: &Studio, w: f32, h: f32) -> Option<El> {
    let chat = &s.chat;
    let proposal = chat.proposal.as_ref()?;
    if let Proposal::Room { command: RoomCommand::SceneTake { id, from, .. }, revision, .. } = proposal {
        if rehearsal::active(s) {
            return Some(desk::shot_review(s, id, from, *revision, w, h));
        }
    }
    let (heading, detail) = match proposal {
        Proposal::Timeline(edit) => ("Timeline draft", edit.summary()),
        Proposal::Set { id, layout, .. } => (
            "Set draft",
            format!(
                "{} · {}",
                crate::model::set_label(id),
                crate::model::set_label(&layout.landscape)
            ),
        ),
        Proposal::Room { previews, .. } if !previews.is_empty() => ("Set draft", format!("{} layouts · Landscape and portrait", previews.len())),
        Proposal::Room { command, .. } => {
            let name = serde_json::to_value(command)
                .ok()
                .and_then(|v| v["op"].as_str().map(str::to_owned))
                .unwrap_or_default();
            let caption = match name.as_str() {
                "addInput" | "configureInput" => "Source configuration",
                "sceneAdd" | "sceneSelect" => "Scene change",
                "scaffoldSet" | "setMount" => "Set selection",
                "workspace" => "Dock layout",
                "studioAudio" => "Studio audio",
                "canvasView" | "canvasSize" => "Studio output",
                _ => "Studio document",
            };
            ("Studio change", caption.to_string())
        }
    };
    let reviewed = chat.room_reviewed;
    let review_label = if matches!(proposal, Proposal::Timeline(_)) {
        "Preview timeline"
    } else if matches!(proposal, Proposal::Set { .. }) {
        "Preview set edits"
    } else {
        "Review change"
    };
    let mut card = col()
        .key("assistant-proposal")
        .border(1., color(LINE))
        .radius(frame::RADIUS)
        .fill(color(theme::ROW))
        .padding(9.)
        .gap(6.)
        .min_w(0.)
        .child(title(heading, 12., 650., TEXT))
        .child(paragraph(&detail, 11., MUTED));
    if let Proposal::Room { command, previews, .. } = proposal {
        if chat.room_reviewed && !previews.is_empty() {
            card = card.child(paragraph("Test inputs · blue host, amber guest",11.,MUTED));
            for (label,landscape,portrait) in previews {
                card=card.child(title(label,12.,650.,TEXT)).child(row().gap(4.)
                    .child(el().size(136.,77.).pixels_fit(landscape,SurfaceFit::Fit))
                    .child(el().size(44.,77.).pixels_fit(portrait,SurfaceFit::Fit)));
            }
        } else if chat.room_reviewed {
            card = card.child(
                paragraph(
                    &serde_json::to_string_pretty(command).unwrap_or_default(),
                    11.,
                    MUTED,
                )
                .selectable(true),
            );
        }
    }
    if let Proposal::Timeline(edit) = proposal {
        if !edit.matches_session(&s.nle) {
            return Some(card.child(paragraph("Timeline changed. Ask for a fresh draft.", 11., MUTED)));
        }
        if reviewed {
            card = card.child(paragraph("Private preview · Program unchanged", 11., MINT));
            for line in edit.changes.iter() {
                card = card.child(paragraph(line, 11., TEXT));
            }
            let after = s.nle.reviewed().is_some_and(|draft| std::ptr::eq(draft, edit.draft.as_ref()));
            card = card.child(row().gap(4.)
                .child(action("timeline-review-before", "Before", !after, |s| {
                    let current = s.nle.edit.clone();
                    s.nle.review(Some(current));
                }))
                .child(action("timeline-review-after", "After", after, |s| {
                    s.chat.review(&mut s.nle);
                })));
            return Some(card.child(action("apply-proposal", edit.label(), true, apply).disabled(!after))
                .child(action("assistant-close-review", "Cancel preview", false, |s| {
                    s.chat.dismiss_review(&mut s.nle);
                })));
        }
    }
    let controls = if reviewed {
        row()
            .gap(6.)
            .child(action("apply-proposal", "Apply to studio", true, apply).disabled(chat.busy()))
            .child(
                action("assistant-close-review", "Done reviewing", false, |s| {
                    s.chat.dismiss_review(&mut s.nle);
                })
                .disabled(chat.busy()),
            )
    } else {
        row().gap(6.).child(
            action("review-edits", review_label, false, |s| {
                s.chat.review(&mut s.nle);
            })
            .disabled(chat.busy()),
        )
    };
    Some(card.child(controls.scroll_x()))
}

/// Use the same revision checks and approval path as the Assistant dock.
pub(super) fn timeline_review(s: &Studio) -> El {
    let mut bar = row().key("timeline-review").w_full().items_center().px(8.).h(35.).gap(6.).scroll_x()
        .child(title("Private preview", 12., 600., MINT));
    let Some(Proposal::Timeline(edit)) = &s.chat.proposal else { return bar };
    let after = s.nle.reviewed().is_some_and(|draft| std::ptr::eq(draft, edit.draft.as_ref()));
    bar = bar.child(action("draft-before", "Before", !after, |s| {
        s.nle.review(Some(s.nle.edit.clone()));
    })).child(action("draft-after", "After", after, |s| { s.chat.review(&mut s.nle); }))
      .child(action("draft-accept", edit.label(), true, apply).disabled(!after || s.chat.busy()))
      .child(action("draft-dismiss", "Cancel", false, |s| s.chat.dismiss_review(&mut s.nle)));
    if after && !s.nle.review_ranges.is_empty() {
        let position = s.nle.position;
        let ranges = &s.nle.review_ranges;
        let index = ranges.partition_point(|r| r.0 <= position) % ranges.len();
        let at = ranges[index].0;
        bar = bar.child(action("draft-next", "Next change", false, move |s| s.nle.seek(at)));
    }
    for line in edit.changes.iter() {
        bar = bar.child(title(line.clone(), 11., 500., MUTED));
    }
    bar
}

fn apply(s: &mut Studio) {
    if let Some(Proposal::Timeline(edit)) = &s.chat.proposal {
        if s.chat.busy() || !s.chat.room_reviewed ||
            !s.nle.reviewed().is_some_and(|draft| std::ptr::eq(draft, edit.draft.as_ref()))
        {
            return;
        }
        let edit = edit.clone();
        s.chat.dismiss_review(&mut s.nle);
        if !edit.matches_session(&s.nle) {
            s.chat.status = "Timeline changed. Ask for a fresh draft.".into();
            return;
        }
        if edit.commit(&mut s.nle) {
            s.chat.proposal = None;
            s.chat.status = if edit.selecting() { "Timeline selected." } else {
                "Applied to timeline. Use Undo to revert the batch."
            }.into();
        } else {
            s.chat.status = "Timeline changes could not be saved.".into();
        }
    } else if let Some(live) = &s.live {
        s.chat.apply(live);
    }
}

fn model_call(chat: &Chat) -> Option<El> {
    let clock = *chat.latest()?.call_clock.lock().unwrap();
    let (number, start, duration) = clock?;
    let elapsed = duration.unwrap_or_else(|| start.elapsed());
    let label = format!("Model call {number}");
    let phase = chat
        .progress
        .strip_prefix(&format!("{label} · "))
        .and_then(|status| status.rsplit_once(" · ").map(|(phase, _)| phase))
        .unwrap_or("");
    Some(
        row()
            .key("assistant-call-indicator")
            .role("status")
            .label(label.clone())
            .h(18.)
            .gap(6.)
            .items_center()
            .min_w(0.)
            .child(title(label, 11., 600., MUTED))
            .child(title(phase, 11., 450., MUTED).grow(1.))
            .child(title(
                format!("{:.1}s", elapsed.as_secs_f32()),
                11.,
                500.,
                MUTED,
            )),
    )
}

pub(super) fn logs_button() -> El {
    action("assistant-logs", "Logs", false, |s| {
        if let Some(live) = &s.live {
            s.chat.open_logs(live, None);
        }
    })
    .help("Open local assistant logs")
}

pub(super) fn desk(s: &Studio, w: f32, h: f32) -> El {
    if s.show_chat { compact(s) } else { desk::layout(s, w, h) }
}

#[cfg(test)]
pub(super) fn panel(s: &Studio, popout: bool) -> El {
    conversation(s, popout, 390., 580.)
}

fn conversation(s: &Studio, popout: bool, w: f32, h: f32) -> El {
    let chat = &s.chat;
    let local = rehearsal::active(s);
    let account = match chat.account {
        Account::Unchecked if local => action("assistant-account-action", "Connect ChatGPT", false,
            |s| s.chat.check_account(true)).help("Use ChatGPT for this private rehearsal"),
        Account::Disconnected | Account::Unavailable => {
            let connect = chat.account == Account::Disconnected;
            action(
                "assistant-account-action",
                chat.account.label(),
                connect,
                move |s| s.chat.check_account(connect),
            )
            .self_start()
        }
        Account::Connected => row().gap(5.).items_center()
            .child(frame::status(if w < 285. { "ChatGPT" } else { "ChatGPT connected" }, true))
            .child(action("assistant-sign-out", "Sign out", false, |s| {
                s.chat.account_action(assistant::sign_out);
            }).disabled(chat.busy())),
        state => title(
            state.label(),
            11.,
            500.,
            if state == Account::Connected {
                MINT
            } else {
                MUTED
            },
        ),
    };
    let active_set = s
        .live
        .as_ref()
        .and_then(|live| target(s, &live.snapshot.project))
        .map(|(id, _)| id);
    let target = match &chat.proposal {
        Some(Proposal::Set { id, .. }) => Some(id.as_str()),
        Some(Proposal::Timeline(_)) => Some("timeline"),
        None if s.nle.visible => Some("timeline"),
        _ => active_set.as_deref(),
    };
    let mut header = row().key("assistant-header").items_center().min_w(0.)
        .gap(frame::GAP).px(frame::INSET).h(if h < 180. { 29. } else { frame::BAR });
    if (popout || s.header_label(PanelId::Assistant) || local) && w >= 278. {
        header = header.child(super::panels::glyph("assistant-bubble", 16., MINT));
        if w >= 370. {
            header = header.child(title("Assistant", 13., 650., TEXT));
        }
    }
    header = header.child(account);
    if w >= 415. {
        header = header.child(title(target.map_or_else(|| "Studio".into(), crate::model::set_label),
            11., 500., MUTED).grow(1.));
    }
    header = header.child(el().grow(1.)).child(logs_button());
    if popout {
        header = header.child(action("close-chat", "×", false, close_popout)
            .label("Close Assistant conversation").help("Close Assistant conversation"));
    }
    let mut transcript = col().gap(frame::INSET).padding(frame::INSET).min_w(0.);
    let focus = !popout && s.panel_view(PanelId::Assistant) == crate::workspace::PanelView::Focus;
    if local && !focus && chat.proposal.is_none() && !chat.busy() && !chat.attachment_menu {
        if rehearsal::broadcast(s) && s.live.as_ref().is_some_and(|l| l.snapshot.project.workspace.panel_mounted(PanelId::Publish)) {
            if chat.history.is_empty() {
                let name = super::panels::clips::current(s).map_or("your clip", |(clip,_)|clip.name.as_str());
                let caption = format!("Draft two captions for the Attention Is Currency clip {name:?}. Ask for missing context. Do not publish.");
                let hook = format!("Suggest three opening hooks for {name:?} from Attention Is Currency. Ask what was said before quoting anyone.");
                transcript = transcript.child(title("Prepare a post",14.,650.,TEXT))
                    .child(title("Review your prompt before sending.",11.,500.,MUTED).wrap())
                    .child(desk::prompts(&[("Draft captions",&caption),("Suggest opening hooks",&hook)],true));
            }
        } else {
            transcript = transcript.child(desk::shots(s, w, h));
        }
    }
    if !chat.voice.status.is_empty() {
        transcript = transcript.child(paragraph(&chat.voice.status, 11., MINT));
    }
    if !chat.account_error.is_empty() && chat.account_error != chat.status {
        transcript = transcript.child(paragraph(&chat.account_error, 11., MUTED));
    }
    for (index, (role, message)) in chat.history.iter().enumerate() {
        let from_user = role == "user";
        let card = col()
            .key(format!("assistant-message-{index}"))
            .gap(4.)
            .padding(8.)
            .min_w(0.)
            .radius(frame::RADIUS)
            .fill(color(if from_user { SURFACE } else { theme::ROW }))
            .child(title(
                if from_user { "You" } else { "Assistant" },
                10.,
                650.,
                if from_user { MINT } else { MUTED },
            ))
            .child(paragraph(message, 13., TEXT).selectable(true));
        transcript = transcript.child(card);
        if let Some(turn) = chat.receipts.get(&index) {
            transcript = transcript.child(receipt(chat, index, turn));
        }
    }
    if !chat.status.is_empty() {
        transcript = transcript.child(
            paragraph(&chat.status, 12., MUTED)
                .key("assistant-status")
                .role("status"),
        );
    }
    if let Some((id, live)) = chat.saved_authored_set.as_ref().zip(s.live.as_ref()) {
        let output = &live.snapshot;
        let project = &output.project;
        if output.program_kind == "set" && project.mounted_set.as_ref() == Some(id) {
            transcript = transcript.child(
                paragraph("On output", 12., MINT)
                    .key("assistant-saved-set-output")
                    .role("status"),
            );
        } else if project.production.sets.contains_key(id) {
            let id = id.clone();
            transcript = transcript.child(
                action("assistant-show-saved-set", "Show on output", true, move |s| {
                    s.set_selection = None;
                    s.send(RoomCommand::SetMount { id: Some(id.clone()), layout: None });
                })
                .self_start()
                .disabled(chat.busy()),
            );
        }
    }
    if !chat.progress.is_empty()
        && !chat.progress.starts_with("Model call ")
        && !chat.progress.starts_with("Inspect ")
    {
        transcript = transcript.child(
            paragraph(&chat.progress, 11., MUTED)
                .key("assistant-progress")
                .role("status"),
        );
    }
    if let Some(card) = proposal_card(s, w, h) {
        transcript = transcript.child(card);
    }
    let mut footer = col()
        .key("assistant-footer")
        .min_w(0.)
        .padding(if h < 180. { 4. } else { frame::INSET })
        .gap(frame::GAP);
    if let Some(call) = model_call(chat) {
        if h < 180. { transcript = transcript.child(call); }
        else { footer = footer.child(call); }
    }
    let initial = if s.nle.visible && s.nle.capture.ready() > 0 {
        [
            ("Cut highlight", "Inspect the live recording. Cut the selected range or the last 15 available seconds into a new private highlight timeline."),
            ("Find a quote", "Inspect the live recording transcript and cut the strongest complete quote into a new private timeline with timed captions."),
            ("Edit selection", "Suggest improvements to the selected timeline clip."),
        ]
    } else if s.nle.visible {
        [
            ("Make a rough cut", "Build a rough cut on the timeline from my imported assets."),
            ("Edit selection", "Suggest improvements to the selected timeline clip."),
            ("Find a sound bite", "Inspect the timeline transcripts and suggest a strong opening quote."),
        ]
    } else if target.is_some() {
        [
            ("Refine this Set", "Help me refine this set for my show."),
            ("Add a layout", "Design another layout for this set."),
            (
                "Design live controls",
                "Suggest live controls for this set.",
            ),
        ]
    } else {
        [
            ("Create a Set", "Help me create a set for this studio."),
            ("Plan a show", "Help me plan a show."),
            ("Help me get started", "What can I do in this studio?"),
        ]
    };
    let suggestions: Vec<_> = if chat.history.is_empty() {
        initial.to_vec()
    } else {
        chat.chips
            .iter()
            .map(|chip| (chip.label.as_str(), chip.prompt.as_str()))
            .collect()
    };
    if !focus && (!local || !chat.history.is_empty()) && !suggestions.is_empty() && chat.proposal.is_none() && !chat.busy()
        && !chat.attachment_menu && chat.attachments.is_empty() && chat.frame_approval.is_none()
    {
        if !s.compact_view(PanelId::Assistant) && chat.history.is_empty() && h >= 310. {
            transcript = transcript
                .child(title(if s.nle.visible { "Work on this timeline" } else if target.is_some() {
                    "Work on this set"
                } else { "Plan a production" }, 15., 650., TEXT))
                .child(desk::prompts(&suggestions, true));
        } else if h < 155. {
            transcript = transcript.child(desk::prompts(&suggestions, false));
        } else {
            footer = footer.child(desk::prompts(&suggestions, false));
        }
    }
    // Keep the composer and pending frame approval visible. Long messages
    // and attachment menus can scroll independently in a shallow dock.
    let mut conversation = col()
        .key("assistant-conversation").w_full().h(0.).grow(1.).min_h(0.).min_w(0.)
        .child(header).child(el().w_full().h(1.).fill(color(LINE)));
    let messages = |transcript: El, follow: bool| {
        col().key("assistant-transcript").role("log").label("Assistant messages")
            .w_full().h(0.).grow(1.).min_h(0.).child(transcript)
            .scroll(if follow { rune::ScrollSpec::stick_bottom() } else { Default::default() })
    };
    for (index, image) in chat.attachments.iter().enumerate() {
        let purpose = if image.asset.is_some() {
            "Set asset"
        } else {
            "Inspiration"
        };
        transcript = transcript.child(
            row()
                .gap(5.)
                .items_center()
                .min_w(0.)
                .child(title(format!("{purpose} · {}", image.name), 11., 500., MUTED).grow(1.))
                .child(
                    action(
                        format!("assistant-remove-image-{index}"),
                        "×",
                        false,
                        move |s| {
                            if index < s.chat.attachments.len() {
                                s.chat.attachments.remove(index);
                            }
                        },
                    )
                    .label("Remove attachment"),
                ),
        );
    }
    if chat.attachment_menu {
        transcript = transcript.child(
            row()
                .gap(5.)
                .min_w(0.)
                .child(attachment_choice(
                    "assistant-image-reference",
                    "Use as inspiration",
                    false,
                ))
                .child(attachment_choice(
                    "assistant-image-asset",
                    "Add to set",
                    true,
                ))
                .scroll_x(),
        );
    }
    if chat.attachment_menu && s.nle.visible && s.nle.reviewed().is_none() {
        let permission = crate::nle::review::Approval::capture(&s.nle);
        transcript = transcript
            .child(paragraph(&format!("Share with ChatGPT for this request only? {}. No audio.", permission.label()), 11., MUTED))
            .child(action("assistant-approve-frames", "Share review frames once", false, move |s| {
                s.chat.frame_approval = Some(permission.clone());
                s.chat.attachment_menu = false;
            }).disabled(chat.busy()));
    }
    if let Some(approved) = &chat.frame_approval {
        let fresh = *approved == crate::nle::review::Approval::capture(&s.nle);
        footer = footer.child(row().items_center().gap(4.).child(title(
            if fresh { "ChatGPT · Frames approved once" } else { "Frame changed · Sharing off" },
            11., 500., if fresh {MINT} else {MUTED}).grow(1.))
            .child(action("assistant-remove-frames", "×", false, |s| s.chat.frame_approval = None)
                .label("Remove frame sharing")));
    }
    if chat.picking_image || chat.attachment_job.is_some() {
        transcript = transcript.child(title("Adding image…", 11., 500., MUTED));
    }
    let attach = super::panels::tool(
        "assistant-attach",
        "plus",
        "Attach image or approve timeline frames",
        chat.attachment_menu || !chat.attachments.is_empty(),
        |s| {
            s.chat.attachment_menu = !s.chat.attachment_menu;
        },
    )
    .size(28., 28.)
    .disabled(
        chat.busy()
            || chat.picking_image
            || chat.attachment_job.is_some()
            || chat.attachments.len() >= 3,
    );
    conversation = conversation.child(messages(transcript, !chat.history.is_empty() || !chat.status.is_empty() || chat.attachment_menu
        || chat.proposal.is_some() || !chat.attachments.is_empty() || chat.frame_approval.is_some()));
    conversation
        .child(el().w_full().h(1.).fill(color(LINE)))
        .child(footer.child(row().gap(frame::GAP).items_center().min_w(0.)
            .child(attach).child(composer(s))))
}

#[cfg(test)]
mod timeline_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn runtime() -> rune::Runtime<Studio> {
        rune::App::new(AppSpec::new(
            "Assistant test",
            (390., 560.),
            || Studio::new(PathBuf::new()),
            |studio, _| col().h_full().child(panel(studio, true)),
        ))
        .headless_runtime((390., 560.), rune::Env::default())
    }

    #[test]
    fn assistant_offers_the_account_action_for_the_current_session() {
        let mut rt = runtime();
        for (state, sign_out, connect) in [
            (Account::Connected, true, false),
            (Account::Checking, false, false),
            (Account::Disconnected, false, true),
            (Account::Waiting, false, false),
            (Account::Connected, true, false),
        ] {
            rt.update(|studio, _| studio.chat.account = state);
            rt.frame(0.);
            assert_eq!(rt.find("assistant-sign-out").is_some(), sign_out);
            assert_eq!(rt.find("assistant-account-action").is_some(), connect);
        }
    }

    #[test]
    fn assistant_model_call_keeps_one_key_and_updates_to_the_latest_call() {
        let mut rt = runtime();
        let first = Arc::new(Turn::new(1));
        first.step("Read ChatGPT account");
        first.begin_call();
        rt.update(|studio, _| {
            studio
                .chat
                .history
                .push(("user".into(), "Plan a show".into()));
            studio.chat.receipts.insert(0, first.clone());
        });
        let assert_call = |rt: &rune::Runtime<Studio>, expect: &str| {
            let calls = rt
                .elements()
                .into_iter()
                .filter(|el| el.key.as_deref() == Some("assistant-call-indicator"))
                .collect::<Vec<_>>();
            assert_eq!(calls.len(), 1);
            assert_eq!(calls[0].label.as_deref(), Some(expect));
        };
        rt.frame(0.);
        assert_call(&rt, "Model call 1");
        rt.update(|_, _| {
            first.step("Inspect schema");
            first.begin_call();
        });
        rt.frame(0.);
        assert_call(&rt, "Model call 2");
        first.finish(None);
        let second = Arc::new(Turn::new(2));
        second.begin_call();
        rt.update(|studio, _| {
            studio.chat.history.extend([
                ("assistant".into(), "Here’s a plan.".into()),
                ("user".into(), "Refine it".into()),
            ]);
            studio.chat.receipts.insert(2, second);
        });
        rt.frame(0.);
        assert_call(&rt, "Model call 1");
        assert!(rt.find("assistant-context-checks-0").is_some());
        assert!(rt.find("assistant-message-1").is_some());
    }

    #[test]
    fn assistant_returned_room_change_requires_review_before_apply() {
        let mut rt = runtime();
        rt.update(|studio, _| {
            studio
                .chat
                .history
                .push(("assistant".into(), "I can change the studio output.".into()));
            studio.chat.proposal = Some(Proposal::Room {
                revision: 2,
                previews: Vec::new(),
                command: RoomCommand::CanvasView {
                    view: CanvasView::Landscape,
                },
            });
        });
        rt.frame(0.);
        assert!(rt.find("assistant-proposal").is_some());
        assert!(rt.find("review-edits").is_some());
        assert!(rt.find("apply-proposal").is_none());
        rt.update(|studio, _| assert!(studio.chat.review(&mut studio.nle)));
        rt.frame(0.);
        assert!(rt.find("apply-proposal").is_some());
        assert!(rt.find("review-edits").is_none());
    }

    #[test]
    fn assistant_timeline_preview_is_private_and_cancelable() {
        let mut rt = runtime();
        rt.update(|s, _| {
            let snapshot = assistant::timeline::Snapshot {
                edit: s.nle.edit.clone(),
                selected: None,
                playhead: 0,
            };
            let args = json!({"expected": snapshot.edit.revision, "operations": [
                {"op":"rename", "name":"Preview only"}
            ]});
            let proposal = snapshot.submit(&args.to_string()).unwrap().timeline.unwrap();
            s.chat.proposal = Some(Proposal::Timeline(proposal));
            apply(s);
            assert_eq!(s.nle.edit, snapshot.edit);
            assert!(s.chat.review(&mut s.nle));
            assert_eq!(s.nle.edit, snapshot.edit);
        });
        rt.frame(0.);
        assert!(rt.find("apply-proposal").is_some());
        rt.update(|s, _| s.chat.dismiss_review(&mut s.nle));
        rt.frame(0.);
        assert!(rt.find("apply-proposal").is_none());
        assert!(rt.find("review-edits").is_some());
    }
}

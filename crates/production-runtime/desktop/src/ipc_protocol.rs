use crate::engine::{Handle, RoomCommand};
use anyhow::{bail, Context, Result};
use std::{sync::atomic::Ordering, time::Duration};

#[derive(serde::Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub enum AssistantRequest {
    AssistantStatus,
    AssistantReview { generation: u64 },
    AssistantStop { generation: u64 },
    AssistantSend { prompt: String },
}
#[derive(serde::Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
enum OutputRequest {
    OutputFrameTiming,
}
#[cfg(windows)]
#[derive(serde::Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
enum GuestRequest {
    BrowserGuests,
    BrowserShow,
    BrowserHide,
    MonkeyOpen,
    MonkeyControl { action: crate::monkey::Action, id: u32 },
    DiscordOpen,
    DiscordStage { scope: String, id: u32, enabled: bool },
}

#[cfg(windows)]
impl GuestRequest {
    fn run(self, handle: &Handle) -> Result<serde_json::Value> {
        use crate::monkey::{Action, Phase};
        let monkey = &handle.monkey;
        match self {
            Self::BrowserGuests => {}
            Self::BrowserShow => monkey.open_browser(false),
            Self::BrowserHide => unsafe { crate::monkey::nr_browser_collapse() },
            Self::MonkeyOpen => monkey.open(),
            Self::DiscordOpen => monkey.open_discord()?,
            Self::MonkeyControl { action, id } => {
                if action == Action::Take {
                    anyhow::ensure!(crate::rune_studio::discord_slots(&handle.snapshot())[0]
                        && handle.rtc_feed.lock().unwrap().is_none() && !crate::discord::on_stage(),
                        "Guest slot unavailable");
                }
                anyhow::ensure!(monkey.try_control(action, id), "Action unavailable for current match");
            }
            Self::DiscordStage { scope, id, enabled } => {
                if enabled {
                    anyhow::ensure!(handle.rtc_feed.lock().unwrap().is_none()
                        && !matches!(monkey.status().0, Phase::OnAir | Phase::Taking), "Guest slot unavailable");
                }
                let roster = crate::discord::roster();
                anyhow::ensure!(roster.scope == scope && roster.cameras.iter().any(|c| c.id == id),
                    "Discord guest unavailable");
                crate::discord::stage(&scope, id, enabled, crate::rune_studio::discord_slots(&handle.snapshot()));
                anyhow::ensure!(crate::discord::roster().staged.contains(&Some(id)) == enabled, "Guest slot unavailable");
            }
        }
        let (phase, id, audio) = monkey.status();
        Ok(serde_json::json!({"ok":true,"browserVisible":monkey.browser_visible(),
            "monkey":{"phase":format!("{phase:?}"),"id":id,"audio":audio},
            "discord":crate::discord::roster(),"discordVideoReady":crate::discord::video_ready()}))
    }
}
pub const MAX_REQUEST: u64 = 256 * 1024;

pub fn dispatch(handle: &Handle, bytes: &[u8]) -> Result<serde_json::Value> {
    #[cfg(windows)]
    if let Ok(command) = serde_json::from_slice::<GuestRequest>(bytes) { return command.run(handle); }
    if let Ok(command) = serde_json::from_slice::<AssistantRequest>(bytes) {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let mut queue = handle.assistant_requests.lock().unwrap();
        anyhow::ensure!(queue.len() < 16, "Assistant queue is full");
        queue.push_back((command, tx, std::time::Instant::now()));
        drop(queue);
        return Ok(rx.recv_timeout(Duration::from_secs(4))?);
    }
    if serde_json::from_slice::<OutputRequest>(bytes).is_ok() {
        let media = handle
            .media
            .lock()
            .unwrap()
            .clone()
            .context("Renderer is starting")?;
        let outputs: Vec<_> = (0..2)
            .map(|i| {
                let frame = media.frames[i + 3].lock().unwrap();
                frame.as_ref().map(|f| serde_json::json!({
                "revision": f.generation,
                "firstFrameAt": f64::from_bits(media.first_revision_at[i].load(Ordering::Relaxed))
            }))
            })
            .collect();
        return Ok(
            serde_json::json!({"ok":true,"hostTime":crate::platform::host_time(),"outputs":outputs,"review":crate::aic_layout::review_timing()}),
        );
    }
    let command: RoomCommand = serde_json::from_slice(bytes)?;
    if matches!(
        command,
        RoomCommand::Imported { .. } | RoomCommand::ImportFailed { .. }
    ) {
        bail!("Native asset-import completions are internal");
    }
    match command {
        RoomCommand::OperationOutcome { operation_id } => {
            Ok(serde_json::json!({"ok":true,"outcome":handle.journal.outcome(&operation_id)?}))
        }
        RoomCommand::RevokePermission {
            permission,
            permission_epoch,
            ..
        } => handle
            .journal
            .permission(&permission, permission_epoch, false),
        RoomCommand::GrantPermission {
            permission,
            permission_epoch,
        } => handle
            .journal
            .permission(&permission, permission_epoch, true),
        c => handle.request(c),
    }
}

pub fn validate(json: &str) -> Result<()> {
    if json.len() > MAX_REQUEST as usize {
        bail!("Control request too large");
    }
    #[cfg(windows)]
    if serde_json::from_str::<GuestRequest>(json).is_ok() { return Ok(()); }
    if serde_json::from_str::<AssistantRequest>(json).is_err()
        && serde_json::from_str::<OutputRequest>(json).is_err()
    {
        let _: RoomCommand = serde_json::from_str(json)?;
    }
    Ok(())
}

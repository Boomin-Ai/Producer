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
pub const MAX_REQUEST: u64 = 256 * 1024;

pub fn dispatch(handle: &Handle, bytes: &[u8]) -> Result<serde_json::Value> {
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
            serde_json::json!({"ok":true,"hostTime":crate::platform::host_time(),"outputs":outputs}),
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
    if serde_json::from_str::<AssistantRequest>(json).is_err()
        && serde_json::from_str::<OutputRequest>(json).is_err()
    {
        let _: RoomCommand = serde_json::from_str(json)?;
    }
    Ok(())
}

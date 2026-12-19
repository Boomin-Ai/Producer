//! Local, explicitly opted-in Dev mailbox. No program/output actions.
use super::*;
use anyhow::ensure;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, os::unix::fs::DirBuilderExt};
use uuid::Uuid;

pub(super) struct Inbox {
    path: PathBuf,
    next: Instant,
    session: Uuid,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    expected: Value,
    operations: Vec<Op>,
    #[serde(default)]
    preview: bool,
}

impl Inbox {
    pub(super) fn open(root: &Path) -> Option<Self> {
        let room = std::env::var_os("PRODUCER_AGENT_ROOM")?;
        if !root.is_absolute()
            || Path::new(&room) != root
            || std::env::var_os("PRODUCER_NATIVE_ROOM_HOME")? != room
        {
            return None;
        }
        let session = Uuid::new_v4();
        let path = root.join(format!(".agent-{session}"));
        fs::DirBuilder::new().mode(0o700).create(&path).ok()?;
        fs::write(
            root.join(format!(".connect-{session}")),
            session.to_string(),
        )
        .ok()?;
        fs::rename(
            root.join(format!(".connect-{session}")),
            root.join(".agent-session"),
        )
        .ok()?;
        Some(Self {
            path,
            session,
            next: Instant::now(),
        })
    }

    pub(super) fn poll(&mut self, s: &mut Session, busy: bool) -> bool {
        if Instant::now() < self.next {
            return false;
        }
        self.next = Instant::now() + Duration::from_millis(150);
        let incoming = self.path.join("request");
        let claim = self.path.join("processing");
        if fs::rename(&incoming, &claim).is_err() {
            return false;
        }
        let outcome = (|| -> Result<Value> {
            let info = fs::symlink_metadata(&claim)?;
            ensure!(
                info.is_file() && info.len() <= 1024 * 1024,
                "Invalid request"
            );
            let raw = fs::read(&claim)?;
            let expected = json!({"session": self.session,"project":s.project_id(),"tab":s.timeline_id(),
                "revision":s.edit.revision,"digest":format!("{:x}",Sha256::digest(serde_json::to_vec(&*s.edit)?))});
            if raw == b"inspect" {
                return Ok(json!({"expected":expected,"edit":&*s.edit}));
            }
            let request: Request = serde_json::from_slice(&raw)?;
            ensure!(
                request.expected == expected,
                "Stale timeline. Inspect again."
            );
            ensure!(
                s.timeline
                    && !busy
                    && !s.playing
                    && !s.read_only
                    && !s.capture.running
                    && s.review.is_none()
                    && s.adjustment.is_none()
                    && !s.voice.active()
                    && s.rendering.is_none()
                    && s.dialog.is_none()
                    && !s.source_preview()
                    && s.intent.is_none()
                    && !s.failed_save,
                "Pause the private timeline and finish other edits first."
            );
            let next = s
                .edit
                .apply(s.edit.revision, &request.operations)
                .map_err(anyhow::Error::msg)?;
            if request.preview {
                return Ok(json!({"applied":false,"expected":expected,"edit":next}));
            }
            s.commit_edit(Ok(next));
            Ok(json!({"applied":true,"revision":s.edit.revision}))
        })();
        let response = outcome.unwrap_or_else(|e| json!({"error":e.to_string()}));
        let tmp = self.path.join(format!(".reply-{}", Uuid::new_v4()));
        if let Ok(data) = serde_json::to_vec(&response) {
            if fs::write(&tmp, data)
                .and_then(|_| fs::rename(&tmp, self.path.join("reply")))
                .is_err()
            {
                s.status = "Agent response failed. Inspect before retrying.".into();
            }
        }
        let _ = fs::remove_file(claim);
        true
    }
}

#[cfg(test)]
#[test]
fn agent_transactions_are_atomic_stale_checked_and_undoable() {
    let root = tempfile::tempdir().unwrap();
    let mut inbox = Inbox {
        path: root.path().to_owned(),
        next: Instant::now(),
        session: Uuid::new_v4(),
    };
    let mut studio = Session::default();
    studio.timeline = true;
    let name = studio.edit.name.clone();
    let mut exchange = |s: &mut Session, request: &str| -> Value {
        fs::write(root.path().join("request"), request).unwrap();
        inbox.next = Instant::now();
        assert!(inbox.poll(s, false));
        serde_json::from_slice(&fs::read(root.path().join("reply")).unwrap()).unwrap()
    };
    let expected = exchange(&mut studio, "inspect")["expected"].clone();
    let rename = json!({"op":"rename","name":"Live proof"});
    let bad = json!({"expected": expected,"operations":[rename,{"op":"delete","id":"missing"}]})
        .to_string();
    assert!(exchange(&mut studio, &bad)["error"].is_string());
    assert_eq!(studio.edit.name, name);
    let dry = json!({"expected":expected,"operations":[rename],"preview":true}).to_string();
    let result = exchange(&mut studio, &dry);
    assert_eq!(result["applied"], false);
    assert_eq!(result["edit"]["name"], rename["name"]);
    assert_eq!(studio.edit.name, name);
    let ok =
        json!({"expected":expected,"operations":[rename,{"op":"rename","name":"Second change"}]})
            .to_string();
    assert_eq!(exchange(&mut studio, &ok)["applied"], true);
    assert!(exchange(&mut studio, &ok)["error"].is_string());
    assert_eq!(studio.edit.name, "Second change");
    studio.undo();
    assert_eq!(studio.edit.name, name);
}

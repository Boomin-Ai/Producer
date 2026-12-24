//! Same-user, session-only chat events. Keep image parsing, typesetting and
//! texture upload on the IPC worker. Both outputs share one immutable seat.
use super::{model::RoomProject, platform::TextCache, RoomCommand};
use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use producer_production_contract::{AssetKind, Document, GraphInput};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    io::{Cursor, Read},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    sync::{Arc, Mutex, RwLock},
};

const MAX_SETS: usize = 8;
const MAX_PEOPLE: usize = 99_999;
const INLINE_PNG_PREFIX: &str = "data:image/png;base64,";

#[derive(Clone, serde::Serialize)]
pub(crate) struct Member {
    set: String,
    platform: String,
    handle: String,
    joined: u32,
}
struct Seat {
    member: Member,
    texture: Arc<TextCache>,
}

#[derive(Default)]
pub(super) struct Audience {
    guests: Mutex<Guests>,
    // Only swap the published seat while locked. Drop the old GPU reference
    // after unlocking, so Program cannot stall on image or Metal work.
    seats: RwLock<BTreeMap<String, Seat>>,
}

struct Guests {
    salt: [u8; 16],
    seen: BTreeMap<String, HashSet<[u8; 32]>>,
}
impl Default for Guests {
    fn default() -> Self {
        Self {
            salt: *uuid::Uuid::new_v4().as_bytes(),
            seen: BTreeMap::new(),
        }
    }
}

fn valid_id(value: &str, max: usize) -> bool {
    (1..=max).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
        && value.bytes().any(|b| b.is_ascii_alphanumeric())
}

pub(crate) fn normalize_handle(raw: &str) -> Result<String> {
    let name = raw.strip_prefix('@').unwrap_or(raw);
    ensure!(valid_id(name, 32), "Invalid audience handle");
    Ok(format!("@{name}"))
}

fn has_token(message: &str) -> Result<bool> {
    ensure!(
        (1..=1024).contains(&message.len()) && !message.chars().any(char::is_control),
        "Invalid audience message"
    );
    Ok(message
        .split(|c: char| c.is_whitespace() || ",!?.():;".contains(c))
        .any(|word| word.eq_ignore_ascii_case("#producer")))
}

impl Guests {
    fn accept(
        &mut self,
        command: RoomCommand,
        publish: impl FnOnce(&Member, Option<&str>, bool) -> Result<()>,
    ) -> Result<Value> {
        let RoomCommand::AudienceJoin {
            set,
            platform,
            user,
            handle,
            message,
            avatar,
            show_count,
        } = command
        else {
            bail!("Expected an audience event")
        };
        ensure!(
            valid_id(&set, 96) && valid_id(&platform, 24) && valid_id(&user, 128),
            "Invalid audience identity"
        );
        let handle = normalize_handle(&handle)?;
        let platform = platform.to_ascii_lowercase();
        let key: [u8; 32] = Sha256::new()
            .chain_update(self.salt)
            .chain_update(&platform)
            .chain_update([0])
            .chain_update(user)
            .finalize()
            .into();
        let guests = self.seen.get(&set);
        let count = guests.map_or(0, HashSet::len);
        let duplicate = guests.is_some_and(|all| all.contains(&key));
        if !has_token(&message)? || duplicate {
            return Ok(json!({"ok":true,"accepted":false,"duplicate":duplicate,"joined":count}));
        }
        ensure!(
            (guests.is_some() || self.seen.len() < MAX_SETS) && count < MAX_PEOPLE,
            "Reset an audience to accept more members"
        );
        let joined = (count + 1) as u32;
        let member = Member {
            set,
            platform,
            handle,
            joined,
        };
        publish(&member, avatar.as_deref(), show_count)?;
        self.seen.entry(member.set).or_default().insert(key);
        Ok(
            json!({"ok":true,"accepted":true,"duplicate":false,"joined":joined,"handle":member.handle}),
        )
    }
}

impl Audience {
    pub(super) fn request(
        &self,
        command: RoomCommand,
        doc: &Document,
        root: &Path,
    ) -> Result<Value> {
        let mut guests = self.guests.lock().unwrap();
        match &command {
            RoomCommand::AudienceReset { set } => {
                ensure!(valid_id(set, 96), "Invalid set");
                guests.seen.remove(set);
                let previous = self.seats.write().unwrap().remove(set);
                drop(previous);
                return Ok(json!({"ok":true, "joined":0}));
            }
            RoomCommand::AudienceJoin { set, .. } => {
                ensure!(
                    doc.sets.get(set).is_some_and(|s| {
                        s.graphs.values().flat_map(|graph| &graph.passes)
                        .flat_map(|pass| pass.inputs()).any(|input|
                            matches!(input, GraphInput::Image {asset} if asset == "audience-seat"))
                    }),
                    "This Set has no audience seat"
                );
            }
            _ => bail!("Expected an audience event"),
        }
        guests.accept(command, |member, image, show_count| {
            let avatar = image
                .map(|value| load_avatar(value, doc, root))
                .transpose()?;
            let pixels = crate::audience_badge::badge(
                &member.handle,
                avatar.as_ref(),
                show_count.then_some(member.joined),
            )?;
            let texture = Arc::new(TextCache::audience_member(&pixels)?);
            let seat = Seat {
                member: member.clone(),
                texture,
            };
            let previous = self.seats.write().unwrap().insert(member.set.clone(), seat);
            drop(previous);
            Ok(())
        })
    }

    pub(super) fn active(&self, project: &RoomProject) -> Option<Member> {
        let set = project.mounted_set.as_ref()?;
        self.seats
            .read()
            .unwrap()
            .get(set)
            .map(|s| s.member.clone())
    }
    pub(super) fn texture(&self, set: &str) -> Option<Arc<TextCache>> {
        self.seats
            .read()
            .unwrap()
            .get(set)
            .map(|s| s.texture.clone())
    }
}

pub(crate) fn load_avatar(value: &str, doc: &Document, root: &Path) -> Result<image::RgbaImage> {
    let bytes = if let Some(data) = value.strip_prefix(INLINE_PNG_PREFIX) {
        ensure!(data.len() <= 192 * 1024, "Inline avatar is too large");
        STANDARD.decode(data).context("Invalid avatar encoding")?
    } else {
        ensure!(
            valid_id(value, 128),
            "Expected an image asset ID or inline PNG"
        );
        let asset = doc.assets.get(value).context("Unknown avatar asset")?;
        let hash = &asset.hash;
        ensure!(
            asset.kind == AssetKind::Image
                && hash.len() == 64
                && hash.bytes().all(|b| b.is_ascii_hexdigit()),
            "Expected an image asset"
        );
        let dir = root.join("assets");
        ensure!(
            dir.symlink_metadata()?.is_dir(),
            "Invalid studio asset directory"
        );
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(dir.join(format!("{hash}.png")))?;
        const LIMIT: u64 = 4 * 1024 * 1024;
        let meta = file.metadata()?;
        ensure!(
            meta.is_file() && meta.len() <= LIMIT,
            "Invalid avatar file or size"
        );
        let mut bytes = Vec::new();
        file.take(LIMIT + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= LIMIT && format!("{:x}", Sha256::digest(&bytes)) == *hash,
            "Invalid avatar digest"
        );
        bytes
    };
    let format = image::ImageFormat::Png;
    let (w, h) = image::ImageReader::with_format(Cursor::new(&bytes), format)
        .into_dimensions()
        .context("Expected a PNG avatar")?;
    ensure!(
        (1..=2048).contains(&w) && (1..=2048).contains(&h),
        "Avatar dimensions must be 1–2048 pixels"
    );
    Ok(image::load_from_memory_with_format(&bytes, format)
        .context("Invalid PNG avatar")?
        .into_rgba8())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(set: &str, platform: &str, user: &str, handle: &str) -> RoomCommand {
        serde_json::from_value(json!({"op":"audienceJoin", "set":set, "platform":platform, "user":user, "handle":handle, "message":"I'm in, #PrOdUcEr!"})).unwrap()
    }

    #[test]
    fn audience_dedup_scope_reset_and_failure_atomicity() -> Result<()> {
        let room = Audience::default();
        let event_one = || event("mint", "youtube", "stable-1", "foo");
        let noop = |_: &Member, _: Option<&str>, _: bool| Ok(());
        {
            let mut guests = room.guests.lock().unwrap();
            let first = guests.accept(event_one(), |member, avatar, count| {
                assert_eq!(member.handle, "@foo");
                assert!(!count && avatar.is_none());
                assert!(serde_json::to_string(member)?.find("stable-1").is_none());
                Ok(())
            })?;
            assert_eq!(first["joined"], 1);
            let alias = guests.accept(
                event("mint", "YouTube", "stable-1", "@renamed"),
                |_, _, _| panic!("duplicate displaced current seat"),
            )?;
            assert_eq!(alias["duplicate"], true);
            assert_eq!(alias["accepted"], false);
            assert!(guests
                .accept(
                    event("mint", "youtube", "stable-2", "bar"),
                    |_, _, _| bail!("Upload failed")
                )
                .is_err());
            assert_eq!(
                guests.accept(event("mint", "youtube", "stable-2", "bar"), noop)?["joined"],
                2
            );
            assert_eq!(
                guests.accept(event("mint", "twitch", "stable-1", "foo"), noop)?["joined"],
                3
            );
            assert_eq!(
                guests.accept(event("green", "youtube", "stable-1", "foo"), noop)?["joined"],
                1
            );
        }
        let reset = serde_json::from_value(json!({"op":"audienceReset","set":"mint"}))?;
        room.request(reset, &Document::empty("test", "Test"), Path::new("."))?;
        let mut guests = room.guests.lock().unwrap();
        assert_eq!(guests.accept(event_one(), noop)?["joined"], 1);
        assert_eq!(
            guests.accept(event("green", "youtube", "stable-1", "foo"), noop)?["duplicate"],
            true
        );
        Ok(())
    }

    #[test]
    fn audience_requires_token_and_bounded_identity() -> Result<()> {
        for msg in [
            "hi",
            "#producers",
            "#producer-bot",
            "abc#producer",
            "##producer",
            "#producer2",
        ] {
            assert!(!has_token(msg)?);
        }
        assert!(has_token("Yes! (#PRODUCER)")?);
        assert!(has_token(&" ".repeat(1025)).is_err());
        assert!(has_token("#producer\nspoof").is_err());
        for name in ["@", "@@fake", "<script>", "a/b", "abc\0", &"a".repeat(33)] {
            assert!(normalize_handle(name).is_err());
        }
        let mut guests = Guests::default();
        for invalid in [
            event("mint", "you/tube", "ok", "foo"),
            event("mint", "youtube", &"a".repeat(129), "foo"),
        ] {
            assert!(guests
                .accept(invalid, |_, _, _| panic!("invalid event"))
                .is_err());
        }
        assert!(guests.seen.is_empty());
        Ok(())
    }

    #[test]
    fn audience_avatar_is_validated_png_or_pinned_asset() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut doc = Document::empty("test", "Test");
        for candidate in [
            "/tmp/a.png",
            "../a",
            "file:///foo",
            "https://example.net/a",
            "data:image/png;base64,bm90IHBuZw==",
            &format!("{INLINE_PNG_PREFIX}{}", "A".repeat(192 * 1024 + 1)),
        ] {
            assert!(load_avatar(candidate, &doc, root.path()).is_err());
        }
        let mut buf = Cursor::new(Vec::new());
        image::RgbaImage::new(8, 8).write_to(&mut buf, image::ImageFormat::Png)?;
        let png = buf.into_inner();
        let inline = format!("{INLINE_PNG_PREFIX}{}", STANDARD.encode(&png));
        assert_eq!(
            load_avatar(&inline, &doc, root.path())?.dimensions(),
            (8, 8)
        );
        let hash = format!("{:x}", Sha256::digest(&png));
        let assets = root.path().join("assets");
        std::fs::create_dir(&assets)?;
        let file = assets.join(format!("{hash}.png"));
        doc.assets.insert(
            "photo".into(),
            producer_production_contract::Asset {
                hash,
                kind: AssetKind::Image,
                available: None,
            },
        );
        std::fs::write(&file, &png)?;
        assert_eq!(
            load_avatar("photo", &doc, root.path())?.dimensions(),
            (8, 8)
        );
        std::fs::write(&file, b"bad")?;
        assert!(load_avatar("photo", &doc, root.path()).is_err());
        let outside = root.path().join("another.png");
        std::fs::write(&outside, &png)?;
        std::fs::remove_file(&file)?;
        std::os::unix::fs::symlink(&outside, &file)?;
        assert!(load_avatar("photo", &doc, root.path()).is_err());
        Ok(())
    }
}

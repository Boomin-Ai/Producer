//! Production Boomin identity, native workspace preference, and stable on-device studio documents.
use crate::boomin::{self, DEFAULT_BOOMIN_API_ROOT as API};
use anyhow::{anyhow, ensure, Context, Result};
use crate::credentials::{
    delete_generic_password, get_generic_password, set_generic_password,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;
#[cfg(target_os = "macos")]
use std::process::Command;

/// Panels contributed by the built-in Boomin integration to the studio's dock picker.
pub const STUDIO_PANELS: &[crate::workspace::PanelId] = &[crate::workspace::PanelId::Network];

const VAULT: &str = if crate::CHROMIUM_DEV_BUILD {
    "ai.boomin.producer.chromium-dev.account"
} else {
    "ai.boomin.producer.native.account"
};
#[derive(Clone, Serialize, Deserialize)]
pub struct Login {
    key: String,
    production: bool,
    pub brand: String,
    #[serde(default)]
    brand_id: Option<Uuid>,
    #[serde(default)]
    pub storage_brand: String,
}
#[derive(Default, Serialize, Deserialize)]
struct Choice {
    login: Option<Login>,
    #[serde(default)]
    local: bool,
}
#[derive(Clone, Deserialize)]
pub struct RemoteRoom {
    pub id: Uuid,
    pub title: Option<String>,
    #[serde(default)]
    pub visibility: Option<String>,
    #[serde(default)]
    pub is_default: bool,
    #[serde(default)]
    pub can_manage: Option<bool>,
    #[serde(skip)]
    pub last_set: Option<String>,
    status: Option<String>,
    archived_at: Option<Value>,
    deleted_at: Option<Value>,
}
pub struct Account {
    pub login: Login,
    pub name: String,
    pub email: String,
    pub method: String,
    pub two_factor: Option<bool>,
    pub brands: Vec<(String, String)>,
    pub rooms: Vec<RemoteRoom>,
    pub avatar: Option<image::RgbaImage>,
}
pub enum Action {
    Restore,
    UseProducerLogin,
    RequestCode(String),
    Verify(String, String),
    Switch(Login, String),
    FirstWorkspace(Login, String),
    SaveProfile(Login, String, String),
    SignOut,
    Create(Login, String, String),
    RenameStudio(Login, Uuid, String),
    DeleteStudio(Login, Uuid),
}
pub enum Outcome {
    DeletedStudio(String, Uuid),
    Local,
    CodeSent,
    Authenticated(Account),
    Pick(Login, Vec<(String, String)>),
    Created(Account, Uuid),
}
fn save_json(path: &Path, data: &impl Serialize) -> Result<()> {
    let parent = path.parent().context("Missing workspace directory")?;
    fs::create_dir_all(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(tmp.as_file_mut(), data)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}
fn state(base: &Path) -> PathBuf {
    base.join("boomin-session.json")
}
#[cfg(windows)]
fn production_login() -> Result<Option<Login>> { Ok(None) }
#[cfg(target_os = "macos")]
fn production_login() -> Result<Option<Login>> {
    if crate::CHROMIUM_DEV_BUILD {
        return Ok(None);
    }
    let Some(home) = std::env::var_os("HOME") else {
        return Ok(None);
    };
    let db = PathBuf::from(home).join("Library/Application Support/ai.boomin.producer/producer.db");
    if !db.is_file() {
        return Ok(None);
    }
    let out=Command::new("/usr/bin/sqlite3").args(["-readonly","-json"]).arg(db)
        .arg("SELECT id,brand_slug FROM endpoints WHERE kind='connected' AND base_url='https://api.boomin.ai/v1/app/producer' AND length(brand_slug)>0 ORDER BY created_at,id LIMIT 1").output()?;
    ensure!(
        out.status.success(),
        "Could not read Producer's saved workspace"
    );
    if out.stdout.is_empty() {
        return Ok(None);
    }
    let rows: Vec<Value> = serde_json::from_slice(&out.stdout)?;
    Ok(rows.first().and_then(|v| {
        Some(Login {
            key: v["id"].as_str()?.into(),
            production: true,
            brand_id: None,
            storage_brand: String::new(),
            brand: v["brand_slug"].as_str()?.into(),
        })
    }))
}
fn choice(base: &Path) -> Result<Choice> {
    match fs::read(state(base)) {
        Ok(b) => Ok(serde_json::from_slice(&b)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Choice {
            login: production_login()?,
            local: false,
        }),
        Err(e) => Err(e.into()),
    }
}
impl Login {
    fn token(&self) -> Result<String> {
        let service = if self.production {
            "ai.boomin.producer"
        } else {
            VAULT
        };
        let bytes = get_generic_password(service, &self.key)
            .context("Allow Producer to read its Boomin sign-in in Keychain, or sign in again")?;
        Ok(String::from_utf8(bytes)?)
    }
}
pub fn room_token(base: &Path, brand: &str) -> Result<String> {
    let login = choice(base)?.login.context("Sign in to Boomin")?;
    ensure!(login.brand == brand, "Select this room's workspace");
    login.token()
}
pub(crate) fn http() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build()?)
}
async fn register_room(
    client: &reqwest::Client,
    brand: &str,
    token: &str,
    title: &str,
    reference: &str,
) -> Result<Uuid> {
    let response: Value = client
        .post(format!("{API}/v1/app/live/rooms"))
        .query(&[("brandSlug", brand)])
        .bearer_auth(token)
        .json(&json!({"title":title,"external_ref":reference}))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    serde_json::from_value(response["room"]["id"].clone()).context("Boomin returned no room ID")
}

#[cfg(debug_assertions)]
pub fn link_dev_room(base: &Path, root: &Path, local_room: &str, title: &str) -> Result<()> {
    use sha2::{Digest, Sha256};
    let binding = root.join("boomin/room-binding.json");
    if binding.is_file() {
        return Ok(());
    }
    let login = choice(base)?.login.context("Sign in to Boomin first")?;
    ensure!(!login.brand.is_empty(), "Choose a Boomin workspace first");
    let token = login.token()?;
    // A stable reference lets a retry recover the same private dev room even
    // if registration succeeds before the local binding can be written.
    let mut digest = Sha256::new();
    digest.update(root.canonicalize()?.as_os_str().as_encoded_bytes());
    digest.update([0]);
    digest.update(local_room.as_bytes());
    let reference = format!("producer-native-dev:{:x}", digest.finalize());
    let title = format!("{} · Native Dev", title.trim().chars().take(63).collect::<String>());
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let room_id = rt.block_on(async {
        register_room(&http()?, &login.brand, &token, &title, &reference).await
    })?;
    save_json(&binding, &json!({
        "roomId":room_id,"localRoom":local_room,"brandSlug":login.brand,
        "domain":"producer.dev","nativeAccount":true
    }))
}
async fn account(
    base: &Path,
    client: &reqwest::Client,
    login: Login,
    token: &str,
    brands: Vec<(String, String)>,
) -> Result<Account> {
    ensure!(
        brands.iter().any(|(s, _)| s == &login.brand),
        "This account no longer has access to the selected workspace"
    );
    let get = |path: &str| {
        client
            .get(format!("{API}{path}"))
            .query(&[("brandSlug", &login.brand)])
            .bearer_auth(token)
    };
    let fetch = |r: reqwest::RequestBuilder| async move {
        r.send().await?.error_for_status()?.json::<Value>().await
    };
    let (me, rooms) = tokio::try_join!(
        fetch(get("/v1/app/auth/me")),
        fetch(get("/v1/app/live/rooms"))
    )?;
    let user = &me["user"];
    let email = user["email"].as_str().unwrap_or_default().to_string();
    let name = user["name"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(&email)
        .to_string();
    ensure!(!name.is_empty(), "Boomin returned an incomplete profile");
    let mut rooms: Vec<RemoteRoom> =
        serde_json::from_value(rooms["rooms"].clone()).context("Invalid Boomin room list")?;
    rooms.retain(|r| {
        r.deleted_at.is_none()
            && r.archived_at.is_none()
            && !matches!(r.status.as_deref(), Some("archived" | "deleted" | "closed"))
    });
    for studio in &mut rooms {
        studio.last_set = crate::model::saved_studio(&room_path(base, &login.storage_brand, studio.id)).and_then(|(_, set)| set);
    }
    rooms.sort_by_key(|r| !r.is_default);
    let method = ["auth_provider", "provider", "sign_in_method"]
        .into_iter()
        .find_map(|k| user[k].as_str())
        .unwrap_or("Email code")
        .into();
    let two_factor = ["two_factor_enabled", "twoFactorEnabled", "mfa_enabled"]
        .into_iter()
        .find_map(|k| user[k].as_bool())
        .or(me["two_factor_enabled"].as_bool());
    let photo = ["avatar_url", "avatarUrl", "image", "picture"]
        .into_iter()
        .find_map(|k| user[k].as_str().filter(|s| !s.is_empty()));
    let avatar = if let Some(photo) = photo {
        avatar(photo).await.ok()
    } else {
        None
    };
    Ok(Account {
        login,
        name,
        email,
        method,
        two_factor,
        rooms,
        brands,
        avatar,
    })
}
pub(crate) async fn avatar(raw: &str) -> Result<image::RgbaImage> {
    remote_image(raw, true).await
}
pub(crate) async fn remote_image(raw: &str, square: bool) -> Result<image::RgbaImage> {
    let url = url::Url::parse(API)?.join(raw)?;
    ensure!(url.scheme() == "https", "Invalid image URL");
    let mut res = reqwest::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(8))
        .build()?
        .get(url)
        .send()
        .await?
        .error_for_status()?;
    let mut data = Vec::new();
    while let Some(chunk) = res.chunk().await? {
        ensure!(
            data.len() + chunk.len() <= 8 * 1024 * 1024,
            "Image exceeds download budget"
        );
        data.extend(chunk);
    }
    let reader = image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format()?;
    let image = reader.decode()?;
    let preview = if square {
        image.resize_to_fill(96, 96, image::imageops::FilterType::Triangle)
    } else {
        image.thumbnail(240, 160)
    };
    Ok(preview.into_rgba8())
}
#[derive(Deserialize)]
struct WorkspaceIdentity {
    id: Uuid,
    slug: String,
    name: String,
}

fn storage_namespace(base: &Path, id: Uuid, original_slug: &str) -> Result<String> {
    // Studio paths historically hashed the public slug. Remember the original namespace by immutable ID.
    let path = base.join("workspace-locations").join(format!("{id}.json"));
    match fs::read(&path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            save_json(&path, &original_slug)?;
            Ok(original_slug.to_owned())
        }
        Err(e) => Err(e.into()),
    }
}

pub(crate) fn valid_username(slug: &str) -> bool {
    !slug.is_empty() && slug.len() <= 80 && slug.split('-').all(|part|
        !part.is_empty() && part.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()))
}

fn refresh_binding(path: &Path, room: Uuid, slug: &str) -> Result<()> {
    let path = path.join("boomin/room-binding.json");
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    let mut binding: Value = serde_json::from_slice(&bytes)?;
    if binding["nativeAccount"] == true && binding["roomId"] == room.to_string() && binding["brandSlug"] != slug {
        binding["brandSlug"] = json!(slug);
        save_json(&path, &binding)?;
    }
    Ok(())
}

async fn resolve(
    base: &Path,
    login: Login,
    token: &str,
    selected: Option<String>,
) -> Result<Outcome> {
    let client = http()?;
    #[derive(Deserialize)]
    struct Directory { brands: Vec<WorkspaceIdentity> }
    let directory: Directory = client.get(format!("{API}/v1/app/brands")).bearer_auth(token)
        .send().await?.error_for_status()?.json().await?;
    let brands: Vec<_> = directory.brands.iter().map(|b| (b.slug.clone(), b.name.clone())).collect();
    let found = if let Some(selected) = selected {
        directory.brands.iter().find(|b| b.slug == selected)
    } else if let Some(id) = login.brand_id {
        directory.brands.iter().find(|b| b.id == id)
    } else {
        directory.brands.iter().find(|b| b.slug == login.brand)
            .or_else(|| (directory.brands.len() == 1).then(|| &directory.brands[0]))
    };
    let Some(workspace) = found else { return Ok(Outcome::Pick(login, brands)); };
    let mut login = login;
    login.brand_id = Some(workspace.id);
    login.storage_brand = storage_namespace(base, workspace.id, &workspace.slug)?;
    login.brand = workspace.slug.clone();
    let a = account(base, &client, login.clone(), token, brands).await?;
    for room in &a.rooms {
        refresh_binding(&room_path(base, &login.storage_brand, room.id), room.id, &login.brand)?;
    }
    save_json(
        &state(base),
        &Choice {
            login: Some(login),
            local: false,
        },
    )?;
    Ok(Outcome::Authenticated(a))
}
async fn update_public_profile(client: &reqwest::Client, api: &str, token: &str, id: Uuid, name: &str, slug: &str) -> Result<()> {
    let response = client.patch(format!("{api}/v1/app/brands/{id}")).bearer_auth(token)
        .json(&json!({"name": name.trim(), "slug": slug})).send().await?;
    match response.status().as_u16() {
        403 => anyhow::bail!("Only a workspace administrator can edit this profile"),
        409 => anyhow::bail!("That username is already taken"),
        400 | 422 => anyhow::bail!("That username is invalid or reserved"),
        _ => {}
    }
    let receipt: Value = response.error_for_status()?.json().await?;
    ensure!(receipt["brand"]["id"] == id.to_string() && receipt["brand"]["slug"] == slug,
        "Could not verify the saved profile. Reopen settings to refresh it.");
    Ok(())
}

pub fn run(base: &Path, action: Action) -> Result<Outcome> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        match action {
            Action::Restore => {
                let Some(l) = choice(base)?.login else {
                    return Ok(Outcome::Local);
                };
                let t = l.token()?;
                resolve(base, l, &t, None).await
            }
            Action::UseProducerLogin => {
                let login = production_login()?.context("No saved Producer sign-in. Sign in with your email.")?;
                let token = login.token()?;
                resolve(base, login, &token, None).await
            }
            Action::RequestCode(email) => {
                boomin::request_otp(API, email.trim()).await?;
                Ok(Outcome::CodeSent)
            }
            Action::Verify(email, code) => {
                let t = boomin::verify_otp(API, email.trim(), code.trim()).await?;
                let login = Login {
                    key: Uuid::new_v4().to_string(),
                    production: false,
                    brand: String::new(),
                    brand_id: None,
                    storage_brand: String::new(),
                };
                set_generic_password(VAULT, &login.key, t.as_bytes())?;
                let old = choice(base)?.login;
                let result = resolve(base, login.clone(), &t, None).await;
                if matches!(&result, Ok(Outcome::Pick(..))) {
                    save_json(
                        &state(base),
                        &Choice {
                            login: Some(login.clone()),
                            local: false,
                        },
                    )?;
                }
                if result.is_err() {
                    let _ = delete_generic_password(VAULT, &login.key);
                } else if let Some(prev) = old.filter(|p| !p.production) {
                    let _ = delete_generic_password(VAULT, &prev.key);
                }
                result
            }
            Action::FirstWorkspace(login, name) => {
                let token = login.token()?;
                ensure!(!name.trim().is_empty(), "Enter a workspace name");
                if boomin::list_brands(API, &token).await?.is_empty() {
                    http()?.post(format!("{API}/v1/app/orgs")).bearer_auth(&token)
                        .json(&json!({"name":name.trim(), "brandName":name.trim()}))
                        .send().await?.error_for_status()?;
                }
                resolve(base, login, &token, None).await
            }
            Action::Switch(l, slug) => {
                let t = l.token()?;
                resolve(base, l, &t, Some(slug)).await
            }
            Action::SaveProfile(login, name, slug) => {
                ensure!(!name.trim().is_empty() && valid_username(&slug), "Enter a workspace name and a valid username");
                let id = login.brand_id.context("Reconnect this workspace before saving its profile")?;
                let token = login.token()?;
                let client = http()?;
                update_public_profile(&client, API, &token, id, &name, &slug).await?;
                resolve(base, login, &token, None).await
            }
            Action::SignOut => {
                let old = choice(base)?.login;
                save_json(&state(base), &Choice::default())?;
                if let Some(l) = old.filter(|p| !p.production) {
                    delete_generic_password(VAULT, &l.key)?;
                }
                Ok(Outcome::Local)
            }
            action @ (Action::RenameStudio(..) | Action::DeleteStudio(..)) => {
                let (login, id, title) = match action {
                    Action::RenameStudio(login, id, name) => {
                        let name = name.trim();
                        ensure!(!name.is_empty() && name.chars().count() <= 80, "Enter a studio name (up to 80 characters)");
                        (login, id, Some(name.to_owned()))
                    }
                    Action::DeleteStudio(login, id) => (login, id, None),
                    _ => unreachable!(),
                };
                let token = login.token()?;
                let client = http()?;
                let url = format!("{API}/v1/app/live/rooms/{id}");
                let deleting = title.is_none();
                let request = match title {
                    Some(name) => client.patch(url).json(&json!({"title":name})),
                    None => client.delete(url),
                };
                let response = request.bearer_auth(&token).query(&[("brandSlug", &login.brand)]).send().await?;
                if !response.status().is_success() {
                    let status = response.status();
                    let body = response.json::<Value>().await.unwrap_or_default();
                    let message = body.pointer("/error/message").and_then(Value::as_str)
                        .or_else(|| body["message"].as_str()).unwrap_or("Boomin could not update this studio");
                    anyhow::bail!("{message} (HTTP {})", status.as_u16());
                }
                if deleting { return Ok(Outcome::DeletedStudio(login.brand, id)); }
                resolve(base, login, &token, None).await
            }
            Action::Create(l, title, reference) => {
                let t = l.token()?;
                let client = http()?;
                let id = register_room(&client, &l.brand, &t, &title, &reference).await?;
                let brands = boomin::list_brands(API, &t).await?;
                Ok(Outcome::Created(account(base, &client, l, &t, brands).await?, id))
            }
        }
    })
}
pub fn room_path(base: &Path, brand: &str, id: Uuid) -> PathBuf {
    use sha2::{Digest, Sha256};
    base.join("boomin-workspaces")
        .join(format!("{:x}", Sha256::digest(brand.as_bytes())))
        .join(id.to_string())
}
pub fn prepare_room(
    base: &Path, storage_brand: &str, brand: &str, room: &RemoteRoom, setup: Option<crate::studio_presets::Setup>,
) -> Result<PathBuf> {
    let path = room_path(base, storage_brand, room.id);
    if path.join("room.json").is_file() {
        return Ok(path);
    }
    let parent = path.parent().unwrap();
    fs::create_dir_all(parent)?;
    let tmp = tempfile::Builder::new()
        .prefix(".preparing-")
        .tempdir_in(parent)?;
    let mut project = crate::model::RoomProject::demo();
    project.room = room.id.to_string();
    // Cloud room IDs are UUIDs. Native document identifiers must start with a letter.
    project.production.id = format!("room-{}", room.id);
    project.production.title = room
        .title
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .unwrap_or("Studio")
        .into();
    match setup {
        Some(setup) => setup.apply(&mut project)?,
        None => crate::studio_presets::Starter::Classic.apply(&mut project)?,
    }
    project.compile()?;
    save_json(&tmp.path().join("room.json"), &project)?;
    save_json(
        &tmp.path().join("boomin/room-binding.json"),
        &json!({"roomId":room.id,"localRoom":room.id,"brandSlug":brand,"domain":"producer.dev","nativeAccount":true}),
    )?;
    if let Err(e) = fs::rename(tmp.path(), &path) {
        if !path.join("room.json").is_file() {
            return Err(anyhow!(e));
        }
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn public_profile_rename_keeps_studio_files_and_updates_its_binding() {
        let root = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();
        let key = storage_namespace(root.path(), id, "original").unwrap();
        let room = Uuid::new_v4();
        let path = room_path(root.path(), &key, room);
        let binding = path.join("boomin/room-binding.json");
        save_json(&binding, &json!({"roomId":room, "nativeAccount":true, "brandSlug":"original"})).unwrap();
        assert_eq!(key, storage_namespace(root.path(), id, "renamed").unwrap());
        refresh_binding(&path, room, "renamed").unwrap();
        let updated: Value = serde_json::from_slice(&fs::read(binding).unwrap()).unwrap();
        assert_eq!(updated["brandSlug"], "renamed");
        assert!(valid_username("my-studio"));
        assert!(!valid_username("my/path"));
    }

    #[test]
    fn public_profile_save_accepts_only_a_confirmed_workspace_update() {
        use std::io::{BufRead, BufReader, Read, Write};
        let id = Uuid::new_v4();
        for status in [200, 403, 409, 422] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let server = std::thread::spawn(move || {
                let (mut socket, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(socket.try_clone().unwrap());
                let mut start = String::new();
                reader.read_line(&mut start).unwrap();
                assert!(start.starts_with(&format!("PATCH /v1/app/brands/{id} ")));
                let mut length = 0;
                for line in reader.by_ref().lines() {
                    let line = line.unwrap();
                    if line.is_empty() { break; }
                    if let Some(n) = line.to_lowercase().strip_prefix("content-length: ") { length = n.parse().unwrap(); }
                }
                let mut bytes = vec![0; length];
                reader.read_exact(&mut bytes).unwrap();
                assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), json!({"slug":"my-studio", "name":"My Studio"}));
                let payload = json!({"brand":{"id":id,"slug":"my-studio"}}).to_string();
                write!(socket, "HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len()).unwrap();
            });
            let res = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
                .block_on(update_public_profile(&http().unwrap(), &format!("http://{address}"), "test", id, "My Studio", "my-studio"));
            assert_eq!(status == 200, res.is_ok());
            server.join().unwrap();
        }
    }

    #[test]
    fn reopening_and_signout_preserve_local_room_edits() {
        let root = tempfile::tempdir().unwrap();
        let room:RemoteRoom=serde_json::from_value(json!({"id":"71111111-2222-4333-8444-555555555555","title":"Main Stage","is_default":true})).unwrap();
        let first = prepare_room(root.path(), "brand-a", "brand-a", &room, None).unwrap();
        let mut project: crate::model::RoomProject =
            serde_json::from_slice(&fs::read(first.join("room.json")).unwrap()).unwrap();
        assert_eq!(project.room, room.id.to_string());
        assert_eq!(project.production.id, format!("room-{}", room.id));
        assert_eq!(project.mounted_set.as_deref(), Some("classic"));
        project.production.title = "My local edit".into();
        save_json(&first.join("room.json"), &project).unwrap();
        assert_eq!(first, prepare_room(root.path(), "brand-a", "brand-a", &room, None).unwrap());
        assert_ne!(first, room_path(root.path(), "brand-b", room.id));
        let v: Value = serde_json::from_slice(&fs::read(first.join("room.json")).unwrap()).unwrap();
        assert_eq!(v["production"]["title"], "My local edit");
        save_json(&state(root.path()), &Choice::default()).unwrap();
        assert!(matches!(
            run(root.path(), Action::Restore).unwrap(),
            Outcome::Local
        ));
    }
    #[test]
    #[ignore = "uses the signed-in production account and the macOS Keychain, read-only on Boomin"]
    fn restore_real_profile_twice() {
        let root = tempfile::tempdir().unwrap();
        // Windows stores the workspace selection per profile and the token separately
        // in DPAPI. Exercise restore in a disposable directory without changing the user's choice.
        #[cfg(windows)]
        {
            let source = crate::workspace_root();
            let selected = choice(&source).expect("Read Windows workspace preference");
            assert!(selected.login.is_some(), "Sign in to Boomin in the selected Windows Studio first");
            save_json(&state(root.path()), &selected).unwrap();
        }
        let mut first = None;
        for _ in 0..2 {
            let Outcome::Authenticated(account) = run(root.path(), Action::Restore).unwrap() else {
                panic!("Expected an existing Boomin workspace")
            };
            assert!(account.avatar.is_some(), "Profile photo unavailable");
            assert!(!account.rooms.is_empty());
            let ids: Vec<_> = account.rooms.iter().map(|r| r.id).collect();
            if let Some(previous) = first.as_ref() {
                assert_eq!(previous, &ids)
            }
            eprintln!(
                "Verified a Boomin profile photo and {} room cards",
                ids.len()
            );
            first = Some(ids);
        }
    }
}

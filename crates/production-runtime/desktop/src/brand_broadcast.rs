//! A public Boomin broadcast belongs to one room, brand, on-air show and session.
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    ffi::{c_char, c_void, CStr, CString},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use url::Url;
use uuid::Uuid;

#[derive(Clone)]
struct Host {
    origin: Url,
    brand: String,
    room: Uuid,
    token: String,
}
impl Host {
    fn request(&self, route: &str, body: Value) -> Result<Value> {
        let mut url = self
            .origin
            .join(&format!("/v1/app/live/rooms/{}/{}", self.room, route))?;
        url.query_pairs_mut().append_pair("brandSlug", &self.brand);
        let reply = crate::rtc_signaling::request("POST", url.as_str(), &self.token, Some(&body))?;
        if let Some(code) = reply["code"].as_str() {
            bail!(
                "{}",
                match code {
                    "live_unconfigured" =>
                        "Boomin streaming has not been configured for this environment",
                    "show_session_over" => "This Boomin broadcast session has ended",
                    "show_not_bound" => "Connect this show to the brand and studio first",
                    _ => "The Boomin workspace could not complete this request",
                }
            );
        }
        Ok(reply)
    }
}

pub struct Prepared {
    pub show_key: String,
    pub server: String,
    pub key: Vec<u8>,
    show_id: Uuid,
    session: Uuid,
    host: Host,
    scene: Value,
    handed_off: AtomicBool,
}
// This command travels only inside the process. Its credentials must never appear in debug traces.
impl std::fmt::Debug for Prepared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedBoominBroadcast")
            .field("show", &self.show_id)
            .finish_non_exhaustive()
    }
}

fn validate_ingest(server: &str, key: &str, dev: bool) -> Result<()> {
    let u = Url::parse(server)?;
    let cloudflare = u.host_str() == Some("live.cloudflare.com") && u.scheme() == "rtmps";
    let loopback =
        dev && u.host_str() == Some("127.0.0.1") && matches!(u.scheme(), "rtmp" | "rtmps");
    ensure!(
        (cloudflare || loopback)
            && u.username().is_empty()
            && u.password().is_none()
            && u.query().is_none()
            && u.fragment().is_none(),
        "Boomin returned an invalid ingest address"
    );
    ensure!(
        !key.is_empty() && key.len() <= 4096 && !key.chars().any(char::is_control),
        "Boomin returned an invalid stream key"
    );
    Ok(())
}
impl Prepared {
    pub fn new(root: &Path, show_key: &str) -> Result<Self> {
        let origin = crate::room_share::api_origin()?;
        #[cfg(debug_assertions)]
        ensure!(
            origin.scheme() == "http",
            "Configure the local Boomin Dev API first"
        );
        let (binding, token) = crate::room_share::account(root)?;
        let host = Host {
            origin,
            brand: binding.brand_slug,
            room: binding.room_id.parse()?,
            token,
        };
        let project: crate::model::RoomProject =
            serde_json::from_slice(&std::fs::read(root.join("room.json"))?)?;
        let scenes: Vec<_> = project
            .room_scenes
            .iter()
            .map(|(id, s)| json!({"id":id,"name":s.name}))
            .collect();
        let scene = json!({"type":"scene.publish","command_protocol":2,"request_id":Uuid::new_v4(),
            "scenes":scenes,"active_scene_id":project.active_scene});
        let session = Uuid::new_v4();
        let reply = host.request(
            "brand-broadcast",
            json!({"action":"prepare","session_id":session,
            "show_key":show_key,"title":crate::model::set_label(show_key)}),
        )?;
        ensure!(
            reply["room_id"].as_str() == Some(host.room.to_string().as_str())
                && reply["brand_slug"].as_str() == Some(host.brand.as_str()),
            "The room or workspace changed"
        );
        let show_id = serde_json::from_value(reply["show_id"].clone())
            .context("This show's public channel is unavailable")?;
        let server = reply["ingest"]["rtmps_url"]
            .as_str()
            .context("No Boomin ingest URL")?;
        let key = reply["ingest"]["stream_key"]
            .as_str()
            .context("No Boomin stream key")?;
        let prepared = Self {
            show_key: show_key.to_owned(),
            server: server.to_owned(),
            key: key.as_bytes().to_vec(),
            session,
            host,
            show_id,
            scene,
            handed_off: AtomicBool::new(false),
        };
        validate_ingest(server, key, prepared.host.origin.scheme() == "http")?;
        Ok(prepared)
    }
}
impl Drop for Prepared {
    fn drop(&mut self) {
        if !self.handed_off.load(Ordering::Acquire) {
            let host = self.host.clone();
            let payload = json!({"action":"stop","show_id":self.show_id,"session_id":self.session});
            let _ = thread::Builder::new()
                .name("boomin-release-reservation".into())
                .spawn(move || {
                    let _ = host.request("brand-broadcast", payload);
                });
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Hand {
    pub id: String,
    pub name: String,
}
enum Action {
    Stop,
    Invite(String),
}
pub struct Lease {
    pub show_key: String,
    tx: mpsc::Sender<Action>,
    sending: Arc<AtomicBool>,
    hands: Arc<Mutex<Vec<Hand>>>,
    failed: Arc<AtomicBool>,
}
impl Lease {
    pub fn open(p: &Prepared) -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        let sending = Arc::new(AtomicBool::new(false));
        let hands = Arc::new(Mutex::new(Vec::new()));
        let failed = Arc::new(AtomicBool::new(false));
        let worker = Worker {
            host: p.host.clone(),
            show: p.show_id,
            session: p.session,
            scene: p.scene.clone(),
            hands: hands.clone(),
            sending: sending.clone(),
            failed: failed.clone(),
        };
        thread::Builder::new()
            .name("boomin-brand-channel".into())
            .spawn(move || worker.run(rx))?;
        p.handed_off.store(true, Ordering::Release);
        Ok(Self {
            show_key: p.show_key.clone(),
            tx,
            sending,
            hands,
            failed,
        })
    }
    pub fn set_sending(&self, sending: bool) {
        self.sending.store(sending, Ordering::Relaxed);
    }
    pub fn expired(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }
    pub fn hands(&self) -> Vec<Hand> {
        self.hands.lock().unwrap().clone()
    }
    pub fn invite(&self, id: &str) -> Result<()> {
        ensure!(
            self.hands.lock().unwrap().iter().any(|h| h.id == id),
            "The viewer is no longer waiting"
        );
        self.tx
            .send(Action::Invite(id.to_owned()))
            .context("The broadcast has ended")
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        let _ = self.tx.send(Action::Stop);
    }
}

struct Worker {
    host: Host,
    show: Uuid,
    session: Uuid,
    scene: Value,
    hands: Arc<Mutex<Vec<Hand>>>,
    sending: Arc<AtomicBool>,
    failed: Arc<AtomicBool>,
}
impl Worker {
    fn report(&self, action: &str) -> Result<()> {
        let reply = self.host.request(
            "brand-broadcast",
            json!({"action":action,"show_id":self.show,"session_id":self.session}),
        )?;
        ensure!(
            reply["show_id"] == self.show.to_string()
                && reply["session_id"] == self.session.to_string()
                && reply["streaming"] == (action != "stop"),
            "Boomin returned a different broadcast session"
        );
        Ok(())
    }
    fn invite(&self, s: &Socket, id: &str) -> Result<()> {
        let name = self
            .hands
            .lock()
            .unwrap()
            .iter()
            .find(|hand| hand.id == id)
            .map(|h| h.name.clone())
            .context("The viewer is no longer waiting")?;
        let reply = self.host.request("guests", json!({"display_name":name}))?;
        let url = Url::parse(
            reply["invite_url"]
                .as_str()
                .context("No guest invitation")?,
        )?;
        let code = url
            .path()
            .strip_prefix("/connect/guest/")
            .context("Invalid guest invitation")?;
        ensure!(
            code.starts_with("gi_")
                && code
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)),
            "Invalid guest invitation"
        );
        s.send(json!({"type":"audience.invite","id":id,"url":url.as_str()}))?;
        self.hands.lock().unwrap().retain(|hand| hand.id != id);
        Ok(())
    }
    fn run(self, rx: mpsc::Receiver<Action>) {
        let mut socket: Option<Socket> = None;
        let mut last_connect = None;
        let mut started = false;
        let mut last_report = None;
        let mut last_confirmed = Instant::now();
        let mut door_owned = false;
        loop {
            match rx.recv_timeout(Duration::from_millis(150)) {
                Ok(Action::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Ok(Action::Invite(id)) => {
                    if let Some(s) = socket.as_ref() {
                        let _ = self.invite(s, &id);
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if self.sending.load(Ordering::Relaxed)
                && last_report.is_none_or(|t: Instant| {
                    t.elapsed() >= Duration::from_secs(if started { 12 } else { 2 })
                })
            {
                last_report = Some(Instant::now());
                if self
                    .report(if started { "heartbeat" } else { "start" })
                    .is_ok()
                {
                    started = true;
                    last_confirmed = Instant::now();
                }
            }
            // A stale or superseded lease must not keep publishing this program.
            if last_confirmed.elapsed() >= Duration::from_secs(43) {
                self.failed.store(true, Ordering::Release);
                break;
            }
            if !started {
                continue;
            }
            if socket.is_none()
                && last_connect.is_none_or(|t: Instant| t.elapsed() >= Duration::from_secs(3))
            {
                last_connect = Some(Instant::now());
                socket = Socket::open(&self.host, &self.scene).ok();
            }
            if let Some(s) = &socket {
                let result = (|| -> Result<()> {
                    for _ in 0..32 {
                        let Some(frame) = s.receive()? else { break };
                        match frame["type"].as_str() {
                            Some("audience.hands") => {
                                *self.hands.lock().unwrap() =
                                    serde_json::from_value(frame["hands"].clone())?;
                            }
                            Some("audience.snapshot") if !s.configured.get() => {
                                s.initially_open
                                    .set(frame["enabled"].as_bool() == Some(true));
                            }
                            Some("scene.published") => {
                                if !s.configured.replace(true) {
                                    door_owned |= !s.initially_open.get();
                                    s.send(json!({"type":"audience.configure","enabled":true,"direct_limit":4}))?;
                                }
                            }
                            Some("audience.invite.request") => {
                                if let Some(id) = frame["id"].as_str() {
                                    let _ = self.invite(s, id);
                                }
                            }
                            Some("error") | Some("audience.error") => {
                                bail!("Room control disconnected")
                            }
                            _ => {}
                        }
                    }
                    Ok(())
                })();
                if result.is_err() {
                    socket = None;
                    self.hands.lock().unwrap().clear();
                }
            }
        }
        if door_owned {
            if let Some(s) = socket {
                let _ =
                    s.send(json!({"type":"audience.configure","enabled":false,"direct_limit":4}));
            }
        }
        let _ = self.report("stop");
    }
}

// NSURLSession owns the websocket and its bounded receive queue. Only this worker uses the handle.
struct Socket {
    ptr: *mut c_void,
    configured: std::cell::Cell<bool>,
    initially_open: std::cell::Cell<bool>,
}
extern "C" {
    fn nr_brand_socket_open(url: *const c_char) -> *mut c_void;
    fn nr_brand_socket_send(s: *mut c_void, frame: *const c_char) -> bool;
    fn nr_brand_socket_receive(s: *mut c_void, out: *mut c_char, size: usize) -> i32;
    fn nr_brand_socket_close(s: *mut c_void);
}
impl Socket {
    fn open(host: &Host, scene: &Value) -> Result<Self> {
        let ticket = host.request("channel-ticket", json!({}))?;
        ensure!(
            ticket["room_id"].as_str() == Some(host.room.to_string().as_str())
                && ticket["role"] == "host",
            "Host access required"
        );
        let path = ticket["signaling_url"]
            .as_str()
            .context("Room control unavailable")?;
        let mut url = host.origin.join(path)?;
        ensure!(
            url.origin() == host.origin.origin() && url.path() == "/v1/app/live/rooms/channel",
            "Invalid control endpoint"
        );
        url.set_scheme(if host.origin.scheme() == "http" {
            "ws"
        } else {
            "wss"
        })
        .map_err(|_| anyhow::anyhow!("Invalid control scheme"))?;
        let url = CString::new(url.as_str())?;
        let ptr = unsafe { nr_brand_socket_open(url.as_ptr()) };
        ensure!(!ptr.is_null(), "Could not open room controls");
        let socket = Self {
            ptr,
            configured: false.into(),
            initially_open: false.into(),
        };
        socket.send(scene.clone())?;
        Ok(socket)
    }
    fn send(&self, frame: Value) -> Result<()> {
        let json = CString::new(frame.to_string())?;
        ensure!(
            unsafe { nr_brand_socket_send(self.ptr, json.as_ptr()) },
            "Room control unavailable"
        );
        Ok(())
    }
    fn receive(&self) -> Result<Option<Value>> {
        let mut bytes = [0i8; 32768];
        match unsafe { nr_brand_socket_receive(self.ptr, bytes.as_mut_ptr(), bytes.len()) } {
            0 => Ok(None),
            1 => Ok(Some(serde_json::from_slice(
                unsafe { CStr::from_ptr(bytes.as_ptr()) }.to_bytes(),
            )?)),
            _ => bail!("Room control disconnected"),
        }
    }
}
impl Drop for Socket {
    fn drop(&mut self) {
        unsafe { nr_brand_socket_close(self.ptr) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boomin_ingest_limits_local_and_provider_destinations() {
        assert!(validate_ingest("rtmps://live.cloudflare.com:443/live", "test", false).is_ok());
        assert!(validate_ingest("rtmp://127.0.0.1:19358/live", "test", true).is_ok());
        assert!(validate_ingest("rtmp://127.0.0.1:19358/live", "test", false).is_err());
        assert!(validate_ingest("rtmp://live.cloudflare.com/live", "test", false).is_err());
        assert!(validate_ingest("rtmps://example.org/live", "test", true).is_err());
        assert!(validate_ingest("rtmps://live.cloudflare.com/live", "test\nother", false).is_err());
    }
}

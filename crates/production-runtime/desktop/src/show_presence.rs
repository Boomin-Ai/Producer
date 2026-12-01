//! Publishes the on-air show’s host availability and routes stage requests into guest invitations.
use crate::engine::{Handle, RoomCommand};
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
#[derive(Deserialize)]
struct ChannelTicket {
    ticket: String,
    room_id: Uuid,
    role: String,
    signaling_url: String,
    expires_in: u64,
}

impl ChannelTicket {
    fn renew_at(&self) -> Result<Instant> {
        Instant::now()
            .checked_add(Duration::from_secs(self.expires_in) / 2)
            .context("Invalid room ticket lifetime")
    }
}

impl Host {
    fn channel_ticket(&self) -> Result<ChannelTicket> {
        let ticket: ChannelTicket =
            serde_json::from_value(self.request("channel-ticket", json!({}))?)?;
        ensure!(
            ticket.room_id == self.room && ticket.role == "host",
            "Host access required"
        );
        ensure!(
            !ticket.ticket.is_empty() && ticket.expires_in > 0,
            "Invalid room ticket"
        );
        Ok(ticket)
    }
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
                    "show_session_over" => "This live show session has ended",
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
    show_id: Uuid,
    session: Uuid,
    host: Host,
    scene: Value,
    handed_off: AtomicBool,
}
// This command travels only inside the process. Its credentials must never appear in debug traces.
impl std::fmt::Debug for Prepared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedShowPresence")
            .field("show", &self.show_id)
            .finish_non_exhaustive()
    }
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
        Ok(Self {
            show_key: show_key.to_owned(),
            session,
            host,
            show_id,
            scene,
            handed_off: AtomicBool::new(false),
        })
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
    Respond(String, bool),
}
pub struct Lease {
    pub show_key: String,
    tx: mpsc::Sender<Action>,
    ready: Arc<AtomicBool>,
    hands: Arc<Mutex<Vec<Hand>>>,
    failed: Arc<AtomicBool>,
    guest_error: Arc<Mutex<Option<String>>>,
}
impl Lease {
    pub fn open(p: &Prepared, handle: std::sync::Weak<Handle>) -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        let ready = Arc::new(AtomicBool::new(false));
        let hands = Arc::new(Mutex::new(Vec::new()));
        let failed = Arc::new(AtomicBool::new(false));
        let guest_error = Arc::new(Mutex::new(None));
        let worker = Worker {
            handle,
            guest_error: guest_error.clone(),
            host: p.host.clone(),
            show: p.show_id,
            session: p.session,
            scene: p.scene.clone(),
            hands: hands.clone(),
            ready: ready.clone(),
            failed: failed.clone(),
        };
        thread::Builder::new()
            .name("boomin-brand-channel".into())
            .spawn(move || worker.run(rx))?;
        p.handed_off.store(true, Ordering::Release);
        Ok(Self {
            show_key: p.show_key.clone(),
            tx,
            guest_error,
            ready,
            hands,
            failed,
        })
    }
    pub fn ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }
    pub fn expired(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }
    pub fn hands(&self) -> Vec<Hand> {
        self.hands.lock().unwrap().clone()
    }
    pub fn guest_error(&self) -> Option<String> {
        self.guest_error.lock().unwrap().clone()
    }
    pub fn respond(&self, id: &str, accept: bool) -> Result<()> {
        ensure!(
            self.hands.lock().unwrap().iter().any(|h| h.id == id),
            "The viewer is no longer waiting"
        );
        self.tx
            .send(Action::Respond(id.to_owned(), accept))
            .context("The live show has closed")
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        let _ = self.tx.send(Action::Stop);
    }
}

struct PendingGuest {
    id: String,
    session: String,
    since: Instant,
    delivered: bool,
}

struct Worker {
    handle: std::sync::Weak<Handle>,
    host: Host,
    show: Uuid,
    session: Uuid,
    scene: Value,
    hands: Arc<Mutex<Vec<Hand>>>,
    ready: Arc<AtomicBool>,
    failed: Arc<AtomicBool>,
    guest_error: Arc<Mutex<Option<String>>>,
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
                && reply["live"] == (action != "stop"),
            "Boomin returned a different show session"
        );
        Ok(())
    }
    fn respond(
        &self,
        socket: &Socket,
        id: &str,
        accept: bool,
        pending: &mut Option<PendingGuest>,
    ) -> Result<()> {
        ensure!(
            self.hands.lock().unwrap().iter().any(|h| h.id == id),
            "This guest has left"
        );
        if !accept {
            return socket.send(json!({"type":"audience.moderate","action":"decline","id":id}));
        }
        ensure!(pending.is_none(), "A guest invitation is being prepared");
        let handle = self.handle.upgrade().context("The studio closed")?;
        let reply = handle.request(RoomCommand::RtcStart {
            display_name: None,
            link: None,
            lan: false,
            rehearsal: false,
            output: None,
        })?;
        ensure!(
            reply["ok"] == true,
            "{}",
            reply["error"]
                .as_str()
                .unwrap_or("Could not prepare the guest link")
        );
        let session = handle.snapshot.lock().unwrap().producer_rtc["sessionId"]
            .as_str()
            .context("Guest session unavailable")?
            .to_owned();
        *pending = Some(PendingGuest {
            id: id.into(),
            session,
            since: Instant::now(),
            delivered: false,
        });
        Ok(())
    }
    fn update_invitation(&self, socket: &Socket, pending: &mut PendingGuest) -> Result<bool> {
        let handle = self.handle.upgrade().context("The studio closed")?;
        let status = handle.snapshot.lock().unwrap().producer_rtc.clone();
        if status["sessionId"] != pending.session || status["phase"] == "connected" {
            return Ok(true);
        }
        ensure!(
            !matches!(status["phase"].as_str(), Some("failed" | "ended")),
            "The guest session ended"
        );
        if pending.delivered {
            ensure!(
                pending.since.elapsed() < Duration::from_secs(120),
                "The guest invitation expired"
            );
            return Ok(false);
        }
        ensure!(
            self.hands
                .lock()
                .unwrap()
                .iter()
                .any(|h| h.id == pending.id),
            "This guest has left"
        );
        if status["linkReady"] == true {
            let reply = handle.request(RoomCommand::RtcLink)?;
            let url = crate::rtc_signaling::branded_invitation(
                reply["link"].as_str().context("The guest link expired")?,
            )?;
            socket.send(json!({"type":"audience.invite","id":pending.id,"url":url}))?;
            pending.delivered = true;
            return Ok(false);
        }
        ensure!(
            pending.since.elapsed() < Duration::from_secs(20),
            "The guest link could not be prepared. Try inviting again."
        );
        Ok(false)
    }
    fn cancel_pending(&self, pending: &mut Option<PendingGuest>) {
        if let (Some(p), Some(handle)) = (pending.take(), self.handle.upgrade()) {
            let _ = handle.send(RoomCommand::ClosePendingGuest(p.session));
        }
    }
    fn run(self, rx: mpsc::Receiver<Action>) {
        let mut socket: Option<Socket> = None;
        let mut last_connect = None;
        let mut started = false;
        let mut last_report = None;
        let mut last_confirmed = Instant::now();
        let mut door_owned = false;
        let mut accepting = false;
        let mut pending = None;
        loop {
            match rx.recv_timeout(Duration::from_millis(150)) {
                Ok(Action::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Ok(Action::Respond(id, accept)) => {
                    let result = socket
                        .as_ref()
                        .context("The studio is reconnecting")
                        .and_then(|s| self.respond(s, &id, accept, &mut pending));
                    *self.guest_error.lock().unwrap() = result.err().map(|e| e.to_string());
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if accepting
                && last_report.is_none_or(|t: Instant| {
                    t.elapsed() >= Duration::from_secs(if started { 12 } else { 2 })
                })
            {
                last_report = Some(Instant::now());
                if self
                    .report(if started { "heartbeat" } else { "start" })
                    .is_ok()
                {
                    self.ready.store(true, Ordering::Release);
                    started = true;
                    last_confirmed = Instant::now();
                }
            }
            // Stop advertising if the room or its presence lease cannot be reached.
            if last_confirmed.elapsed() >= Duration::from_secs(43) {
                self.failed.store(true, Ordering::Release);
                break;
            }
            if socket.is_none()
                && last_connect.is_none_or(|t: Instant| t.elapsed() >= Duration::from_secs(3))
            {
                last_connect = Some(Instant::now());
                socket = Socket::open(&self.host, &self.scene).ok();
            }
            if let Some(s) = &mut socket {
                let result = (|| -> Result<()> {
                    for _ in 0..32 {
                        let Some(frame) = s.receive()? else { break };
                        match frame["type"].as_str() {
                            Some("room.authorized") => s.authorized(&frame),
                            Some("audience.hands") => {
                                *self.hands.lock().unwrap() =
                                    serde_json::from_value(frame["hands"].clone())?;
                            }
                            Some("audience.snapshot") if !s.configured.get() => {
                                s.initially_open
                                    .set(frame["enabled"].as_bool() == Some(true));
                            }
                            Some("audience.snapshot") => {
                                accepting =
                                    frame["enabled"] == true && frame["host_online"] == true;
                                if !accepting {
                                    self.ready.store(false, Ordering::Release);
                                }
                            }
                            Some("scene.published") => {
                                if !s.configured.replace(true) {
                                    door_owned |= !s.initially_open.get();
                                    s.send(json!({"type":"audience.configure","enabled":true,"direct_limit":4}))?;
                                }
                            }
                            Some("audience.invite.request") => {
                                if let Some(id) = frame["id"].as_str() {
                                    let result = self.respond(s, id, true, &mut pending);
                                    *self.guest_error.lock().unwrap() =
                                        result.err().map(|e| e.to_string());
                                }
                            }
                            Some("error") | Some("audience.error") => {
                                bail!("Room control disconnected")
                            }
                            _ => {}
                        }
                    }
                    s.renew_if_due(&self.host)?;
                    if let Some(guest) = &mut pending {
                        match self.update_invitation(s, guest) {
                            Ok(true) => {
                                pending.take();
                            }
                            Ok(false) => {}
                            Err(error) => {
                                *self.guest_error.lock().unwrap() = Some(error.to_string());
                                self.cancel_pending(&mut pending);
                            }
                        }
                    }
                    Ok(())
                })();
                if result.is_err() {
                    self.cancel_pending(&mut pending);
                    socket = None;
                    accepting = false;
                    self.ready.store(false, Ordering::Release);
                    last_report = None;
                    self.hands.lock().unwrap().clear();
                }
            }
        }
        self.cancel_pending(&mut pending);
        self.ready.store(false, Ordering::Release);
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
    #[cfg(not(windows))]
    ptr: *mut c_void,
    #[cfg(windows)]
    client: std::cell::RefCell<tokio_tungstenite::tungstenite::WebSocket<tokio_tungstenite::tungstenite::stream::MaybeTlsStream<std::net::TcpStream>>>,
    configured: std::cell::Cell<bool>,
    initially_open: std::cell::Cell<bool>,
    renew_at: Instant,
    awaiting_authorization: Option<(String, Instant)>,
}
#[cfg(not(windows))]
extern "C" {
    fn nr_brand_socket_open(url: *const c_char) -> *mut c_void;
    fn nr_brand_socket_send(s: *mut c_void, frame: *const c_char) -> bool;
    fn nr_brand_socket_receive(s: *mut c_void, out: *mut c_char, size: usize) -> i32;
    fn nr_brand_socket_close(s: *mut c_void);
}
impl Socket {
    fn open(host: &Host, scene: &Value) -> Result<Self> {
        let ticket = host.channel_ticket()?;
        let renew_at = ticket.renew_at()?;
        let mut url = host.origin.join(&ticket.signaling_url)?;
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
        #[cfg(windows)]
        let client={
            use tokio_tungstenite::tungstenite::{connect,stream::MaybeTlsStream};
            let (mut ws,_)=connect(url.as_str()).map_err(|_|anyhow::anyhow!("Could not connect to room controls"))?;
            let tcp=match ws.get_mut(){MaybeTlsStream::Plain(t)=>t,MaybeTlsStream::Rustls(t)=>&mut t.sock,_=>bail!("Unsupported room control transport")};
            tcp.set_read_timeout(Some(Duration::from_millis(5)))?;
            tcp.set_write_timeout(Some(Duration::from_secs(3)))?;
            std::cell::RefCell::new(ws)
        };
        #[cfg(not(windows))]
        let url = CString::new(url.as_str())?;
        #[cfg(not(windows))]
        let ptr = unsafe { nr_brand_socket_open(url.as_ptr()) };
        #[cfg(not(windows))]
        ensure!(!ptr.is_null(), "Could not open room controls");
        let socket = Self {
            #[cfg(not(windows))]
            ptr,
            #[cfg(windows)]
            client,
            configured: false.into(),
            initially_open: false.into(),
            renew_at,
            awaiting_authorization: None,
        };
        socket.send(scene.clone())?;
        Ok(socket)
    }
    // The socket and the show lease have different credentials and lifetimes.
    // Renew in place so the registered publisher keeps its waiting guests.
    fn renew_if_due(&mut self, host: &Host) -> Result<()> {
        if let Some((_, sent_at)) = &self.awaiting_authorization {
            ensure!(
                sent_at.elapsed() < Duration::from_secs(8),
                "Room ticket renewal timed out"
            );
        } else if Instant::now() >= self.renew_at {
            let ticket = host.channel_ticket()?;
            let id = Uuid::new_v4().to_string();
            self.send(json!({"type":"auth.refresh","request_id":id,"ticket":ticket.ticket}))?;
            self.awaiting_authorization = Some((id, Instant::now()));
            self.renew_at = ticket.renew_at()?;
        }
        Ok(())
    }
    fn authorized(&mut self, frame: &Value) {
        if self
            .awaiting_authorization
            .as_ref()
            .is_some_and(|(id, _)| frame["request_id"].as_str() == Some(id))
        {
            self.awaiting_authorization = None;
        }
    }
    #[cfg(windows)]
    fn send(&self, frame:Value)->Result<()>{
        self.client.borrow_mut().send(tokio_tungstenite::tungstenite::Message::text(frame.to_string())).context("Send room control")?;Ok(())
    }
    #[cfg(windows)]
    fn receive(&self)->Result<Option<Value>>{
        use tokio_tungstenite::tungstenite::{Error,Message};
        match self.client.borrow_mut().read(){
            Ok(Message::Text(text))=>{ensure!(text.len()<32768,"Room control message too large");Ok(Some(serde_json::from_str(&text)?))},
            Ok(Message::Close(_))=>bail!("Room control disconnected"),
            Ok(_)=>Ok(None),
            Err(Error::Io(e)) if matches!(e.kind(),std::io::ErrorKind::WouldBlock|std::io::ErrorKind::TimedOut)=>Ok(None),
            Err(_)=>bail!("Room control disconnected"),
        }
    }
    #[cfg(not(windows))]
    fn send(&self, frame: Value) -> Result<()> {
        let json = CString::new(frame.to_string())?;
        ensure!(
            unsafe { nr_brand_socket_send(self.ptr, json.as_ptr()) },
            "Room control unavailable"
        );
        Ok(())
    }
    #[cfg(not(windows))]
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
#[cfg(not(windows))]
impl Drop for Socket {
    fn drop(&mut self) {
        unsafe { nr_brand_socket_close(self.ptr) }
    }
}

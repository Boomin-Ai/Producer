//! Device-owned peer session. Signaling codes are available only on explicit
//! local request. The ordinary room snapshot contains route and health only.
use crate::{p0_call::Guest,rtc_signaling as signal};
use std::sync::atomic::{AtomicBool,Ordering};
use sha2::{Digest, Sha256};
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    path::Path, process::{Child, ChildStdin, Command, Stdio}, sync::{Arc,Mutex},
    time::{Duration,Instant}
};

#[cfg(target_os="macos")]
use std::os::{fd::AsRawFd, unix::{net::UnixStream,process::CommandExt}};
const HELPER:&str=if cfg!(windows) {"rtc/producer-rtc.exe"} else {"producer-rtc"};

pub struct Peer {
    #[cfg(windows)]
    pub program_audio: Option<std::sync::mpsc::SyncSender<Vec<i16>>>,
    child: Child,
    input: Arc<Mutex<ChildStdin>>,
    cancel: Arc<AtomicBool>,
    observed: Arc<Mutex<Observed>>,
    started: Instant,

}

struct Observed {
    status: Value,
    code: Option<Value>,
    ever_connected: bool,
    link: Option<String>,
    reply: Option<Value>,
}

pub fn idle() -> Value {
    json!({"phase":"idle","routePolicy":"directOnly","hostedRelayEnabled":false})
}

/// A portable room file must never transfer a qualification to another Mac.
#[cfg(target_os="macos")]
pub fn capacity(root:&Path)->Value {
    let unknown=json!({"testedGuests":null,"productionQualified":false});
    let Ok(bytes)=std::fs::read(root.join("rtc-capacity.json")) else {return unknown};
    let Ok(receipt)=serde_json::from_slice::<Value>(&bytes) else {return unknown};
    let Ok(device)=Command::new("/usr/sbin/ioreg").args(["-rd1","-c","IOPlatformExpertDevice"]).output() else {return unknown};
    use sha2::{Digest,Sha256};
    let registry=String::from_utf8_lossy(&device.stdout);
    let Some(uuid)=registry.lines().find_map(|line|line.split_once("\"IOPlatformUUID\" = \"").and_then(|(_,id)|id.strip_suffix('"'))) else {return unknown};
    if receipt["deviceKey"]!=format!("{:x}",Sha256::digest(uuid.as_bytes())) {return unknown}
    json!({"testedGuests":receipt["testedGuests"],"workload":receipt["workload"],"productionQualified":false})
}

#[cfg(windows)]
pub fn capacity(_: &Path)->Value {json!({"testedGuests":null,"productionQualified":false})}

#[cfg(windows)]
const QA_SIGNALING_ORIGIN: &str = "https://producer-linux-guest-staging.kleveland-bishop.workers.dev";

#[cfg(windows)]
fn isolated_rehearsal(root: &Path, profile: &Path, ice: &Path, rehearsal: bool, origin: &str) -> bool {
    rehearsal && origin == QA_SIGNALING_ORIGIN && root.is_absolute() && root == profile
        && ice == root.join("ice.json") && ice.is_file()
        && root.join(".producer-rtc-qualification").is_file()
}

fn staging_relay(_root: &Path, _rehearsal: bool, _origin: &str) -> bool {
    let Some(ice) = std::env::var_os("PRODUCER_STAGING_ICE_FILE") else { return false };
    let ice = Path::new(&ice);
    if cfg!(debug_assertions) { return ice.is_file() }
    #[cfg(windows)]
    if std::env::var("PRODUCER_STAGING_REHEARSAL").as_deref() == Ok("1") {
        if let Some(profile) = std::env::var_os("PRODUCER_NATIVE_ROOM_HOME") {
            return isolated_rehearsal(_root, Path::new(&profile), ice, _rehearsal, _origin);
        }
    }
    false
}

fn description(code:&str, kind:&str, allow_relay:bool) -> Result<Value> {
    if code.len()>96000 { bail!("Call code is too large"); }
    let d:Value=serde_json::from_str(code).context("Copy a Producer RTC call code first")?;
    let sdp=d["sdp"].as_str().unwrap_or_default();
    if d["protocol"]!="producer-rtc/1" || d["type"]!=kind || !sdp.starts_with("v=0") ||
        !sdp.contains("a=fingerprint:sha-256 ") || !sdp.contains("a=candidate:") ||
        (!allow_relay && sdp.lines().any(|l|l.contains(" typ relay"))) {
        bail!("Expected a direct Producer RTC {kind} code");
    }
    Ok(d)
}

impl Peer {
    fn signaling_config(root: &Path) -> std::path::PathBuf {
        let path = root.join("rtc-signaling.json");
        if path.is_file() {
            path
        } else {
            crate::workspace_root().join("rtc-signaling.json")
        }
    }

    pub(crate) fn can_host_direct(root: &Path) -> bool {
        (Self::signaling_config(root).is_file() || root.join("boomin/room-binding.json").is_file())
            && std::env::current_exe().is_ok_and(|exe| exe.parent().unwrap_or(Path::new(".")).join(HELPER).is_file())
    }

    pub fn start(root:&Path, room_link:Option<&str>, lan:bool, rehearsal:bool, start_muted:bool, display_name:Option<&str>, program:Arc<Mutex<Option<Arc<crate::platform::Shared>>>>, portrait:bool) -> Result<(Self,Guest)> {
        let join=room_link.map(signal::parse).transpose()?;
        let session_id=crate::stage_history::new_id()?;
        let identity=if join.is_some(){Some(json!({"id":crate::stage_history::participant(root)?,"name":crate::stage_history::name(display_name.or(if rehearsal{Some("Witness guest")}else{None}))}))}else{None};
        let mut host=None;
        if join.is_none() {
            let config = Self::signaling_config(root);
            host = Some(if config.is_file() {
                let cfg: Value = serde_json::from_slice(&std::fs::read(config)?)?;
                let origin = signal::origin(cfg["origin"].as_str().context("Missing signaling origin")?)?;
                (origin.clone(), format!("{origin}/sessions"), cfg["createKey"].as_str().context("Missing studio signaling credential")?.to_owned())
            } else {
                crate::room_share::direct_session_host(root)?
            });
        }
        let origin = if let Some(link) = &join {
            url::Url::parse(&link.page)?.origin().ascii_serialization()
        } else {
            host.as_ref().map(|(origin, _, _)| origin.clone()).unwrap_or_default()
        };
        let allow_relay = staging_relay(root, rehearsal, &origin);
        #[cfg(windows)]
        let send_program = join.is_none() && (!rehearsal || (allow_relay && origin == QA_SIGNALING_ORIGIN
            && std::env::var("PRODUCER_STAGING_REHEARSAL").as_deref() == Ok("1")));
        let helper=std::env::current_exe()?.parent().context("Find Producer directory")?.join(HELPER);
        #[cfg(target_os="macos")]
        let (mut child,media,stage_writer,stage_fd)={
        let (reader,writer)=UnixStream::pair()?;
        let fd=writer.as_raw_fd();
        let (stage_reader, stage_writer)=UnixStream::pair()?;
        let stage_fd=join.is_none().then(||stage_reader.as_raw_fd());
        let media=Guest::from_socket(root.join("producer-rtc-session"),reader)?;
        let mut command=Command::new(helper);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        command.env("PRODUCER_RTC_MEDIA_FD",fd.to_string());
        if join.is_some(){command.arg("--stage-monitor");}
        if start_muted {command.arg("--start-muted");}
        if lan {command.arg("--lan");}
        if rehearsal {command.arg("--rehearsal");} else {command.arg("--camera");}
        if let Some(fd)=stage_fd {
            command.env("PRODUCER_STAGE_RETURN_FD",fd.to_string());
        }
        unsafe { command.pre_exec(move ||{
            if libc::fcntl(fd,libc::F_SETFD,0)<0 { return Err(std::io::Error::last_os_error()); }
            if let Some(s)=stage_fd {if libc::fcntl(s,libc::F_SETFD,0)<0 {return Err(std::io::Error::last_os_error());}}
            Ok(())
        }); }
        let mut child=command.spawn().context("Open bundled Producer RTC peer")?;
        drop(writer);
        drop(stage_reader);
            (child,media,stage_writer,stage_fd)
        };
        #[cfg(windows)]
        let (mut child,media,stage_file,mut stage_map)={
            use std::os::windows::process::CommandExt;
            let mut command=Command::new(helper);
            let stage_file=tempfile::NamedTempFile::new()?;
            stage_file.as_file().set_len(1920*1080*4)?;
            let stage_map=unsafe { memmap2::MmapMut::map_mut(stage_file.as_file())? };
            command.env("PRODUCER_STAGE_MAP",stage_file.path());
            if send_program { command.arg("--program-audio"); }
            command.creation_flags(0x08000000).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
            if !allow_relay{command.env_remove("PRODUCER_STAGING_ICE_FILE");}
            if join.is_some(){command.arg("--stage-monitor");}
            if start_muted{command.arg("--start-muted");}
            if rehearsal && !send_program {command.arg("--rehearsal");}
            if portrait{command.arg("--portrait");}
            if lan{command.arg("--lan");}
            let mut child=command.spawn().context("Open bundled Windows Producer RTC peer")?;
            let guest=Guest::from_socket(root.join("producer-rtc-session"),child.stderr.take().unwrap())?;
            (child,guest,stage_file,stage_map)
        };
        let stdout=child.stdout.take().unwrap();
        let input=child.stdin.take().unwrap();
        let output = if portrait { "portrait" } else { "landscape" };
        let observed=Arc::new(Mutex::new(Observed {
            status:json!({"sessionId":session_id,"role":if join.is_none(){"host"}else{"guest"},"phase":"gathering","routePolicy":if allow_relay{"stagingRelay"}else{"directOnly"},"hostedRelayEnabled":allow_relay,"outputOrientation":output,"discovery":if lan{"local interfaces"}else{"STUN + local interfaces"}}),
            code:None,ever_connected:false,link:None,reply:None
        }));
        let thread_state=observed.clone();
        let input=Arc::new(Mutex::new(input));
        #[cfg(windows)]
        let program_audio = if send_program {
            let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<i16>>(4);
            let pipe = input.clone();
            std::thread::Builder::new().name("rtc-program-audio".into()).spawn(move || {
                use base64::Engine;
                while let Ok(samples) = rx.recv() {
                    let bytes: Vec<_> = samples.iter().flat_map(|sample| sample.to_le_bytes()).collect();
                    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
                    if Self::write(&pipe, &json!({"programAudio": encoded})).is_err() { break; }
                }
            })?;
            Some(tx)
        } else { None };
        let peer=Self{child,input,#[cfg(windows)] program_audio,observed,started:Instant::now(),cancel:Arc::new(AtomicBool::new(false))};
        #[cfg(target_os="macos")]
        if stage_fd.is_some() {
            let done=peer.cancel.clone();
            let mut sink=stage_writer;
            let health=peer.observed.clone();
            // This dedicated writer can block during helper startup. Ending the peer closes its socket.
            std::thread::Builder::new().name("producer-stage-return".into()).spawn(move || {
                let bus_index = if portrait { 4 } else { 3 };
                let mut packet = Vec::new();
                let mut sent = 0u64;
                while !done.load(Ordering::Acquire) {
                    let tick = Instant::now();
                    let frame = program.lock().unwrap().as_ref().and_then(|m| m.frame(bus_index));
                    if let Some(frame) = frame {
                        let (width, height) = (frame.width, frame.height);
                        if frame.write_stage_packet(&mut packet) {
                            // Release the encoder-pool surface before the socket can block.
                            drop(frame);
                            if sink.write_all(&packet).is_err() {
                                health.lock().unwrap().status["stageReturn"] = json!("closed");
                                break;
                            }
                            sent += 1;
                            if sent % 30 == 1 {
                                let mut observed = health.lock().unwrap();
                                observed.status["stageReturnFrames"] = json!(sent);
                                observed.status["stageReturnSize"] = json!({"width":width,"height":height});
                            }
                        } else {
                            health.lock().unwrap().status["stageReturn"] = json!("unsupported surface");
                        }
                    }
                    std::thread::sleep(Duration::from_millis(33).saturating_sub(tick.elapsed()));
                }
            })?;
        }
        #[cfg(windows)]
        let (surface_copied, acknowledgements)=std::sync::mpsc::sync_channel(1);
        #[cfg(windows)]
        {
            let done=peer.cancel.clone();
            let input=peer.input.clone();
            let guest_side=join.is_some();
            std::thread::Builder::new().name("producer-windows-stage-return".into()).spawn(move||{
                use base64::Engine;
                let _file=stage_file;
                let index=if guest_side {0} else if portrait {4} else {3};
                let mut previous=None;
                let mut outstanding=false;
                while !done.load(Ordering::Acquire) {
                    if outstanding {
                        match acknowledgements.recv_timeout(Duration::from_millis(100)) {
                            Ok(())=>outstanding=false,
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout)=>continue,
                            Err(_)=>break,
                        }
                    }
                    let shared=program.lock().unwrap().clone();
                    let Some(shared)=shared else {
                        std::thread::sleep(Duration::from_millis(10));
                        continue;
                    };
                    let frame=if guest_side {
                        std::thread::sleep(Duration::from_millis(4));
                        shared.frame(index)
                    } else {
                        // Wake on publication so scheduling jitter cannot skip a whole
                        // frame between the readback and the RTC sender's next tick.
                        let slot=shared.frames[index].lock().unwrap();
                        let (slot,_)=shared.output_ready[index-3].wait_timeout_while(
                            slot, Duration::from_millis(100),
                            |f| f.as_ref().map(|f|f.at)==previous,
                        ).unwrap();
                        slot.clone()
                    };
                    if let Some(f)=frame.filter(|f|Some(f.at)!=previous) {
                        previous=Some(f.at);
                        let (w,h)=if guest_side {(640,360)} else {
                            let scale=(1920.0/f.width.max(f.height) as f64).min(1080.0/f.width.min(f.height) as f64).min(1.0);
                            (((f.width as f64*scale) as usize & !1).max(2),((f.height as f64*scale) as usize & !1).max(2))
                        };
                        if f.bgra.len()<=stage_map.len() && f.bgra.len()==4*f.width*f.height {
                            stage_map[..f.bgra.len()].copy_from_slice(&f.bgra);
                            if Self::write(&input,&json!({"stageFrame":[f.width,f.height,w,h]})).is_err(){break;}
                            outstanding=true;
                            continue;
                        }
                        let mut rgb=Vec::with_capacity(w*h*3);
                        for y in 0..h {for x in 0..w {
                            let i=4*((y*f.height/h)*f.width+x*f.width/w);
                            rgb.extend_from_slice(&[f.bgra[i+2],f.bgra[i+1],f.bgra[i]]);
                        }}
                        let mut jpg=Vec::new();
                        if image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg,85)
                            .encode(&rgb,w as u32,h as u32,image::ExtendedColorType::Rgb8).is_ok() {
                            if Self::write(&input,&json!({"frame":base64::engine::general_purpose::STANDARD.encode(jpg)})).is_err(){break;}
                        }
                    }
                }
            })?;
        }
        std::thread::Builder::new().name("producer-rtc-events".into()).spawn(move ||{
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let Ok(event)=serde_json::from_str::<Value>(&line) else {continue};
                #[cfg(windows)]
                if event.get("stageFrameCopied")==Some(&Value::Bool(true)) {let _=surface_copied.try_send(());continue;}
                let mut s=thread_state.lock().unwrap();
                if let Some(d)=event.get("description") {
                    s.code=Some(d.clone()); s.status["codeReady"]=json!(true);
                    if !s.ever_connected {s.status["phase"]=json!("waiting");}
                }
                if let Some(phase)=event.get("phase") {
                    s.status["phase"]=phase.clone(); s.ever_connected |= phase=="connected";
                    if phase=="connected" {s.status["pendingAdmission"]=json!(false);s.code=None;s.status["codeReady"]=json!(false);}
                }
                for k in ["reason","warning","stats","stageTally","guestMuted","microphoneEnabled","cameraEnabled"] {if let Some(v)=event.get(k){s.status[k]=v.clone();}}
            }
            let mut s=thread_state.lock().unwrap();
            if s.status["phase"]!="failed" {s.status["phase"]=json!("ended");}
            s.code=None;s.status["codeReady"]=json!(false);
        })?;
        let shared=peer.observed.clone();
        let sink=peer.input.clone();
        let cancel=peer.cancel.clone();
        std::thread::Builder::new().name("producer-room-link".into()).spawn(move ||{
            let exchange=(|| -> Result<()> {
                let limit=Instant::now()+Duration::from_secs(115);
                let active=|| !cancel.load(Ordering::Acquire) && Instant::now()<limit;
                if let Some(link)=&join {
                    let offer=signal::request("GET",&format!("{}/offer",link.page),&link.guest,None)?;
                    Self::write(&sink,&json!({"description":description(&offer.to_string(),"offer",allow_relay)?}))?;
                } else {Self::write(&sink,&json!({"offer":true}))?;}
                let mut code=loop{
                    if !active(){bail!("Studio link expired");}
                    if let Some(d)=shared.lock().unwrap().code.clone(){break d;}
                    std::thread::sleep(Duration::from_millis(80));
                };
                if let Some(link)=join {
                    code["guest"]=json!(identity);
                    shared.lock().unwrap().status["answerFingerprint"]=json!(format!("{:x}",Sha256::digest(code["sdp"].as_str().context("Missing answer SDP")?.as_bytes())));
                    signal::request("POST",&format!("{}/answer",link.page),&link.guest,Some(&code))?;
                    shared.lock().unwrap().status["pendingAdmission"]=json!(true);
                    return Ok(());
                }
                let (base,sessions,key)=host.unwrap();
                let created=signal::request("POST",&sessions,&key,Some(&code))?;
                let url=created["link"].as_str().context("Missing studio link")?;
                let link=signal::parse(url)?;
                if url::Url::parse(&link.page)?.origin().ascii_serialization()!=base {bail!("Signaling origin changed");}
                let owner=created["owner"].as_str().context("Missing room owner capability")?;
                {let mut s=shared.lock().unwrap();s.link=Some(url.into());s.status["linkReady"]=json!(true);}
                let result=(||->Result<()>{
                    while active(){
                        let r=signal::request("GET",&format!("{}/answer",link.page),owner,None)?;
                        if !r["answer"].is_null(){
                            let reply=description(&r["answer"].to_string(),"answer",allow_relay)?;
                            let mut s=shared.lock().unwrap();
                            s.status["displayName"]=json!(crate::stage_history::name(reply["guest"]["name"].as_str()));
                            let id=reply["guest"]["id"].as_str().filter(|v|v.len()==32 && v.bytes().all(|c|c.is_ascii_hexdigit())).unwrap_or(&session_id);
                            s.status["participantId"]=json!(id);s.reply=Some(reply);s.status["admitReady"]=json!(true);
                            s.status["linkReady"]=json!(false);s.link=None;return Ok(());
                        }
                        std::thread::sleep(Duration::from_millis(750));
                    }
                    bail!("Studio link expired")
                })();
                let _=signal::request("POST",&format!("{}/close",link.page),owner,None);
                result
            })();
            if let Err(e)=exchange {let mut s=shared.lock().unwrap();s.status["phase"]=json!("failed");s.status["reason"]=json!(e.to_string());s.status["linkReady"]=json!(false);s.link=None;}
        })?;
        Ok((peer,media))
    }
    fn write(input:&Mutex<ChildStdin>,cmd:&Value)->Result<()> {
        let mut w=input.lock().unwrap();serde_json::to_writer(&mut *w,cmd)?;w.write_all(b"\n")?;w.flush()?;Ok(())
    }
    #[cfg(windows)]
    pub fn send_program_audio(sender: &Option<std::sync::mpsc::SyncSender<Vec<i16>>>, stereo: &[f32]) {
        if let Some(tx) = sender {
            let mono = stereo.chunks_exact(2).map(|pair| {
                (((pair[0] + pair[1]) * 0.5).clamp(-1., 1.) * i16::MAX as f32) as i16
            }).collect();
            let _ = tx.try_send(mono);
        }
    }
    pub fn set_media(&self, microphone:Option<bool>,camera:Option<bool>)->Result<()> {
        if let Some(on)=microphone {Self::write(&self.input,&json!({"microphone":on}))?;}
        if let Some(on)=camera {Self::write(&self.input,&json!({"camera":on}))?;}
        Ok(())
    }
    pub fn mute_guest(&self, muted:bool)->Result<()> {
        Self::write(&self.input,&json!({"guestMuted":muted}))
    }
    pub fn tally(&self, staged:bool)->Result<()> {Self::write(&self.input,&json!({"stage":staged}))}
    pub fn admit(&mut self, attestation:Option<(&str,&str,&str)>)->Result<()> {
        let mut s=self.observed.lock().unwrap();
        let reply=s.reply.as_ref().context("No guest is waiting for admission")?;
        if let Some((session, fingerprint, brand)) = attestation {
            let hash = format!("{:x}", Sha256::digest(reply["sdp"].as_str().context("Missing answer SDP")?.as_bytes()));
            if s.status["sessionId"] != session || hash != fingerprint || brand.trim().is_empty() {
                bail!("Workspace admission no longer matches the waiting peer");
            }
        }
        Self::write(&self.input,&json!({"description":reply}))?;
        if let Some((_,_,brand))=attestation {s.status["verifiedBoominBrand"]=json!(crate::stage_history::name(Some(brand)));}
        s.reply=None;s.status["admitReady"]=json!(false);Ok(())
    }
    pub fn link(&self)->Result<String>{
        self.observed.lock().unwrap().link.clone().context("Studio link is not ready")
    }
    pub fn status(&mut self)->Value {
        let mut s=self.observed.lock().unwrap();
        if !s.ever_connected && self.started.elapsed()>Duration::from_secs(120) && !matches!(s.status["phase"].as_str(),Some("ended"|"failed")) {
            s.status["phase"]=json!("failed");s.status["reason"]=json!("Direct call timed out. End the call and create a fresh invite.");
        }
        if s.status["phase"]=="failed" && !self.cancel.swap(true,Ordering::AcqRel) {
            let _=self.child.kill();
            s.code=None;s.reply=None;s.link=None;
            s.status["linkReady"]=json!(false);s.status["admitReady"]=json!(false);
        }
        let stats = &s.status["stats"];
        let direct = |kind: &Value| matches!(kind.as_str(), Some("host" | "srflx" | "prflx"));
        let route = if s.status["phase"] == "connected" && direct(&stats["local"]) && direct(&stats["remote"]) {
            "direct"
        } else { "unconfirmed" };
        if s.status["mediaRoute"] != route {
            s.status["mediaRoute"] = json!(route);
            s.status["mediaRouteSinceMs"] = json!(self.started.elapsed().as_millis());
        }
        s.status.clone()
    }
}
impl Drop for Peer {fn drop(&mut self){self.cancel.store(true,Ordering::Release);let _=self.child.kill();let _=self.child.wait();}}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn code_rejects_wrong_role_and_relay() {
        let mut d=json!({"protocol":"producer-rtc/1","type":"offer","sdp":"v=0\r\na=fingerprint:sha-256 FF\r\na=candidate:1 1 udp 1 127.0.0.1 1 typ host\r\n"});
        assert!(description(&d.to_string(),"offer",false).is_ok());
        assert!(description(&d.to_string(),"answer",false).is_err());
        d["sdp"]=json!(d["sdp"].as_str().unwrap().replace("typ host","typ relay"));
        assert!(description(&d.to_string(),"offer",false).is_err());
        assert!(description(&d.to_string(),"offer",true).is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn release_relay_requires_an_isolated_staging_rehearsal() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let ice = root.join("ice.json");
        std::fs::write(&ice, "{}").unwrap();
        let allowed = |profile: &Path, ice: &Path, rehearsal, origin| {
            isolated_rehearsal(root, profile, ice, rehearsal, origin)
        };
        assert!(!allowed(root, &ice, true, QA_SIGNALING_ORIGIN));
        std::fs::write(root.join(".producer-rtc-qualification"), "").unwrap();
        assert!(allowed(root, &ice, true, QA_SIGNALING_ORIGIN));
        assert!(!allowed(root, &ice, false, QA_SIGNALING_ORIGIN));
        assert!(!allowed(root, &ice, true, "https://producer.dev"));
        assert!(!allowed(&root.join("other"), &ice, true, QA_SIGNALING_ORIGIN));
        assert!(!allowed(root, &root.join("other-ice.json"), true, QA_SIGNALING_ORIGIN));
    }
}

use super::{nr_monkey_audio,nr_monkey_state,Phase,Session};
use crate::platform::Frame;
use base64::Engine;
use serde_json::{json,Value};
use std::{ffi::{c_char,c_void},io::{BufRead,BufReader,Write},process::{ChildStdin,Command,Stdio},sync::{Arc,Mutex}};
use std::os::windows::process::CommandExt;

struct Browser { owner:usize, input:ChildStdin, visible:bool, pid:u32 }
static BROWSER:Mutex<Option<Browser>>=Mutex::new(None);
fn send(b:&mut Browser,v:Value)->bool {writeln!(b.input,"{v}").and_then(|_|b.input.flush()).is_ok()}
fn command(owner:usize,v:Value){
    if let Some(b)=BROWSER.lock().unwrap().as_mut().filter(|b|b.owner==owner){send(b,v);}
}
pub(super) unsafe fn nr_monkey_open(ctx:*const c_void,_script:*const c_char,monkey:bool){
    let session=Arc::from_raw(ctx.cast::<Session>());
    if let Err(error)=open(&session,monkey){eprintln!("Studio Browser: {error}");session.0.lock().unwrap().reset(Phase::Unavailable,0);}
}
fn open(session:&Arc<Session>,monkey:bool)->anyhow::Result<()>{
    let owner=Arc::as_ptr(session) as usize;
    let mut slot=BROWSER.lock().unwrap();
    if let Some(b)=slot.as_mut().filter(|b|b.owner==owner){
        if send(b,json!({"open":monkey})){return Ok(())}
    }
    if let Some(mut old)=slot.take(){send(&mut old,json!({"end":true}));}
    let exe=std::env::current_exe()?.with_file_name("browser").join("producer-browser.exe");
    let mut child=Command::new(exe).arg(crate::workspace_root().join("studio-browser")).creation_flags(0x08000000)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    let pid=child.id();
    let mut b=Browser{owner,pid,input:child.stdin.take().unwrap(),visible:true};
    send(&mut b,json!({"open":monkey})); *slot=Some(b);
    let output=child.stdout.take().unwrap();
    let session=session.clone();
    std::thread::spawn(move||{
        for line in BufReader::new(output).lines().map_while(Result::ok){
            let Ok(v)=serde_json::from_str::<Value>(&line) else{continue};
            if let Some(visible)=v["visible"].as_bool(){
                if let Some(b)=BROWSER.lock().unwrap().as_mut().filter(|b|b.pid==pid){b.visible=visible;}
                continue;
            }
            if let Some(tab)=v["discordPoll"].as_i64().and_then(|tab|i32::try_from(tab).ok()).filter(|tab|*tab>0){
                crate::discord::nr_discord_select_tab(tab);
                let mut bytes=[0u8;512];
                let len=unsafe{crate::discord::nr_discord_capture_selection(tab,bytes.as_mut_ptr(),bytes.len())};
                let selection=serde_json::from_slice::<Value>(&bytes[..len]).unwrap_or(Value::Null);
                if let Some(b)=BROWSER.lock().unwrap().as_mut().filter(|b|b.pid==pid){
                    send(b,json!({"discordTab":tab,"selection":selection}));
                }
                continue;
            }
            if let Some(tab)=v["discordClosed"].as_i64().and_then(|tab|i32::try_from(tab).ok()){
                crate::discord::nr_discord_close_tab(tab);
                continue;
            }
            if let Some(tab)=v["discordCapture"].as_i64().and_then(|tab|i32::try_from(tab).ok()){
                let packet=json!({"result":{"value":v["value"]}}).to_string();
                unsafe{crate::discord::nr_discord_capture_result(tab,packet.as_ptr(),packet.len())};
                continue;
            }
            let id=v["id"].as_u64().unwrap_or(0) as u32;
            let kind=v["type"].as_str().unwrap_or("");
            let event=match kind {"opened"=>10,"closed"=>0,"ready"=>7,"searching"=>8,"match"|"pending"=>1,"noCamera"=>6,"pulse"=>2,"skipFailed"=>3,"unavailable"=>4,"actionFailed"=>v["event"].as_i64().unwrap_or(9) as i32,_=>-1};
            if event>=0 {unsafe{nr_monkey_state(&session,event,id)};continue;}
            if !session.0.lock().unwrap().receiving(id){continue;}
            let Some(data)=v["data"].as_str().filter(|s|s.len()<=1024*1024) else{continue};
            let Ok(bytes)=base64::engine::general_purpose::STANDARD.decode(data) else{continue};
            if kind=="audio" {unsafe{nr_monkey_audio(&session,id,bytes.as_ptr(),bytes.len())};}
            if kind=="video" {
                let mut reader=image::ImageReader::with_format(std::io::Cursor::new(bytes),image::ImageFormat::Jpeg);
                let mut limits=image::Limits::default();limits.max_image_width=Some(1920);limits.max_image_height=Some(1920);reader.limits(limits);
                if let Ok(img)=reader.decode(){
                    let mut pixels=img.into_rgba8();let (w,h)=pixels.dimensions();
                    for px in pixels.chunks_exact_mut(4){px.swap(0,2);}
                    if let Some(frame)=Frame::guest(&pixels,w as usize,h as usize){
                        let mut media=session.0.lock().unwrap();
                        if media.receiving(id){media.frame=Some(Arc::new(frame));media.phase=Phase::OnAir;}
                    }
                }
            }
        }
        let _=child.wait();
        let mut slot=BROWSER.lock().unwrap();
        if slot.as_ref().is_some_and(|b|b.pid==pid){slot.take();unsafe{nr_monkey_state(&session,0,0)};}
    });
    Ok(())
}
pub(crate) fn open_discord(session:&Arc<Session>)->anyhow::Result<()>{
    open(session,false)?;
    command(Arc::as_ptr(session) as usize,json!({"openDiscord":true}));
    Ok(())
}
static MONITOR:std::sync::atomic::AtomicBool=std::sync::atomic::AtomicBool::new(true);
pub unsafe fn nr_chromium_guest_monitor_enabled()->bool{MONITOR.load(std::sync::atomic::Ordering::Relaxed)}
pub unsafe fn nr_chromium_set_guest_monitor(enabled:bool){
    MONITOR.store(enabled,std::sync::atomic::Ordering::Relaxed);
    if let Some(b)=BROWSER.lock().unwrap().as_mut(){send(b,json!({"discordMonitor":enabled}));}
}
pub(super) unsafe fn nr_monkey_remembered()->bool{crate::workspace_root().join("studio-browser/monkey-used").exists()}
pub(super) unsafe fn nr_browser_visible(ctx:*const c_void)->bool{BROWSER.lock().unwrap().as_ref().is_some_and(|b|b.owner==ctx as usize && b.visible)}
pub unsafe fn nr_browser_collapse(){if let Some(b)=BROWSER.lock().unwrap().as_mut(){send(b,json!({"hide":true}));}}
pub(super) unsafe fn nr_browser_end(ctx:*const c_void){command(ctx as usize,json!({"end":true}));}
pub(super) unsafe fn nr_monkey_close(ctx:*const c_void){command(ctx as usize,json!({"closeMonkey":true}));}
pub(super) unsafe fn nr_monkey_action(ctx:*const c_void,action:i32,id:u32){command(ctx as usize,json!({"action":action,"id":id}));}

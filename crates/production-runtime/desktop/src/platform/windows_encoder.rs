use super::{Frame,Shared};
use crate::recording::NativeSpan;
use anyhow::{ensure,Context,Result};
use std::{io::{Read,Write},process::{Command,Stdio},sync::{Arc,Weak,mpsc::{self,SyncSender}},thread};
use std::os::windows::process::CommandExt;

#[derive(Copy,Clone)]
pub(super) enum Destination { Take, Clips, Stream }
pub(super) struct Track {
    pub source:usize, pub width:u32, pub height:u32, pub audio:bool
}
struct Block { pcm:Arc<[f32]>, frame:Option<Arc<Frame>> }
pub(crate) struct Encoder {
    dest:Destination, id:u64,
    inputs:Vec<(usize,SyncSender<Block>)>,
    workers:Vec<thread::JoinHandle<()>>,
}
fn emit(shared:&Shared,dest:Destination,id:u64,track:u32,kind:u32,bytes:&[u8],spans:[NativeSpan;2],count:usize)->bool {
    match dest {
        Destination::Take=>shared.recorder.event(id,track,kind,bytes,spans,count),
        Destination::Clips=>shared.clips.event(id,track,kind,bytes,&spans[..count]),
        Destination::Stream=>{shared.broadcast.segment(id,track as usize,kind,bytes,&spans[..count]);true}
    }
}
fn read_events(mut pipe:impl Read,shared:Weak<Shared>,dest:Destination,id:u64,track:u32, returned:&mpsc::Sender<usize>, initialized:mpsc::Sender<()>)->Result<()> {
    loop {
        let mut header=[0;6];pipe.read_exact(&mut header)?;
        let kind=header[0] as u32;
        let len=u32::from_le_bytes(header[1..5].try_into()?) as usize;
        let count=header[5] as usize;
        if kind==4 && count==0 && len<3 { let _=returned.send(len); continue; }
        ensure!(len<=producer_native_media::recording::MAX_SEGMENT_BYTES && count<=2 && kind<=2,"Invalid encoder result");
        let mut spans=[NativeSpan::default();2];
        for s in &mut spans[..count] {
            let mut b=[0;28];pipe.read_exact(&mut b)?;
            *s=NativeSpan{start:i64::from_le_bytes(b[..8].try_into()?),duration:i64::from_le_bytes(b[8..16].try_into()?),rate:i32::from_le_bytes(b[16..20].try_into()?),duration_rate:i32::from_le_bytes(b[20..24].try_into()?),media:u32::from_le_bytes(b[24..].try_into()?)};
        }
        let mut bytes=vec![0;len];pipe.read_exact(&mut bytes)?;
        let shared=shared.upgrade().context("Studio closed")?;
        ensure!(emit(&shared,dest,id,track,kind,&bytes,spans,count),"Studio rejected encoded output");
        if kind==0 {initialized.send(()).context("Encoder start cancelled")?;}
        if kind==2{return Ok(())}
    }
}
fn packet(pipe:&mut impl Write,tag:u8,pts:i64,w:u32,h:u32,data:&[u8])->Result<()> {
    pipe.write_all(&[tag])?;pipe.write_all(&pts.to_le_bytes())?;
    for v in [w,h,u32::try_from(data.len())?] {pipe.write_all(&v.to_le_bytes())?}
    pipe.write_all(data)?;Ok(())
}
impl Encoder {
    pub(super) fn start(shared:&Arc<Shared>,dest:Destination,id:u64,tracks:Vec<Track>)->Result<Self>{
        let exe=std::env::current_exe()?.with_file_name("rtc").join("producer-rtc.exe");
        let mut enc=Self{dest,id,inputs:vec![],workers:vec![]};
        let (initialized, ready_tracks) = mpsc::channel();
        let track_count = tracks.len();
        for (index,track) in tracks.into_iter().enumerate(){
            let slot_bytes=track.width as usize*track.height as usize*4;
            let file=tempfile::NamedTempFile::new()?;
            file.as_file().set_len((slot_bytes.max(1)*3) as u64)?;
            // Each slot has one writer; the child acknowledges it after copying the frame.
            let mut mapping=unsafe { memmap2::MmapMut::map_mut(file.as_file())? };
            let (returned,available)=mpsc::channel();
            for slot in 0..3 {returned.send(slot)?;}
            let mut child=Command::new(&exe).env("PRODUCER_FRAME_MAP",file.path()).args(["--encode",&track.width.to_string(),&track.height.to_string(),&u8::from(track.audio).to_string()]).creation_flags(0x08000000).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().context("Open Studio encoder")?;
            let mut input=std::io::BufWriter::new(child.stdin.take().unwrap());let mut output=child.stdout.take().unwrap();

            let owner=Arc::downgrade(shared);let monitor=owner.clone();
            let track_ready = initialized.clone();
            enc.workers.push(thread::spawn(move||{
                let result=(||->Result<()>{
                    let mut ready=[0;5];
                    output.read_exact(&mut ready).context("Initialize Studio encoder")?;
                    ensure!(&ready==b"READY","Invalid encoder startup");
                    read_events(output,owner,dest,id,index as u32,&returned,track_ready)
                })();
                if let Err(e)=result{
                    if let Some(s)=monitor.upgrade(){emit(&s,dest,id,index as u32,3,e.to_string().as_bytes(),Default::default(),0);}
                }
            }));
            let(tx,rx)=mpsc::sync_channel::<Block>(128);
            enc.inputs.push((track.source,tx));
            enc.workers.push(thread::spawn(move||{
                let _file=file;
                let mut samples=0i64;let mut video=0;
                let mut previous_frame:Option<Arc<Frame>>=None;
                for block in rx {
                    if track.width>0 && video*1600<=samples {
                        let result=if let Some(frame)=block.frame {if previous_frame.as_ref().is_some_and(|last|Arc::ptr_eq(last,&frame)) {
                                packet(&mut input,b'R',video,0,0,&[])
                            }else if frame.bgra.len()<=slot_bytes {
                                let Ok(slot)=available.recv_timeout(std::time::Duration::from_secs(5)) else { break };
                                let start=slot*slot_bytes;
                                mapping[start..start+frame.bgra.len()].copy_from_slice(&frame.bgra);
                                previous_frame=Some(frame.clone());
                                packet(&mut input,b'M',video,frame.width as u32,frame.height as u32,&[slot as u8])
                            }else{previous_frame=Some(frame.clone());packet(&mut input,b'V',video,frame.width as u32,frame.height as u32,&frame.bgra)}}
                            else {previous_frame=None;packet(&mut input,b'V',video,2,2,&[0;16])};
                        if result.is_err(){break}video+=1;
                    }
                    if track.audio && packet(&mut input,b'A',samples,0,0,bytemuck::cast_slice(&block.pcm)).is_err(){break}
                    if input.flush().is_err(){break}
                    samples+=(block.pcm.len()/2) as i64;
                }
                drop(input);let _=child.wait();
            }));
        }
        // Startup runs on the control lane. Admit all tracks together only once
        // their codec and muxer have delivered an init segment. Python launch and
        // NVENC initialization can exceed the entire real-time PCM queue.
        drop(initialized);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
        for _ in 0..track_count {
            ready_tracks.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
                .context("Windows encoder did not initialize all tracks")?;
        }
        Ok(enc)
    }
    pub fn audio(&self,shared:&Shared,mixed:Arc<[f32]>,original:Arc<[f32]>)->Result<()> {
        for (source,tx) in &self.inputs {
            let pcm=if *source==5 {original.clone()}else{mixed.clone()};
            let frame=if *source<5 {shared.frame(*source)}else{None};
            if let Err(error)=tx.try_send(Block{pcm,frame}){
                let reason=match error {mpsc::TrySendError::Full(_)=>"Program encoder input queue full",mpsc::TrySendError::Disconnected(_)=>"Program encoder worker exited"};
                emit(shared,self.dest,self.id,0,3,reason.as_bytes(),Default::default(),0);
                anyhow::bail!(reason);
            }
        }Ok(())
    }
}
impl Drop for Encoder {fn drop(&mut self){self.inputs.clear();for worker in self.workers.drain(..){let _=worker.join();}}}

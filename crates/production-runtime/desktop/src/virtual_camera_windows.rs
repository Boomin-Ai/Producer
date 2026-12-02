use crate::engine::Handle;
use anyhow::{Context, Result, ensure};
use std::{io::{BufRead, BufReader, Write}, os::windows::process::CommandExt,
    process::{Command, Stdio}, sync::{Arc,Mutex,mpsc,atomic::Ordering}, thread, time::Duration};

#[derive(Default)]
pub struct Camera {
    worker: Option<(mpsc::Sender<()>, thread::JoinHandle<()>)>,
    status: Arc<Mutex<String>>,
}
impl Camera {
    pub fn active(&self)->bool { self.worker.as_ref().is_some_and(|(_,worker)|!worker.is_finished()) }
    pub fn status(&self)->String { self.status.lock().unwrap().clone() }
    pub fn stop(&mut self) {
        if let Some((stop,worker))=self.worker.take(){let _=stop.send(());let _=worker.join();}
    }
    pub fn start(&mut self, studio:Arc<Handle>, portrait:bool) {
        self.start_output(studio, if portrait {4} else {3});
    }
    pub fn start_camera(&mut self, studio:Arc<Handle>) {
        self.start_output(studio, 0);
    }
    fn start_output(&mut self, studio:Arc<Handle>, output:usize) {
        self.stop();
        let (stop,rx)=mpsc::channel();
        let status=self.status.clone();
        *status.lock().unwrap()="Starting virtual camera…".into();
        let worker=thread::spawn(move||{
            let result=publish(&studio,output,&rx,&status);
            *status.lock().unwrap()=match result {Ok(())=>"Virtual camera stopped".into(),Err(e)=>e.to_string()};
        });
        self.worker=Some((stop,worker));
    }
}
impl Drop for Camera { fn drop(&mut self){self.stop()} }

fn publish(studio:&Handle,output:usize,stop:&mpsc::Receiver<()>,status:&Mutex<String>)->Result<()> {
    let (width,height,label)=match output {
        0 => ("1280","720","Sending Studio camera only"),
        4 => ("1080","1920","Sending portrait program"),
        _ => ("1920","1080","Sending landscape program"),
    };
    let helper=std::env::current_exe()?.with_file_name("rtc").join("producer-rtc.exe");
    let mut child=Command::new(helper).args(["--virtual-camera",width,height])
        .creation_flags(0x08000000).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()
        .context("Start Producer Virtual Camera helper")?;
    let mut input=child.stdin.take().context("Open virtual camera input")?;
    let result=(||{
        let mut line=String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut line)?;
        ensure!(line.trim()=="READY","Virtual camera unavailable. Close other virtual camera outputs and retry.");
        *status.lock().unwrap()="Waiting for program video…".into();
        let mut sending=false;
        while !studio.closed.load(Ordering::Acquire) &&
            matches!(stop.recv_timeout(Duration::from_millis(33)),Err(mpsc::RecvTimeoutError::Timeout)) {
            let media=studio.media.lock().unwrap().clone();
            let Some(frame)=media.and_then(|m|m.frame(output)) else {continue};
            let mut header=[0;8];
            header[..4].copy_from_slice(&(frame.width as u32).to_le_bytes());
            header[4..].copy_from_slice(&(frame.height as u32).to_le_bytes());
            input.write_all(&header)?;
            input.write_all(&frame.bgra)?;
            if !sending {
                *status.lock().unwrap()=label.into();
                sending=true;
            }
        }
        Ok(())
    })();
    drop(input);
    let _=child.wait();
    result
}

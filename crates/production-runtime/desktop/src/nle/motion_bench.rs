//! Dev-only transport probe. Invoked on detached fixtures without opening
//! a studio, taking a capture device, or committing anything to the timeline.
use super::*;
use anyhow::{ensure,Context,Result};
use std::io::Write;

unsafe extern "C" {
    fn producer_motion_has_gpu() -> i32;
}
pub(crate) fn run(root:&Path, warm:bool)->Result<()> {
    let mut log=std::fs::OpenOptions::new().create_new(true).write(true).open(root.join("timings.txt"))?;
    let interactive=std::env::var("PRODUCER_DEV_MOTION_BENCH").as_deref()==Ok("interactive");
    let names:&[&str]=if std::env::var("PRODUCER_DEV_MOTION_BENCH").as_deref()==Ok("timeline") {&["."]} else if interactive {&["cut0","cut1","cut2","cut3","cut4","cut5"]} else {&["binary","print","all"]};
    let pool=Arc::new(playback::direct::Pool::default());
    for name in names {
        let result=measure(&root.join(name),warm,&mut log,interactive,pool.clone());
        if let Err(e)=result{writeln!(log,"{name} error {e:#}")?;}
    }
    writeln!(log,"done")?;
    Ok(())
}
fn measure(dir:&Path,warm:bool, log:&mut std::fs::File,interactive:bool,pool:Arc<playback::direct::Pool>)->Result<()>{
    let (edit,paths,_)=storage::load_project(dir)?.context("choose a detached project")?;
    let frames=edit.duration();
    let fps=edit.fps;
    ensure!(frames>0 && frames<=u64::from(fps)*60);
    let (e,p)=(Arc::new(edit),Arc::new(paths));
    let mut player=playback::Player::default();
    player.cache_root=dir.join("Editorial/Cache");
    player.select_quality("1080p");
    let view=CanvasView::Both;
    let surfaces=[NativeSurface::new(), NativeSurface::new()];
    writeln!(log,"{} {} frames {} fps 1080p both",e.name,frames,fps)?;
    if warm {
        let prep=Instant::now();
        player.bench_hd(dir,(e.clone(),p.clone()),view)?;
        writeln!(log,"prepared_ms={} reused={}",prep.elapsed().as_millis(),player.bench_reused())?;
    }
    if interactive {
        player.direct=pool;
        let started=Instant::now();
        player.direct.warm(&e,&p);
        while !player.direct.ready(&e,&p){
            ensure!(started.elapsed()<Duration::from_secs(12),"index unavailable");
            thread::sleep(Duration::from_millis(10));
        }
        writeln!(log,"index_ms={}",started.elapsed().as_millis())?;
        for at in [frames/8,frames/2,frames*3/4]{
            let start=Instant::now();
            let frame=player.direct.render(&e,at,false,true).context("GPU mix failed")?;
            writeln!(log,"render at {at} {} us",start.elapsed().as_micros())?;
            std::fs::write(dir.join(format!("{at}.nv12")),frame.readback().context("Surface readback failed")?)?;
        }
    }
    for (label,start,delta) in [("jumps",1i64,47),("forward",120,1),("reverse",320,-1)] {
        let mut ms=Vec::new();
        for i in 0..if warm || interactive {30}else{10} {
            let at=(start+i*delta).rem_euclid(frames as i64) as u64;
            let before=surfaces.each_ref().map(|s|s.latest().map(|f|f.id));
            let now=Instant::now();
            player.skim(&e,at,view,&surfaces,&p);
            while surfaces.iter().enumerate().any(|(j,s)|s.latest().map(|f|f.id)==before[j]){
                ensure!(now.elapsed()<Duration::from_secs(10),"seek timeout {at}");
                thread::sleep(Duration::from_micros(400));
            }
            ms.push(now.elapsed().as_micros()/100);
        }
        ms.sort_unstable();
        writeln!(log,"{label} ms median {:.1} p95 {:.1} max {:.1}",ms[ms.len()/2] as f64/10.,ms[(ms.len()*95).div_ceil(100)-1] as f64/10.,ms[ms.len()-1] as f64/10.)?;
    }
    // Drive a bidirectional 60 Hz gesture without waiting for the decoder.
    // Check both views have accepted the final request before playback.
    if warm || interactive {
        let gesture = Instant::now();
        let mut on_time = 0;
        for i in 0..120u64 {
            let at = (if i < 60 { i } else { 120 - i }) * (frames-1) / 60;
            let old = surfaces.each_ref().map(|s|s.latest().map(|f|f.id));
            player.skim(&e,at,view,&surfaces,&p);
            let deadline = gesture + Duration::from_secs_f64((i+1) as f64/60.);
            thread::sleep(deadline.saturating_duration_since(Instant::now()));
            if surfaces.iter().enumerate().all(|(j,s)|s.latest().map(|f|f.id)!=old[j]) {
                on_time+=1;
            }
        }
        writeln!(log,"gesture 60Hz changed pairs {on_time}/120")?;
        let before = surfaces.each_ref().map(|s|s.latest().map(|f|f.id));
        let release = Instant::now();
        player.start(e.clone(),p.clone(),frames-1,false,view,surfaces.clone());
        while surfaces.iter().enumerate().any(|(j,s)|s.latest().map(|f|f.id)==before[j]){
            ensure!(release.elapsed()<Duration::from_secs(10),"release timeout");
            thread::sleep(Duration::from_micros(400));
        }
        writeln!(log,"release_ms={:.1}",release.elapsed().as_secs_f64()*1000.)?;
    }
    if interactive {
        writeln!(log,"indexed view hits={}", player.direct.hits.load(Ordering::Relaxed))?;
        return Ok(())
    }
    let requested=Instant::now();
    player.start(e,p,0,true,view,surfaces.clone());
    let mut start=None;
    let mut ended=false;
    let mut errors=vec![];
    let mut gap=Duration::ZERO;
    let mut last=None;
    let mut peak=0;
    while requested.elapsed()<Duration::from_secs(if warm {70}else{35}) {
        if let Some((pos,end,err))=player.poll(){
            if let Some(err)=err{errors.push(err);}
            if let Some(t)=pos.filter(|t|*t<frames){
                let elapsed=start.get_or_insert_with(Instant::now).elapsed();
                if let Some(prev)=last{gap=gap.max(elapsed.saturating_sub(prev));}
                last=Some(elapsed);
                peak=peak.max(elapsed.as_millis().abs_diff(u128::from(t)*1000/u128::from(fps)));
            }
            if end{ended=true;break}
        }
        thread::sleep(Duration::from_millis(1));
    }
    if let Some(t)=last {
        writeln!(log,"first_to_last_picture_ms={}",t.as_millis())?;
    }
    let stats=&player.stats;
    let read=|a:&AtomicU64|a.load(Ordering::Relaxed);
    writeln!(log,"metal={} audio_clock={} start_ms={} elapsed_ms={} shown={:?} skipped={} peak_lag_frames={} wall_drift_ms={} max_gap_ms={} ended={ended} errors={errors:?}",
        unsafe {producer_motion_has_gpu()},stats.audio_clock.load(Ordering::Relaxed),read(&stats.startup_ms),start.map_or(0,|t|t.elapsed().as_millis()),stats.view_frames.each_ref().map(read),read(&stats.skipped),read(&stats.late_frames),peak,gap.as_millis())?;
    writeln!(log,"audio reanchors={} hardware={}",player.bench_reanchors(),player.bench_hardware())?;
    player.stop();
    Ok(())
}

// Drive Session through its normal commands in the real editor, without
// building a live engine or giving the fixture a save/transcription queue.
impl Session {
    pub(crate) fn bench_load(&mut self,root:&Path)->Result<()> {
        let (edit,paths,meta)=storage::load_project(root)?.context("private fixture")?;
        self.root=root.to_owned();
        self.edit=Arc::new(edit);
        self.sizes=paths.iter().filter_map(|(id,p)|Some((id.clone(),p.metadata().ok()?.len()))).collect();
        self.paths=Arc::new(paths);
        self.set_project(meta);
        self.player.cache_root=root.join("Editorial/Cache");
        self.view=CanvasView::Both;
        self.visible=true;
        self.timeline=true;
        self.set_preview_quality("1080p");
        self.refresh();
        Ok(())
    }
    pub(crate) fn bench_primed(&self)->bool{self.player.direct.ready(&self.edit,&self.paths)}
    pub(crate) fn bench_log(&self)->String{
        let stats=&self.player.stats;
        let read=|a:&AtomicU64|a.load(Ordering::Relaxed);
        format!("{} frame={}/{} views={:?} skipped={} clock={} late={} hits={} {:?}",
            self.edit.name,self.position,self.edit.duration(),stats.view_frames.each_ref().map(read),
            read(&stats.skipped),stats.audio_clock.load(Ordering::Relaxed),read(&stats.late_frames),read(&self.player.direct.hits),self.monitor_metrics())
    }
    pub(crate) fn bench_delivery(&self) -> String {
        let stats=&self.player.stats;
        let delivered=self.surfaces.each_ref().map(|s|(s.latest().map(|f|f.size),s.last_error()));
        format!("delivery native={} packed={} surfaces={delivered:?} scheduled={} {}\npacing-us {}",
            stats.direct_surfaces.swap(0,Ordering::Relaxed),stats.packed_surfaces.swap(0,Ordering::Relaxed),super::gpu_mix::SCHEDULED.swap(0,Ordering::Relaxed),super::gpu_mix::timing_report(),stats.telemetry.pacing_report())
    }
    pub(crate) fn bench_grade(&mut self,i:u64){
        let Some(c)=self.edit.clips.iter().filter(|c|self.edit.visible(c)&&c.start<=self.position&&self.position<c.end()).max_by_key(|c|c.lane) else{return};
        self.selected=Some(c.id.clone());
        let mut grade=c.grade.clone();
        grade.exposure=(i as f64*0.1).sin()*0.6;
        let id=c.id.clone();
        let op=match (i/15)%3 {
            0=>Op::Grade{id,value:grade},
            1=>{
                let mut transform=c.transform.clone();
                transform.scale=1.0+0.18*(i as f64*0.1).sin();
                Op::Transform{id,value:transform}
            }
            _=>{
                let x=0.08*(1.+(i as f64*0.1).sin());
                let value=producer_production_contract::editorial::Crop{x,y:x,w:1.-2.*x,h:1.-2.*x};
                Op::Crop{id,value,portrait:false}
            }
        };
        self.preview(Some(op));
    }
}

impl Session {
    pub(crate) fn bench_prime(&self){self.player.direct.warm(&self.edit,&self.paths);}

}

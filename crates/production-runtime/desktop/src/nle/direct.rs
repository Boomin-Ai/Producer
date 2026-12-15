//! Private, interactive picture path. A small per-player working set holds
//! independently decodable source samples, never a baked edit. A clip trim,
//! grade, title or timeline switch can reuse the exact same source frame.
use super::*;
use std::sync::{OnceLock,atomic::AtomicBool};
#[path="source_windows.rs"]
mod windows;
use producer_production_contract::editorial::Title;

#[path = "predict.rs"]
mod predict;

type Layer=(Arc<Vec<u8>>,usize,usize,f32);
type SceneKey=(Title,u32,u64,usize,usize,Vec<u64>);
struct Scene { key:SceneKey, layers:Vec<Layer> }
#[derive(Default)]
pub(in crate::nle) struct Pool {
    pub(in crate::nle) output_busy:Arc<std::sync::atomic::AtomicBool>,
    predictor: Mutex<predict::Predictor>,
    sources:Mutex<VecDeque<Arc<Source>>>,
    scenes:Mutex<VecDeque<Scene>>,
    #[cfg(target_os="macos")]
    scheduled:Mutex<VecDeque<(SceneKey,Arc<gpu_mix::Motion>)>>,
    seen:Mutex<Option<(std::sync::Weak<Edit>,std::sync::Weak<Paths>,Instant,u64)>>,
    next_check: Mutex<Option<Instant>>,
    serial:AtomicU64,
    indexing:AtomicBool,
    pictures:Mutex<VecDeque<Picture>>,
    warming:std::sync::atomic::AtomicBool,
    idle:Mutex<Option<(u64,u64,CanvasView)>>,
    pub(in crate::nle) reused:AtomicU64,
    pub(in crate::nle) hits:AtomicU64,
}
// Compare actual contributors at one output instant. Edits outside this
// interval and changes confined to the audio mix do not invalidate video.
#[derive(PartialEq)]
pub(super) struct PictureKey {
    fps:u32,
    at:u64,
    portrait:bool,
    full:bool,
    titles:Vec<Title>,
    clips:Vec<producer_production_contract::editorial::Clip>,
    samples:Vec<u64>,
}
struct Picture { key:PictureKey, bytes:super::Mixed }

// Only a previously completed frame can bypass the resolver. Never hold
// the picture cache lock while a Metal command is in flight.
pub(super) enum Draw {
    Cached(super::Mixed),
    #[cfg(target_os="macos")]
    Fresh(PictureKey, gpu_mix::Submission),
}
impl PictureKey {
    fn new(e:&Edit,at:u64,portrait:bool,full:bool,covered:bool)->Self{
        let titles=e.titles.iter().filter(|t| t.start<=at && at<t.end() && (!covered || t.kind!="adjustment")).cloned().collect();
        let mut clips=e.clips.iter().filter(|c| !covered && e.visible(c) && c.picture_start()<=at && at<c.end()+render::tail(e,c)).cloned().collect::<Vec<_>>();
        clips.sort_by_key(|c|(c.lane,c.start));
        for c in &mut clips {
            c.muted=false;c.gain_db=0.;c.fade_in=0;c.fade_out=0;c.transform.pan=0.;
            c.transform.keys.retain(|k|k.property!="gainDb");
            if let Some(t)=&mut c.transition {t.audio_crossfade=false;}
        }
        Self{fps:e.fps,at,portrait,full,titles,clips,samples:vec![]}
    }
}
struct Source {
    stamp:u64,
    id:String,
    hash:String,
    path:PathBuf,
    modified:std::time::SystemTime,
    size:u64,
    fps:u32,
    count:u64,
    first:u64,
    end:u64,
    opened:AtomicBool,
    cancel:AtomicBool,
    dims:(usize,usize),
    decoder:OnceLock<Option<intra::Decoder>>,
    original:intra::Decoder,
    disk_wait:OnceLock<Instant>,
    recent:Mutex<VecDeque<(u64,Arc<Vec<u8>>)>>,
}
impl Source {
    fn len(&self)->u64{self.end-self.first}
    fn contains(&self,at:u64)->bool{(self.first..self.end).contains(&at.min(self.count-1))}
    fn indexed(&self)->bool{
        self.decoder.get().is_some_and(|d|d.as_ref().is_some_and(|d|d.available()))
    }
    fn matches(&self,e:&Edit,id:&str)->bool{
        self.id==id && self.fps==e.fps && e.assets.get(id).is_some_and(|a|a.hash==self.hash && a.frames==self.count)
    }
    fn valid(&self)->bool{
        self.path.symlink_metadata().is_ok_and(|m|m.is_file() && m.len()==self.size && m.modified().ok()==Some(self.modified))
    }
    fn index(&self,stop:&dyn Fn()->bool)->Option<intra::Decoder>{
        // Fixed-rate H.264 can be indexed in RAM without a disk round trip.
        // Never reserve an encoder for this while recording or broadcasting.
        #[cfg(target_os="macos")]
        if !stop() && self.valid() {
            if let Some(d)=intra::Decoder::index(&self.path,self.dims,self.first,self.len(),self.fps,stop) {
                return self.valid().then_some(d);
            }
        }
        if stop() {return None}
        let tmp=tempfile::tempdir().ok()?;
        // Only one index can be written at once. The temporary file is
        // capped at 130 MB and unlinked as soon as the decoder opens it.
        // Leave 1 GiB plus headroom for the file and its final mux tables.
        if analysis::proxy_cache::free(tmp.path())? < 1200*1024*1024 {
            // A low storage warning during startup should not leave this
            // source stuck on the fallback decoder until the app restarts.
            let _ = self.disk_wait.set(Instant::now());
            return None
        }
        let file=tmp.path().join("samples.mp4");
        let (w,h)=self.dims;
        // Normalize once at the document rate. Fast all-intra samples stay
        // alive in AVFoundation after the private staging file is unlinked.
        // Seek to an integral second with preroll, so the fps grid stays
        // phase aligned to the source, including 24000/1001 camera files.
        let seek=(self.first/u64::from(self.fps)).saturating_sub(1);
        let skip=self.first-seek*u64::from(self.fps);
        let vf=format!("fps={},tpad=stop_mode=clone:stop=3,trim=start_frame={skip},setpts=PTS-STARTPTS,scale={w}:{h}:flags=fast_bilinear:out_range=tv,format=yuv420p",self.fps);
        // The bundled VideoToolbox encoder rejects some valid DTS sequences.
        // Use software only for this one-time index, preserving hardware
        // decoder and encoder headroom for the active monitor and program.
        let mut cmd=std::process::Command::new(ffmpeg());
        cmd
            .args(["-nostdin","-loglevel","error","-threads","3","-filter_threads","3","-ss",&seek.to_string(),"-i"])
            .arg(&self.path)
            .args(["-map","0:v:0","-an","-vf",&vf,"-frames:v",&self.len().to_string(),
                "-c:v","libx264","-preset","ultrafast","-crf","17","-threads","4","-g","1","-bf","0","-fs","130M"])
            .arg(&file).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let status=super::decoder::status(&mut cmd,&||!stop(),Duration::from_secs(60)).ok()?;
        if !status.success() || !self.valid(){return None}
        let d=intra::Decoder::default();
        d.source(&file,self.dims,self.len(),self.fps).then_some(d)
    }
    fn picture(&self,at:u64)->Option<Arc<Vec<u8>>> {
        self.read_cached(at, false)
    }
    fn read_cached(&self,at:u64,speculative:bool)->Option<Arc<Vec<u8>>> {
        if !self.contains(at){return None}
        let at=at.min(self.count-1);
        // A speculative jump must never make a long-GOP reader seek away
        // from the requested picture. Only predict on indexed media.
        if speculative && !self.indexed() {return None}
        let mut cache=if speculative { self.recent.try_lock().ok()? } else { self.recent.lock().ok()? };
        if let Some((_,bytes))=cache.iter().find(|(n,_)|*n==at){return Some(bytes.clone())}
        let n=self.dims.0*self.dims.1;
        // Recycle only a retired source allocation. Unwrapping invalidates
        // old weak upload stamps. In-flight draws still own their pixels.
        let retired=if cache.len()>=3 {cache.pop_front()} else {None};
        let mut data=retired.and_then(|(_,v)|Arc::try_unwrap(v).ok())
            .filter(|v|v.len()==n+n/2).unwrap_or_else(||vec![0;n+n/2]);
        let (y,uv)=data.split_at_mut(n);
        // Recheck after acquiring the cache lock. The indexed decoder may
        // have replaced the temporary original reader during the wait.
        let indexed=||self.decoder.get().and_then(Option::as_ref);
        let success=if let Some(d)=indexed() {
            d.read(at-self.first,y,uv)
        } else {
            self.original.read(at,y,uv) || indexed().is_some_and(|d|d.read(at-self.first,y,uv))
        };
        if !success {return None}
        let data=Arc::new(data);
        cache.push_back((at,data.clone()));
        Some(data)
    }
}
impl Pool {
    pub(in crate::nle) fn warm(self:&Arc<Self>, e:&Arc<Edit>, paths:&Arc<Paths>) {
        self.warm_at(e,paths,0);
    }

    pub(in crate::nle) fn warm_at(self:&Arc<Self>,e:&Arc<Edit>,paths:&Arc<Paths>,position:u64) {
        if !cfg!(target_os="macos") || e.fps==0 {return}
        let mut last=self.seen.lock().unwrap();
        let a=Arc::downgrade(e);
        let b=Arc::downgrade(paths);
        if last.as_ref().is_some_and(|(ed,p,t,at)|ed.ptr_eq(&a)&&p.ptr_eq(&b)
            && t.elapsed()<Duration::from_secs(2)
            && (at.abs_diff(position)<u64::from(e.fps)*3 || t.elapsed()<Duration::from_millis(150))) {return}
        *last=Some((a,b,Instant::now(),position));
        drop(last);
        #[cfg(target_os="macos")]
        if !self.output_busy.load(Ordering::Acquire) && e.titles.iter().any(|t|t.style.motion.is_some()) {
            compositor::warm_world();
        }
        self.index_sources(e,paths,windows::plan(e,position).windows,false);
    }

    pub(in crate::nle) fn warm_neighbor(self:&Arc<Self>, e:&Edit, paths:&Paths, neighbor:&Edit) {
        if !cfg!(target_os="macos") || e.fps==0 || neighbor.fps!=e.fps
            || self.output_busy.load(Ordering::Acquire) || scheduler::pressure()!=0 {return}
        let Ok(mut last)=self.next_check.try_lock() else{return};
        if last.is_some_and(|at|at.elapsed()<Duration::from_secs(2)){return}
        *last=Some(Instant::now());
        drop(last);
        if self.ready(e,paths) {
            self.index_sources(e,paths,windows::plan(neighbor,0).windows,true);
        }
    }

    fn index_sources(self:&Arc<Self>,e:&Edit,paths:&Paths,requests:Vec<windows::Window<'_>>,spare:bool) {
        let mut sources=self.sources.lock().unwrap();
        if spare && sources.iter().any(|s|s.decoder.get().is_none()) {return}
        let mut next=VecDeque::new();
        let mut remaining=windows::MAX_FRAMES;
        if spare {
            remaining=remaining.saturating_sub(sources.iter().map(|s|s.len()).sum());
            if sources.len()>=windows::MAX_WINDOWS {return}
        }
        for w in requests {
            let id=w.id;
            let (Some(asset),Some(path))=(e.assets.get(id),paths.get(id)) else{continue};
            if !path.is_absolute() || w.end>asset.frames || w.len()>remaining ||
                asset.width<2 || asset.height<2 || asset.hash.is_empty(){continue}
            if let Some(i)=sources.iter().position(|s|s.matches(e,id) && s.path==*path && s.first<=w.first && w.end<=s.end
                && s.len()<=remaining) {
                if spare {continue}
                let old=sources.remove(i).unwrap();
                let retry=old.disk_wait.get().is_some_and(|t|t.elapsed()>=Duration::from_secs(10));
                if !retry && old.valid() && (old.decoder.get().is_none() || old.indexed() || old.original.available() || old.disk_wait.get().is_some()){
                    remaining-=old.len();
                    next.push_back(old);
                    continue;
                }
                old.cancel.store(true,Ordering::Release);
            }
            let Ok(m)=path.symlink_metadata() else{continue};
            if !m.is_file(){continue}
            let Ok(modified)=m.modified() else {continue};
            let scale=(1920./f64::from(asset.width.max(asset.height))).min(1.);
            let dim=|v| ((f64::from(v)*scale*0.5).round() as usize).max(1)*2;
            next.push_back(Arc::new(Source{stamp:self.serial.fetch_add(1,Ordering::Relaxed),
                id:id.to_string(), hash:asset.hash.clone(),path:path.clone(),fps:e.fps,
                first:w.first,end:w.end,count:asset.frames,modified,size:m.len(),dims:(dim(asset.width),dim(asset.height)),
                decoder:OnceLock::new(),original:Default::default(),opened:Default::default(),cancel:Default::default(),
                disk_wait:OnceLock::new(),recent:Default::default()}));
            remaining-=w.len();
            if spare {break}
        }
        if spare {
            sources.append(&mut next);
        } else {
            // Reuse completed slices on reverse scrubs and tab changes only
            // when they fit after all foreground requests. Never pin stale work.
            for old in sources.drain(..) {
                if next.len()<windows::MAX_WINDOWS && old.len()<=remaining && old.indexed()
                    && paths.get(&old.id)==Some(&old.path) && old.matches(e,&old.id)
                    && !next.iter().any(|s|s.id==old.id && s.first<old.end && old.first<s.end) {
                    remaining-=old.len();
                    next.push_back(old);
                } else {
                    old.cancel.store(true,Ordering::Release);
                }
            }
            *sources=next;
        }
        if sources.iter().all(|s|s.decoder.get().is_some()) ||
            self.indexing.swap(true,Ordering::AcqRel) {return}
        let weak=Arc::downgrade(self);
        let busy=self.output_busy.clone();
        drop(sources);
        // One worker per player. Release the pool before every blocking call
        // so a closed edit cancels the in-flight native or portable index.
        thread::spawn(move||{
            static INDEX:Mutex<()>=Mutex::new(());
            #[cfg(target_os="macos")]
            let gpu={
                static GPU:OnceLock<bool>=OnceLock::new();
                *GPU.get_or_init(||{
                    let _=crate::render_graph::composition::prepare_live();
                    gpu_mix::warm()
                })
            };
            #[cfg(not(target_os="macos"))]
            let gpu=false;
            loop {
                let (src,open)={
                    let Some(pool)=weak.upgrade() else{return};
                    let sources=pool.sources.lock().unwrap();
                    let open=sources.iter().find(|s|!s.opened.load(Ordering::Relaxed));
                    let Some(src)=open.or_else(||sources.iter().find(|s|s.decoder.get().is_none())) else{
                        pool.indexing.store(false,Ordering::Release);
                        return
                    };
                    (src.clone(),open.is_some())
                };
                if open {
                    src.opened.store(true,Ordering::Relaxed);
                    if gpu && src.valid() {src.original.open_original(&src.path,src.dims,src.fps);}
                    continue
                }
                let _guard=INDEX.lock().unwrap();
                let stop=|| src.cancel.load(Ordering::Acquire) || weak.strong_count()==0 || busy.load(Ordering::Acquire);
                let d=if gpu && !stop(){src.index(&stop)} else {None};
                let loaded=d.is_some();
                if !loaded {let _=src.disk_wait.set(Instant::now());}
                let _=src.decoder.set(d);
                if loaded {src.original.retire_original();}
            }
        });
    }
    pub(super) fn pending(&self)->bool{
        self.sources.lock().unwrap().iter().any(|s|s.decoder.get().is_none())
    }
    pub(super) fn prefetch(self:&Arc<Self>,edit:Arc<Edit>,position:u64,view:CanvasView,token:Arc<AtomicU64>,full:bool){
        let generation=token.load(Ordering::Acquire);
        let mut idle=self.idle.lock().unwrap();
        let key=(generation,position,view);
        if *idle==Some(key) || self.warming.swap(true,Ordering::AcqRel){return}
        *idle=Some(key);
        let weak=Arc::downgrade(self);
        thread::spawn(move||{
            let active=||token.load(Ordering::Acquire)==generation && weak.strong_count()>1;
            let Some(pool)=weak.upgrade() else {return};
            // Wait out short pauses during a drag. Every new transport or
            // edit generation preempts background work at the next view.
            thread::sleep(Duration::from_millis(300));
            'outer:for delta in 1..=14 {
                for frame in [position.checked_add(delta),position.checked_sub(delta).filter(|_|delta<=4)].into_iter().flatten() {
                    if frame>=edit.duration(){continue}
                    for i in 0..2 {
                        if !active() || pool.output_busy.load(Ordering::Acquire)
                            || scheduler::pressure()!=0 {break 'outer}
                        if enabled(view,i) && pool.render(&edit,frame,i==1,full).is_none(){break 'outer}
                    }
                }
            }
            pool.warming.store(false,Ordering::Release);
        });
    }
    fn get(&self,e:&Edit,id:&str,at:u64)->Option<Arc<Source>>{
        let list=self.sources.lock().ok()?;
        list.iter().find(|s|s.matches(e,id)&&s.contains(at)&&(s.indexed() || s.original.available())).cloned()
    }
    // A cold future clip must not force a whole-sequence FFmpeg graph for
    // the current frame. Later misses have the existing single-frame fallback.
    pub(super) fn playable(&self,e:&Edit,paths:&Paths,at:u64)->bool{
        if !cfg!(target_os="macos") || e.duration()==0 {return false}
        let online=|id:&str,frame|self.get(e,id,frame).is_some_and(|s|paths.get(id)==Some(&s.path));
        e.clips.iter().filter(|c|e.visible(c) && c.picture_start()<=at && at<c.end()+render::tail(e,c))
            .all(|c|online(&c.asset,c.picture_source(at))) &&
        e.titles.iter().filter(|t| t.start<=at && at<t.end()).all(|t|t.style.motion.as_ref()
            .is_none_or(|m|m.inputs.iter().all(|id|online(id,(at-t.start).saturating_add_signed(m.offset)))))
    }
    pub(in crate::nle) fn ready(&self,e:&Edit,paths:&Paths)->bool{
        if !cfg!(target_os="macos") || e.duration()==0 {return false}
        let plan=windows::plan(e,0);
        plan.complete && plan.windows.iter().all(|w|self.get(e,w.id,w.first).is_some_and(|s|
            s.end>=w.end && s.indexed() && paths.get(w.id)==Some(&s.path)))
    }
    #[cfg(target_os="macos")]
    fn scheduled(&self,e:&Edit,t:&Title,at:u64,w:usize,h:usize)->Option<Arc<gpu_mix::Motion>>{
        let m=t.style.motion.as_ref()?;
        let local=at.checked_sub(t.start)?;
        let inputs=m.inputs.iter().map(|id|self.get(e,id,local.saturating_add_signed(m.offset))).collect::<Option<Vec<_>>>()?;
        let key=(t.clone(),e.fps,local,w,h,inputs.iter().map(|s|s.stamp).collect());
        if let Some((_,job))=self.scheduled.lock().ok()?.iter().find(|(k,_)|*k==key) {return Some(job.clone())}
        let mut frames=vec![];
        for input in inputs {
            let (iw,ih)=input.dims;
            let nv=input.picture(local.saturating_add_signed(m.offset))?;
            frames.push((nv,iw,ih));
        }
        let job=Arc::new(gpu_mix::Motion::sample(t,e.fps,local,w,h,frames)?);
        let mut cache=self.scheduled.lock().ok()?;
        cache.push_back((key,job.clone()));
        while cache.len()>4 {cache.pop_front();}
        Some(job)
    }
    #[cfg(target_os="macos")]
    fn graph(&self,e:&Edit,t:&Title,at:u64,w:usize,h:usize)->Option<Vec<Layer>>{
        let m=t.style.motion.as_ref()?;
        let local=at.checked_sub(t.start)?;
        let inputs=m.inputs.iter().map(|id|self.get(e,id,local.saturating_add_signed(m.offset))).collect::<Option<Vec<_>>>()?;
        let key=(t.clone(),e.fps,local,w,h,inputs.iter().map(|s|s.stamp).collect());
        if let Some(scene)=self.scenes.lock().ok()?.iter().find(|s|s.key==key) {return Some(scene.layers.clone())}
        let mut frames=vec![];
        for input in inputs {
            let (iw,ih)=input.dims;
            let nv=input.picture(local.saturating_add_signed(m.offset))?;
            frames.push((nv,iw,ih));
        }
        let layers=compositor::interactive(t,e.fps,local,w,h,&frames).ok()?;
        let mut cache=self.scenes.lock().ok()?;
        cache.push_back(Scene{key,layers:layers.clone()});
        while cache.iter().flat_map(|s|&s.layers).map(|l|l.0.len()).sum::<usize>()>48*1024*1024{cache.pop_front();}
        Some(layers)
    }
    pub(in crate::nle) fn render(&self,e:&Edit,at:u64,portrait:bool,full:bool)->Option<super::Mixed> {
        self.resolve(self.submit(e,at,portrait,full,false)?)
    }
    #[cfg(target_os="macos")]
    pub(super) fn submit(&self,e:&Edit,at:u64,portrait:bool,full:bool,defer:bool)->Option<Draw> {
        let (w,h)=render::size(portrait,full);
        // A full-opacity fill or sky covers the entire lower stack. World
        // inputs are sampled separately, never culled with covered video.
        let covered=e.titles.iter().filter(|t|compositor::composition(t)&&t.start<=at&&at<t.end()).any(|t|{
            crate::render_graph::composition::Frame::sample(t,e.fps,at-t.start,w as _,h as _).is_ok_and(|f|{
                f.layers[..f.count as usize].iter().any(|l|l[0]<=1. && l[3]>0. && l[5]>=1.)
            })
        });
        let mut key=PictureKey::new(e,at,portrait,full,covered);
        for c in &key.clips {
            key.samples.push(self.get(e,&c.asset,c.picture_source(at))?.stamp);
        }
        for t in &key.titles {
            if let Some(m)=t.style.motion.as_ref(){
                for id in &m.inputs {
                    key.samples.push(self.get(e,id,(at-t.start).saturating_add_signed(m.offset))?.stamp);
                }
            }
        }
        if let Some(p)=self.pictures.lock().ok()?.iter().rev().find(|p|p.key==key) {
            self.reused.fetch_add(1,Ordering::Relaxed);
            return Some(Draw::Cached(p.bytes.clone()))
        }
        let mut sources=Vec::new();
        for c in &key.clips {
            let s=self.get(e,&c.asset,c.picture_source(at))?;
            let bytes=s.picture(c.picture_source(at))?;
            sources.push((c,bytes,s.dims));
        }
        let text=fast_overlay::layers(e,at,portrait,full)?;
        let mut active=key.titles.iter().filter(|t|compositor::composition(t));
        let scheduled=match (active.next(),active.next()) {
            (Some(t),None)=>self.scheduled(e,t,at,w,h),
            _=>None,
        };
        let submission=if let Some(frame)=scheduled.as_ref().and_then(|job|{
            if defer {
                gpu_mix::submit(e,at,portrait,full,&sources,&[],&text,Some(job),true)
            } else {
                gpu_mix::mix_scheduled(e,at,portrait,full,&sources,&[],&text,Some(job)).map(gpu_mix::Submission::Ready)
            }
        }) {
            frame
        } else {
            let mut layers=vec![];
            for t in key.titles.iter().filter(|t|compositor::composition(t)) {
                layers.extend(self.graph(e,t,at,w,h)?);
            }
            if defer {
                gpu_mix::submit(e,at,portrait,full,&sources,&layers,&text,None,true)?
            } else {
                gpu_mix::Submission::Ready(gpu_mix::mix_owned(e,at,portrait,full,&sources,&layers,&text)?)
            }
        };
        Some(Draw::Fresh(key,submission))
    }
    #[cfg(target_os="macos")]
    pub(super) fn resolve(&self,draw:Draw)->Option<super::Mixed> {
        let (key, submission) = match draw {
            Draw::Cached(bytes) => return Some(bytes),
            Draw::Fresh(key, submission) => (key, submission),
        };
        let bytes = submission.finish()?;
        self.hits.fetch_add(1,Ordering::Relaxed);
        let mut cache=self.pictures.lock().ok()?;
        cache.push_back(Picture{key,bytes:bytes.clone()});
        // Two thirds of a second at 1080p dual view, including the frames immediately
        // behind the playhead. Bound retained metadata on compact canvases.
        // Retain less history under memory pressure. Do not reduce the
        // canvas, drop the audio queue or touch the encoder's surfaces.
        let limit = if scheduler::pressure() & 2 != 0 { 8 } else { 40 };
        while cache.len()>limit{cache.pop_front();}
        Some(bytes)
    }
    #[cfg(not(target_os="macos"))]
    pub(super) fn submit(&self,_:&Edit,_:u64,_:bool,_:bool,_:bool)->Option<Draw> {None}
    #[cfg(not(target_os="macos"))]
    pub(super) fn resolve(&self,draw:Draw)->Option<super::Mixed> {
        let Draw::Cached(bytes) = draw;
        Some(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use producer_production_contract::editorial::{Asset, Clip};

    fn sequence()->Edit {
        let mut e=Edit::default();
        e.assets.insert("m".into(),Asset{id:"m".into(),video:true,frames:300,..Default::default()});
        for i in 0..2 {
            e.clips.push(Clip{id:format!("shot{i}"),asset:"m".into(),start:i*100,lane:1,duration:100,..Default::default()});
        }
        e
    }
    #[test]
    fn only_changed_intervals_invalidate_the_picture() {
        let key=|e:&Edit,at|PictureKey::new(e,at,false,true,false);
        let a=sequence();
        let mut b=a.clone();
        b.clips[0].grade.exposure=0.2;
        assert!(key(&a,99)!=key(&b,99));
        assert!(key(&a,100)==key(&b,100));
        b.clips[1].muted=true;
        b.clips[1].gain_db=-3.;
        assert!(key(&a,100)==key(&b,100));
        b.clips[1].crop.w=0.8;
        assert!(key(&a,100)!=key(&b,100));
    }
    #[test]
    fn dimensions_and_coverage_are_independent() {
        let e=sequence();
        let key=PictureKey::new(&e,2,false,true,false);
        assert!(key!=PictureKey::new(&e,2,false,false,false));
        assert!(key!=PictureKey::new(&e,2,true,true,false));
        assert!(PictureKey::new(&e,2,false,true,true).clips.is_empty());
        assert_eq!(windows::plan(&e,0).windows.len(),1);
    }
}

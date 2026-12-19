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
    reader_opened:std::sync::Condvar,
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

#[derive(Debug, PartialEq, Eq)]
enum Readiness { Ready, Opening, Missing }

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
            c.transform.fade_in_curve=Default::default();
            c.transform.fade_out_curve=Default::default();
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
    still:bool,
    rgba:OnceLock<Arc<Vec<u8>>>,
    decoder:OnceLock<Option<intra::Decoder>>,
    original:intra::Decoder,
    disk_wait:OnceLock<Instant>,
    recent:Mutex<VecDeque<(u64,Arc<Vec<u8>>)>>,
}
fn source_version(path:&Path)->Option<(u64,std::time::SystemTime)> {
    let m=path.symlink_metadata().ok().filter(|m|m.is_file())?;
    Some((m.len(),m.modified().ok()?))
}
impl Source {
    fn len(&self)->u64{self.end-self.first}
    fn contains(&self,at:u64)->bool{self.still || (self.first..self.end).contains(&at.min(self.count-1))}
    fn indexed(&self)->bool{
        self.rgba.get().is_some() || self.decoder.get().is_some_and(|d|d.as_ref().is_some_and(|d|d.available()))
    }
    fn matches(&self,e:&Edit,id:&str)->bool{
        self.id==id && self.fps==e.fps && e.assets.get(id).is_some_and(|a|a.hash==self.hash && a.frames==self.count)
    }
    fn valid(&self)->bool{
        source_version(&self.path)==Some((self.size,self.modified))
    }
    // Decode once on the reader thread. Never send a transparent still
    // through the YUV video index, which would discard its alpha channel.
    fn load_still(&self)->Option<Arc<Vec<u8>>> {
        let (w,h)=self.dims;
        if w>8192 || h>8192 || w*h>6*1024*1024 || !self.valid() {return None}
        let format=match storage::still_codec(&self.path)? {
            "png"=>image::ImageFormat::Png,
            "mjpeg"=>image::ImageFormat::Jpeg,
            _=>return None,
        };
        let mut input=image::ImageReader::open(&self.path).ok()?;
        input.set_format(format);
        let mut limits=image::Limits::default();
        limits.max_image_width=Some(w as u32);
        limits.max_image_height=Some(h as u32);
        limits.max_alloc=Some(64*1024*1024);
        input.limits(limits);
        let img=input.decode().ok()?;
        if (img.width() as usize,img.height() as usize)!=(w,h) || !self.valid(){return None}
        Some(Arc::new(img.into_rgba8().into_raw()))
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
        if self.still { return self.rgba.get().cloned() }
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
        // A long original can occupy several windows. Check it once per
        // foreground plan, outside the mutex used by playback and seeks.
        // Do not retain metadata across plans (relinks and card changes).
        let mut versions=BTreeMap::new();
        if !spare {
            for path in requests.iter().filter_map(|w|paths.get(w.id)).filter(|p|p.is_absolute()) {
                versions.entry(path).or_insert_with(||source_version(path));
            }
        }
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
                if !retry && versions.get(path)==Some(&Some((old.size,old.modified))) &&
                    (old.decoder.get().is_none() || old.indexed() || old.original.available() || old.disk_wait.get().is_some()){
                    remaining-=old.len();
                    next.push_back(old);
                    continue;
                }
                old.cancel.store(true,Ordering::Release);
            }
            let Some((size,modified))=*versions.entry(path).or_insert_with(||source_version(path)) else {continue};
            let scale=(1920./f64::from(asset.width.max(asset.height))).min(1.);
            let dim=|v| ((f64::from(v)*scale*0.5).round() as usize).max(1)*2;
            let still=windows::still(&asset.name);
            let dims=if still {(asset.width as usize,asset.height as usize)}
                else {(dim(asset.width),dim(asset.height))};
            next.push_back(Arc::new(Source{stamp:self.serial.fetch_add(1,Ordering::Relaxed),
                id:id.to_string(), hash:asset.hash.clone(),path:path.clone(),fps:e.fps,
                first:w.first,end:w.end,count:asset.frames,modified,size,dims,still,rgba:OnceLock::new(),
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
                    if src.still {
                        if gpu && !src.cancel.load(Ordering::Acquire) {
                            if let Some(data)=src.load_still() { let _=src.rgba.set(data); }
                        }
                        let _=src.decoder.set(None);
                    } else if gpu && src.valid() {
                        src.original.open_original(&src.path,src.dims,src.fps);
                    }
                    let Some(pool)=weak.upgrade() else{return};
                    let _list=pool.sources.lock().unwrap();
                    src.opened.store(true,Ordering::Release);
                    pool.reader_opened.notify_all();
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
        Self::readiness(&self.sources.lock().unwrap(),e,paths,at)==Readiness::Ready
    }
    // A Play pressed while the first bitmap is still loading should not
    // switch the entire transport to the offline Motion renderer.
    pub(super) fn opening_still(&self,e:&Edit,paths:&Paths,at:u64)->bool {
        if !cfg!(target_os="macos") || e.duration()==0 {return false}
        let list=self.sources.lock().unwrap();
        Self::readiness(&list,e,paths,at)==Readiness::Opening &&
            e.clips.iter().any(|c| e.visible(c) && c.picture_start()<=at && at<c.end()+render::tail(e,c)
                && list.iter().any(|s|s.still && s.matches(e,&c.asset) && !s.opened.load(Ordering::Acquire)))
    }
    fn readiness(list:&VecDeque<Arc<Source>>,e:&Edit,paths:&Paths,at:u64)->Readiness {
        let mut state=Readiness::Ready;
        let mut online=|id:&str,frame| {
            let mut opening=false;
            for s in list.iter().filter(|s|s.matches(e,id) && s.contains(frame) && paths.get(id)==Some(&s.path)) {
                if s.indexed() || s.original.available() {return true}
                opening|=!s.opened.load(Ordering::Acquire);
            }
            if opening {state=Readiness::Opening;}
            opening
        };
        for c in e.clips.iter().filter(|c|e.visible(c) && c.picture_start()<=at && at<c.end()+render::tail(e,c)) {
            if !online(&c.asset,c.picture_source(at)) {return Readiness::Missing}
        }
        for t in e.titles.iter().filter(|t|t.start<=at && at<t.end()) {
            if let Some(m)=&t.style.motion {
                for id in &m.inputs {
                    if !online(id,(at-t.start).saturating_add_signed(m.offset)) {return Readiness::Missing}
                }
            }
        }
        state
    }
    // Still worker only. On a cold open, briefly let the existing reader
    // finish before starting a second decode from the same external file.
    // Never wait for a full index, an unrelated shot, a drag or a new edit.
    pub(super) fn held_playable(&self,e:&Edit,paths:&Paths,at:u64,active:impl Fn()->bool)->bool {
        if !cfg!(target_os="macos") || e.duration()==0 {return false}
        self.wait_reader(e,paths,at,active,Duration::from_millis(64))
    }
    pub(super) fn wait_reader(&self,e:&Edit,paths:&Paths,at:u64,active:impl Fn()->bool,budget:Duration)->bool {
        let deadline=Instant::now()+budget;
        let mut list=self.sources.lock().unwrap();
        while active() {
            match Self::readiness(&list,e,paths,at) {
                Readiness::Ready=>return true,
                Readiness::Missing=>return false,
                Readiness::Opening=>{
                    let Some(wait)=deadline.checked_duration_since(Instant::now()) else {break};
                    (list,_)=self.reader_opened.wait_timeout(list,wait.min(Duration::from_millis(8))).unwrap();
                }
            }
        }
        false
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
            // World inputs require NV12. Leave RGBA world textures to the
            // existing composition renderer until it accepts native stills.
            if input.still {return None}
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
            // World inputs require NV12. Leave RGBA world textures to the
            // existing composition renderer until it accepts native stills.
            if input.still {return None}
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
                // A later iris or path mask can expose video through an otherwise solid title.
                f.layers[..f.count as usize].iter().rev()
                    .take_while(|l| (l[0]!=20. && l[0]!=24.) || l[5]<=0.)
                    // A size key can close the surface during part of an exposure.
                    .any(|l| l[0]<=1. && l[3]>0. && l[5]>=1. && l[18]==0.)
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
        let mut text=fast_overlay::layers(e,at,portrait,full)?;
        let mut active=key.titles.iter().filter(|t|compositor::composition(t));
        let mut batched=false;
        let scheduled=active.next().and_then(|t|{
            let job=self.scheduled(e,t,at,w,h)?;
            if active.clone().next().is_some() {
                // One submission for compatible overlapping Motion cues, retaining
                // the existing split path for different clocks, worlds and masks.
                if let Some(group)=job.stacked(active.clone(),e.fps,at) { return Some(group) }
                let markers=fast_overlay::markers(active,e.fps,at,w,h)?;
                text.insert(0,markers);
                batched=true;
            }
            Some(job)
        });
        let submission=if let Some(frame)=scheduled.as_ref().and_then(|job|{
            if defer {
                gpu_mix::submit(e,at,portrait,full,&sources,&[],&text,Some(job),true)
            } else {
                gpu_mix::mix_scheduled(e,at,portrait,full,&sources,&[],&text,Some(job)).map(gpu_mix::Submission::Ready)
            }
        }) {
            frame
        } else {
            if batched {text.remove(0);}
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
    fn opening(e:&Edit)->(VecDeque<Arc<Source>>,Paths) {
        let path=PathBuf::from("/Volumes/test/roll.mp4");
        let s=Arc::new(Source{
            id:"m".into(),path:path.clone(),fps:e.fps,count:e.assets["m"].frames,
            stamp:0,hash:String::new(),first:0,end:90,dims:(1920,1080),still:false,rgba:OnceLock::new(),
            modified:std::time::SystemTime::UNIX_EPOCH,size:1,opened:Default::default(),
            cancel:Default::default(),decoder:Default::default(),original:Default::default(),
            disk_wait:Default::default(),recent:Default::default(),
        });
        (VecDeque::from([s]),Paths::from([("m".into(),path)]))
    }
    #[test]
    fn still_reuses_one_transparent_sample_and_rejects_stale_files() {
        let dir=tempfile::tempdir().unwrap();
        let path=dir.path().join("panel.png");
        let pixels=image::RgbaImage::from_pixel(4,4,image::Rgba([245,35,120,97]));
        pixels.save(&path).unwrap();
        let e=sequence();
        let (mut list,_)=opening(&e);
        let mut s=list.pop_back().unwrap();
        let src=Arc::get_mut(&mut s).unwrap();
        src.still=true;
        src.path=path.clone();
        (src.size,src.modified)=source_version(&path).unwrap();
        assert!(src.load_still().is_none());
        src.dims=(4,4);
        src.end=1;
        let sample=src.load_still().unwrap();
        assert_eq!(*sample,pixels.into_raw());
        src.rgba.set(sample).unwrap();
        assert!(src.indexed());
        assert!(Arc::ptr_eq(&src.picture(0).unwrap(),&src.picture(240).unwrap()));
        std::fs::write(&path, b"changed").unwrap();
        assert!(src.load_still().is_none());
    }

    #[cfg(target_os="macos")]
    #[test]
    #[ignore="compare a private layered timeline against both encoded movies on Metal"]
    fn metal_layered_delivery() -> anyhow::Result<()> {
        use anyhow::{ensure,Context};
        let dir=PathBuf::from(std::env::var_os("PRODUCER_MOTION_PROOF").context("proof")?);
        let (edit,paths,_)=storage::load_project(&dir)?.context("edit")?;
        let (edit,paths)=(Arc::new(edit),Arc::new(paths));
        let pool=Arc::new(Pool::default());
        let start=Instant::now();
        pool.warm(&edit,&paths);
        while pool.pending() && start.elapsed()<Duration::from_secs(60) {
            thread::sleep(Duration::from_millis(20));
        }
        eprintln!("Source index ready={} after {:?} (no preview)",pool.ready(&edit,&paths),start.elapsed());
        let probes=std::env::var("PRODUCER_PROBE_FRAMES")?;
        for at in probes.split(',').map(str::parse::<u64>) {
            let at=at?;
            ensure!(at<edit.duration());
            for (portrait,file) in [(false,"Wide.mp4"),(true,"Tall.mp4")] {
                let bytes=pool.render(&edit,at,portrait,true).with_context(||format!("no GPU frame {file} {at}"))?.readback().context("readback")?;
                let frame=std::process::Command::new(ffmpeg())
                    .args(["-nostdin","-v","error","-ss",&format!("{:.9}", at as f64/edit.fps as f64),"-i"])
                    .arg(dir.join(file))
                    .args(["-an","-frames:v","1","-f","rawvideo","-pix_fmt","nv12","pipe:1"]).output()?;
                ensure!(frame.status.success() && bytes.len()==1920*1080*3/2 && frame.stdout.len()==bytes.len());
                let delta=bytes.iter().zip(&frame.stdout).map(|(x,y)|x.abs_diff(*y) as u64).sum::<u64>() as f64/bytes.len() as f64;
                eprintln!("Metal {file} {at} mean absolute difference {delta:.3}");
                ensure!(delta<4.,"Discrepancy at {file} {at}");
            }
        }
        Ok(())
    }

    #[test]
    fn cold_hold_only_waits_for_the_matching_source_window() {
        let e=sequence();
        let (list,paths)=opening(&e);
        assert_eq!(Pool::readiness(&list,&e,&paths,12),Readiness::Opening);
        assert_eq!(Pool::readiness(&list,&e,&paths,90),Readiness::Missing);
        let relink=Paths::from([("m".into(),PathBuf::from("/Volumes/other/roll.mp4"))]);
        assert_eq!(Pool::readiness(&list,&e,&relink,12),Readiness::Missing);
        list[0].opened.store(true,Ordering::Release); // unsupported reader
        assert_eq!(Pool::readiness(&list,&e,&paths,12),Readiness::Missing);
    }
    #[test]
    fn motion_input_is_only_required_during_its_own_interval() {
        let mut e=sequence();
        let (list,paths)=opening(&e);
        e.clips.clear();
        e.titles.push(serde_json::from_value(serde_json::json!({
            "id":"world","text":"Test","start":10,"duration":100,
            "style":{"motion":{"inputs":["m"],"offset":10}}
        })).unwrap());
        assert_eq!(Pool::readiness(&list,&e,&paths,9),Readiness::Ready);
        assert_eq!(Pool::readiness(&list,&e,&paths,89),Readiness::Opening);
        assert_eq!(Pool::readiness(&list,&e,&paths,90),Readiness::Missing);
        assert_eq!(Pool::readiness(&list,&e,&paths,110),Readiness::Ready);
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

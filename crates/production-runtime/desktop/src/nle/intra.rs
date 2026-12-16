//! One persistent native decoder for a frame-addressable HD view.
//! Only open our own private all-IDR encodes. Use the portable pipe if the
//! decoder is unsupported, unavailable, or lost after a device change.
use super::*;
use std::sync::{Mutex, OnceLock};

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use std::ffi::{c_char,c_void,CString};
    use std::os::unix::ffi::OsStrExt;
    unsafe extern "C" {
        fn producer_intra_open(path:*const c_char,w:u32,h:u32,count:u64,fps:i32)->*mut c_void;
        fn producer_intra_read(handle:*mut c_void,frame:u64,y:*mut u8,uv:*mut u8)->i32;
        fn producer_source_index(path:*const c_char,w:u32,h:u32,start:u64,count:u64,fps:i32,
            state:*const c_void,stop:extern "C" fn(*const c_void)->bool)->*mut c_void;
        fn producer_source_open(path:*const c_char,w:u32,h:u32,fps:i32)->*mut c_void;
        fn producer_source_read(handle:*mut c_void,frame:u64,y:*mut u8,uv:*mut u8)->i32;
        fn producer_intra_close(handle:*mut c_void);
    }
    pub(super) struct Handle(*mut c_void,usize,bool);
    // AVFoundation's immutable sample index can move between workers.
    // All access to the synchronous VT session is serialized by Decoder.
    unsafe impl Send for Handle {}
    impl Handle {
        pub(super) fn open(path:&Path,(w,h):(usize,usize),count:u64,fps:u32)->Option<Self>{
            let path=CString::new(path.as_os_str().as_bytes()).ok()?;

            let raw=unsafe {producer_intra_open(path.as_ptr(),w as _,h as _,count,fps as _)};
            (!raw.is_null()).then_some(raw).map(|raw|Self(raw,w*h,false))
        }
        pub(super) fn index(path:&Path,(w,h):(usize,usize),start:u64,count:u64,fps:u32,canceled:&dyn Fn()->bool)->Option<Self>{
            extern "C" fn stop(state:*const c_void)->bool {
                // The reader checks synchronously between samples and never retains state.
                let canceled = unsafe { *state.cast::<&dyn Fn()->bool>() };
                canceled()
            }
            let path=CString::new(path.as_os_str().as_bytes()).ok()?;
            // On success this owns a retained, fully validated intra-frame reader.
            let raw=unsafe {producer_source_index(path.as_ptr(),w as _,h as _,start,count,fps as _,std::ptr::from_ref(&canceled).cast(),stop)};
            (!raw.is_null()).then_some(raw).map(|raw|Self(raw,w*h,false))
        }
        pub(super) fn camera(path:&Path,(w,h):(usize,usize),fps:u32)->Option<Self>{
            let path=CString::new(path.as_os_str().as_bytes()).ok()?;
            let raw=unsafe {producer_source_open(path.as_ptr(),w as _,h as _,fps as _)};
            (!raw.is_null()).then_some(raw).map(|raw|Self(raw,w*h,true))
        }
        pub(super) fn read(&mut self,at:u64,y:&mut[u8],uv:&mut[u8])->bool{
            let read=if self.2 {producer_source_read}else{producer_intra_read};
            // The native side checks dimensions, row stride and plane count.
            y.len()==self.1 && uv.len()==self.1/2 &&
                unsafe {read(self.0,at,y.as_mut_ptr(),uv.as_mut_ptr())==1}
        }
    }
    impl Drop for Handle {
        fn drop(&mut self){unsafe {producer_intra_close(self.0)}}
    }
}
#[cfg(windows)]
#[path="intra_windows.rs"]
mod native;
#[cfg(not(any(target_os="macos",windows)))]
mod native {
    use super::*;
    pub(super) struct Handle;
    impl Handle {
        pub(super) fn open(_: &Path,_:(usize,usize),_:u64,_:u32)->Option<Self>{None}
        pub(super) fn camera(_: &Path,_:(usize,usize),_:u32)->Option<Self>{None}
        pub(super) fn read(&mut self,_:u64,_:&mut[u8],_:&mut[u8])->bool{false}
    }
}
#[derive(Default)]
pub(super) struct Decoder(OnceLock<Mutex<Option<native::Handle>>>);
impl Decoder {
    #[cfg(target_os="macos")]
    pub(super) fn index(path:&Path,dims:(usize,usize),start:u64,count:u64,fps:u32,canceled:&dyn Fn()->bool)->Option<Self>{
        let handle=native::Handle::index(path,dims,start,count,fps,canceled)?;
        Some(Self(OnceLock::from(Mutex::new(Some(handle)))))
    }
    pub(super) fn open(&self,path:&Path,portrait:bool,edit:&Edit)->bool{
        self.source(path,render::size(portrait,true),edit.duration(),edit.fps)
    }
    pub(super) fn source(&self,path:&Path,dims:(usize,usize),count:u64,fps:u32)->bool{
        self.0.get_or_init(||Mutex::new(native::Handle::open(path,dims,count,fps))).lock().unwrap().is_some()
    }
    // Only the warm-up worker opens and retires the original reader. The
    // hardware IDR path remains restricted to private, validated samples.
    pub(super) fn open_original(&self,path:&Path,dims:(usize,usize),fps:u32){
        if let Some(handle)=native::Handle::camera(path,dims,fps){
            let _=self.0.set(Mutex::new(Some(handle)));
        }
    }
    pub(super) fn retire_original(&self){
        if let Some(lock)=self.0.get(){ lock.lock().unwrap().take(); }
    }
    pub(super) fn available(&self)->bool{
        self.0.get().is_some_and(|m|match m.try_lock(){
            Ok(guard)=>guard.is_some(),
            Err(std::sync::TryLockError::WouldBlock)=>true,
            Err(_)=>false,
        })
    }
    pub(super) fn read(&self,at:u64,y:&mut[u8],uv:&mut[u8])->bool{
        let Some(m)=self.0.get() else { return false };
        let mut h=m.lock().unwrap();
        if h.as_mut().is_some_and(|v|v.read(at,y,uv)) { return true; }
        *h=None;
        false
    }
}

#[cfg(all(test, target_os = "macos"))]
#[test]
#[ignore = "requires macOS hardware H.264 sessions and FFmpeg"]
fn hardware_source_index_bounds_tail_and_yields_to_program() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("frame-test.mp4");
    assert!(std::process::Command::new(ffmpeg())
        .args(["-nostdin", "-loglevel", "error", "-f", "lavfi", "-i",
            "testsrc2=size=640x360:rate=60", "-frames:v", "20", "-an",
            "-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .arg(&path).status().unwrap().success());
    let busy = AtomicBool::new(true);
    let open = |count| Decoder::index(&path, (640, 360), 0, count, 30, &|| busy.load(Ordering::Acquire));
    assert!(open(10).is_none());
    busy.store(false, Ordering::Release);
    assert!(open(14).is_none(), "never extend a broken file beyond three frames");
    let reader = open(12).expect("ten frames with a two-frame audio tail");
    let sample = |at| {
        let mut y = vec![0; 640*360];
        let mut uv = vec![0; 640*180];
        assert!(reader.read(at, &mut y, &mut uv));
        y
    };
    let first = sample(0);
    let last = sample(9);
    assert!(last != first);
    let tail = sample(11);
    let error: u64 = tail.iter().zip(&last).map(|(a,b)|u64::from(a.abs_diff(*b))).sum();
    assert!(error < 3 * last.len() as u64, "tail must preserve the final picture");
    assert!(sample(0) == first, "seeking back must return the same frame");
}

#[cfg(all(test, target_os = "macos"))]
#[test]
#[ignore = "requires macOS hardware H.264 sessions and FFmpeg"]
fn fractional_rate_index_seeks_to_the_same_frames_as_a_full_index() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fractional.mp4");
    assert!(std::process::Command::new(ffmpeg())
        .args(["-nostdin", "-loglevel", "error", "-f", "lavfi", "-i",
            "testsrc2=size=640x360:rate=24000/1001", "-frames:v", "96", "-an",
            "-c:v", "libx264", "-pix_fmt", "yuv420p", "-g", "24"])
        .arg(&path).status().unwrap().success());
    let open = |start,count| Decoder::index(&path,(640,360),start,count,30,&|| false).unwrap();
    let full = open(0,120);
    let slice = open(69,30);
    let sample = |d:&Decoder,at| {
        let mut y = vec![0;640*360];
        assert!(d.read(at,&mut y,&mut vec![0;640*180]));
        y
    };
    let mut duplicates = 0;
    let mut last = vec![];
    for i in 0..30 {
        let a=sample(&full,i+69);
        let b=sample(&slice,i);
        let error:u64=a.iter().zip(&b).map(|(x,y)|u64::from(x.abs_diff(*y))).sum();
        assert!(error < 2*a.len() as u64, "mismatch at {i}");
        if b==last {duplicates+=1;}
        last=b;
    }
    assert_eq!(duplicates,6);
}

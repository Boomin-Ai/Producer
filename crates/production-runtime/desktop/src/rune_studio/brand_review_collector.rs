use super::{clean, count, Post, Profile};
use serde_json::Value;
use std::{collections::HashSet, ffi::{CStr, CString}, time::{Duration, Instant}};

extern "C" {
    fn nr_review_grid_start(handle: *const libc::c_char) -> *mut libc::c_char;
    fn nr_review_grid_read(script: *const libc::c_char) -> *mut libc::c_char;
    fn nr_review_grid_close();
}

pub(super) struct Collector {
    #[cfg(windows)]
    worker: std::process::Child,
    #[cfg(windows)]
    samples: std::sync::mpsc::Receiver<Value>,
    #[cfg(not(windows))]
    script: CString,
    seen: HashSet<String>,
    last_progress: Instant,
    next_poll: Instant,
    saw_cards: bool,
}

impl Drop for Collector {
    fn drop(&mut self) { #[cfg(windows)] {let _=self.worker.kill();let _=self.worker.wait();} #[cfg(not(windows))] unsafe { nr_review_grid_close() }; }
}

impl Collector {
    #[cfg(windows)]
    pub(super) fn start(profile: &Profile) -> Result<Self, String> {
        use std::{io::{BufReader,BufRead},process::{Command,Stdio},os::windows::process::CommandExt};
        let exe=std::env::current_exe().map_err(|e|e.to_string())?.with_file_name("browser").join("producer-browser.exe");
        let mut worker=Command::new(exe).arg(crate::workspace_root().join("studio-browser"))
            .arg("review").arg(&profile.handle).creation_flags(0x08000000)
            .stdout(Stdio::piped()).spawn().map_err(|e|format!("Cannot open TikTok: {e}"))?;
        let out=worker.stdout.take().unwrap();
        let (tx,samples)=std::sync::mpsc::sync_channel(8);
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if let Ok(sample)=serde_json::from_str(&line) {
                    if tx.send(sample).is_err(){break;}
                }
            }
        });
        Ok(Self{worker,samples,seen:HashSet::new(),last_progress:Instant::now(),next_poll:Instant::now(),saw_cards:false})
    }
    #[cfg(not(windows))]
    pub(super) fn start(profile: &Profile) -> Result<Self, String> {
        let handle = CString::new(profile.handle.as_str()).map_err(|_| "Invalid profile handle")?;
        let failure = unsafe { nr_review_grid_start(handle.as_ptr()) };
        if !failure.is_null() {
            let message = unsafe { CStr::from_ptr(failure) }.to_string_lossy().into_owned();
            unsafe { libc::free(failure.cast()); }
            return Err(message);
        }
        let script = include_str!("brand_review_collect.js").replace("__REVIEW_HANDLE__",
            &serde_json::to_string(&profile.handle.to_ascii_lowercase()).unwrap());
        Ok(Self { script: CString::new(script).unwrap(), seen: HashSet::new(),
            last_progress: Instant::now(), next_poll: Instant::now(), saw_cards: false })
    }

    // A stall can also mean a network or sign-in interruption. Only the profile
    // count can confirm that every reported post was collected.
    pub(super) fn poll(&mut self, profile: &mut Profile) -> Option<&'static str> {
        let now = Instant::now();
        if now < self.next_poll { return None; }
        self.next_poll = now + Duration::from_millis(850);
        #[cfg(windows)]
        let result = match self.samples.try_recv(){
            Ok(v)=>Some(v),
            Err(std::sync::mpsc::TryRecvError::Disconnected)=>return Some("TikTok window closed or unavailable"),
            Err(_)=>None,
        };
        #[cfg(not(windows))]
        let result = {
            let ptr = unsafe { nr_review_grid_read(self.script.as_ptr()) };
            if ptr.is_null(){None}else{
                let result = serde_json::from_slice::<Value>(unsafe { CStr::from_ptr(ptr) }.to_bytes()).ok();
                unsafe { libc::free(ptr.cast()); }
                result
            }
        };
        {
            if let Some(sample) = result {
                for item in sample["posts"].as_array().into_iter().flatten() {
                    let Some(id) = item["id"].as_str().filter(|id| id.parse::<u64>().is_ok()) else { continue };
                    if !self.seen.insert(id.to_owned()) { continue; }
                    self.saw_cards = true;
                    self.last_progress = now;
                    if profile.posts.iter().any(|post| post.id == id) { continue; }
                    profile.posts.push(Post { id: id.into(), caption: clean(&item["caption"], 160),
                        cover: item["cover"].as_str().filter(|s| s.starts_with("https://")).map(str::to_owned),
                        views: count(&item["views"]), play_url: None, likes: None, comments: None,
                        shares: None, published_at: None, media: Default::default() });
                }
            }
        }
        if profile.video_count.is_some_and(|n| n > 0 && profile.posts.len() as u64 >= n) {
            return Some("Profile count reached");
        }
        let wait = if self.saw_cards { 18 } else { 40 };
        (now.duration_since(self.last_progress) >= Duration::from_secs(wait)).then_some(
            if self.saw_cards { "Scrolling stopped yielding new posts" } else { "Profile grid unavailable in Chromium" })
    }
}

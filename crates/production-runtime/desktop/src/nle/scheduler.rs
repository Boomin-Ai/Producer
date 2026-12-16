//! The same Metal scheduler serves Program, the timeline, and Motion jobs.
//! Diagnostics are copied and reduced off the completion thread. Sampling is
//! on demand only, never in the audio callback or the normal studio poll.
#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn producer_gpu_samples(lane: u32, samples: *mut u32, len: u32) -> u32;
    fn producer_gpu_pressure() -> u32;
    fn producer_gpu_watch_memory();
}

pub(super) fn pressure() -> u32 {
    #[cfg(target_os = "macos")]
    // SAFETY: reads time and process-local atomic counters only.
    unsafe { producer_gpu_pressure() }
    #[cfg(windows)]
    {
        #[repr(C)]
        struct MemoryStatus { length:u32, load:u32, total:u64, available:u64, remaining:[u64;5] }
        #[link(name="kernel32")]
        unsafe extern "system" { fn GlobalMemoryStatusEx(status:*mut MemoryStatus)->i32; }
        let mut status=MemoryStatus{length:std::mem::size_of::<MemoryStatus>() as u32,load:0,total:0,available:0,remaining:[0;5]};
        // SAFETY: the stack allocation matches the 64-byte MEMORYSTATUSEX ABI.
        if unsafe {GlobalMemoryStatusEx(&mut status)}==0 {return 1;}
        if status.load>=90 || status.available<1024*1024*1024 {2}
        else if status.load>=75 || status.available<3*1024*1024*1024 {1}
        else {0}
    }
    #[cfg(not(any(windows,target_os = "macos")))]
    { 0 }
}

pub(super) fn watch_memory() {
    #[cfg(target_os = "macos")]
    // SAFETY: installs a dispatch-once process observer with no Rust pointers.
    unsafe { producer_gpu_watch_memory() }
}

#[cfg(target_os = "macos")]
pub(super) fn append(rows: &mut Vec<(&'static str, String)>) {
    for (index, label) in ["Live GPU p95", "Timeline GPU p95", "Motion GPU p95"].into_iter().enumerate() {
        let mut data = [[0u32;3];120];
        // SAFETY: flat buffer of 120 three-u32 records, borrowed for this call.
        let n = unsafe { producer_gpu_samples(index as u32, data.as_mut_ptr().cast(), 360) } as usize;
        if n == 0 || n > data.len() { continue; }
        let [hold, queue, run] = [0,1,2].map(|i| {
            let k = (n*95).div_ceil(100)-1;
            let us = data[..n].select_nth_unstable_by_key(k, |r|r[i]).1[i];
            us as f64 / 1000.
        });
        let delay = if hold >= 0.1 { format!(" · {hold:.1} held") } else { String::new() };
        rows.push((label, format!("{queue:.1} wait · {run:.1} run{delay} ms")));
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    unsafe extern "C" {
        fn producer_gpu_yield_us(age: u64) -> u32;
        fn producer_gpu_limit(since_live: u64, since_writer: u64, pending: u32, pressure: u32) -> u32;
    }
    #[test]
    fn program_window_protects_empty_queue_and_expires_without_a_commit() {
        // SAFETY: pure function of elapsed microseconds.
        let reserve = |age| unsafe { producer_gpu_yield_us(age) };
        assert_eq!(reserve(0), 900);
        assert_eq!(reserve(900), 0);
        assert_eq!(reserve(20_000), 0);
        assert_eq!(reserve(32_433), 1_800);
        assert_eq!(reserve(33_333), 900);
        assert_eq!(reserve(34_233), 0);
        assert_eq!(reserve(66_666), 0);
        assert_eq!(reserve(u64::MAX), 0);
    }
    #[test]
    fn output_gets_the_next_deadline_and_stale_pressure_expires() {
        // SAFETY: deterministic numeric policy shared with native admission.
        let limit = |a, b, c, d| unsafe { producer_gpu_limit(a, b, c, d) };
        let never = u64::MAX;
        assert_eq!(limit(never,never,0,0),4);
        assert_eq!(limit(10_000,never,0,0),3);
        assert_eq!(limit(31_000,never,0,0),2);
        assert_eq!(limit(1_000,never,2,0),2);
        assert_eq!(limit(1_000,1_000,0,0),2);
        assert_eq!(limit(1_000,1_000,0,1),1);
        assert_eq!(limit(200_000,200_000,0,0),4);
        assert_eq!(limit(never,never,0,1),2);
    }
}

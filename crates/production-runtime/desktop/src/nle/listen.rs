//! Private timeline monitoring on the Mac's default output. This never enters
//! the Program mixer, recording, or streaming audio graph.
use anyhow::{ensure, Context, Result};
use std::process::Command;

#[cfg(any(test, target_os = "macos"))]
#[path = "pcm.rs"]
mod pcm;
#[path = "meter.rs"]
mod meter;
#[cfg(all(test, target_os = "macos"))]
pub(super) use meter::Envelope;
pub(super) use meter::Meter;

#[cfg(target_os = "macos")]
pub(super) fn play(
    edit: &super::Edit,
    paths: &super::Paths,
    start: u64,
    active: impl Fn() -> bool,
    ready: impl Fn(u64) -> bool,
    position: impl Fn(u64),
    meter: &Meter,
) -> Result<()> {
    // The audio device and each picture decoder can prime concurrently.
    // Only a primed, current generation is allowed to start the queue.
    let mut output = None;
    let envelope = std::cell::RefCell::new(meter::Envelope::default());
    let position = |sample| {
        envelope.borrow_mut().played(sample, meter);
        position(sample);
    };
    let enqueue = |packet: Option<&[u8]>| -> Result<()> {
        match packet {
            Some(pcm) => {
                if output.is_none() {
                    output = Some(mac::Output::open(meter)?);
                }
                if let Some(q) = &mut output {
                    envelope.borrow_mut().submit(pcm);
                    q.push(pcm, &active, &ready, &position)?;
                }
            }
            None => {
                // The pipe may stall while the device drains buffered sound.
                if let Some(q) = &mut output {
                    q.update(&position);
                }
            }
        }
        Ok(())
    };
    if let Some(mix) = pcm::Mix::open(edit, paths, start, &active) {
        mix.pump(&active, enqueue)?;
    } else if active() {
        let graph = super::render::command(
            edit,
            paths,
            start,
            edit.duration().saturating_sub(start),
            super::render::Target::Audio,
        )?;
        pump(graph.cmd, &active, enqueue)?;
    }
    if active() {
        output
            .context("No sound decoded for timeline preview")?
            .finish(&active, &ready, &position)?;
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub(super) fn play(
    _edit: &super::Edit,
    _paths: &super::Paths,
    _start: u64,
    _active: impl Fn() -> bool,
    _ready: impl Fn(u64) -> bool,
    _position: impl Fn(u64),
    _meter: &Meter,
) -> Result<()> {
    anyhow::bail!("Private audio monitoring requires macOS")
}

const FRAME_BYTES: usize = 4;
const BLOCK: usize = 480 * FRAME_BYTES; // 10 ms at 48 kHz

// Brief previews go straight to the same private device as playback.
// Read only the requested span, including gain, solo and transition handles.
#[cfg(target_os = "macos")]
pub(super) fn audition(
    edit: &super::Edit,
    paths: &super::Paths,
    start: u64,
    active: &impl Fn() -> bool,
) -> Result<()> {
    let frames = (u64::from(edit.fps) * 80).div_ceil(1000);
    let end = (start + frames).min(edit.duration());
    if start >= end {
        return Ok(());
    }
    let mut bytes = Vec::with_capacity(BLOCK * 8);
    let enqueue = |packet: Option<&[u8]>| -> Result<()> {
        if let Some(data) = packet {
            let count = (BLOCK * 8 - bytes.len()).min(data.len());
            bytes.extend_from_slice(&data[..count]);
        }
        Ok(())
    };
    if let Some(mix) = pcm::Mix::open_until(edit, paths, start, end, active) {
        mix.pump(active, enqueue)?;
    } else if active() {
        let graph = super::render::command(
            edit, paths, start, end - start, super::render::Target::Audio,
        )?;
        pump(graph.cmd, active, enqueue)?;
    }
    if bytes.is_empty() || !active() {
        return Ok(());
    }
    fade_scrub_edges(&mut bytes);
    let meter = Meter::default();
    let mut output = mac::Output::open(&meter)?;
    for packet in bytes.chunks(BLOCK) {
        if !active() {
            return Ok(());
        }
        output.push(packet, active, &|_| true, &|_| {})?;
    }
    output.finish(active, &|_| true, &|_| {})
}

// Ramp 3 ms at either end of each grain to avoid discontinuity clicks.
#[cfg(any(test, target_os = "macos"))]
fn fade_scrub_edges(bytes: &mut [u8]) {
    let samples = bytes.len() / FRAME_BYTES;
    const RAMP: usize = 144;
    for (i, stereo) in bytes.chunks_exact_mut(FRAME_BYTES).enumerate() {
        let gain = i.min(samples - 1 - i);
        if gain < RAMP {
            for channel in stereo.chunks_exact_mut(2) {
                let value = i16::from_le_bytes([channel[0], channel[1]]);
                let sample = (i32::from(value) * gain as i32 / RAMP as i32) as i16;
                channel.copy_from_slice(&sample.to_le_bytes());
            }
        }
    }
}

#[test]
fn scrub_fades_both_channels_without_changing_the_interior() {
    let mut block = [0xff, 0x7f, 0x00, 0x80].repeat(480);
    fade_scrub_edges(&mut block);
    assert_eq!(&block[..4], &[0; 4]);
    assert_eq!(&block[BLOCK - 4..], &[0; 4]);
    assert_eq!(&block[960..964], &[0xff, 0x7f, 0x00, 0x80]);
}

#[cfg(unix)]
fn pump(
    mut cmd: Command,
    active: &impl Fn() -> bool,
    mut enqueue: impl FnMut(Option<&[u8]>) -> Result<()>,
) -> Result<()> {
    use std::{
        io::{self, Read},
        os::fd::AsRawFd,
        process::Stdio,
        time::{Duration, Instant},
    };
    if !active() {
        return Ok(());
    }

    let mut child = super::playback::decoder::Process::spawn(
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null()),
        active,
    ).context("Could not start timeline audio")?;
    let mut pipe = child.take_stdout().context("No audio pipe")?;
    let mut fd = libc::pollfd {
        fd: pipe.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    let mut bytes = [0; BLOCK];
    let mut used = 0;
    let mut last_data = Instant::now();
    while active() {
        // The only reader of this pipe. Bound cancellation even when a seek
        // stalls or the decoder hasn't emitted its first sample yet.
        let ready = unsafe { libc::poll(&mut fd, 1, 3) };
        if ready < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err.into());
        }
        if ready == 0 {
            ensure!(
                last_data.elapsed() < Duration::from_secs(15),
                "Timeline audio decoder stalled"
            );
            if active() {
                enqueue(None)?;
            }
            continue;
        }
        let count = match pipe.read(&mut bytes[used..]) {
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if count == 0 {
            ensure!(used % FRAME_BYTES == 0, "Incomplete stereo audio frame");
            if used > 0 && active() {
                enqueue(Some(&bytes[..used]))?;
            }
            let deadline = Instant::now() + Duration::from_secs(2);
            while active() {
                enqueue(None)?;
                if let Some(status) = child.try_wait()? {
                    ensure!(status.success(), "Could not decode timeline audio");
                    return Ok(());
                }
                ensure!(
                    Instant::now() < deadline,
                    "Timeline audio decoder did not finish"
                );
                std::thread::sleep(Duration::from_millis(2));
            }
            break;
        }
        used += count;
        if used == BLOCK && active() {
            enqueue(Some(&bytes))?;
            used = 0;
        }
        last_data = Instant::now();
    }
    Ok(())
}

// AudioQueue sample time is relative to the queue start. It can advance
// through an underrun, but the edit must advance only by submitted media.
// Sample the device before each refill so silence never consumes new PCM.
#[cfg(any(test, target_os = "macos"))]
#[derive(Default)]
struct Clock {
    submitted: u64,
    played: u64,
    device: u64,
    fallback: bool,
}

#[cfg(any(test, target_os = "macos"))]
impl Clock {
    // A driver can reset its sample counter forwards as well as backwards.
    // Invalidate the old timebase without treating queued PCM, or a gap in
    // the hardware clock, as newly heard samples.
    fn reanchor(&mut self, stamp: Option<u64>) {
        self.fallback = stamp.is_none();
        if let Some(sample) = stamp {
            self.device = sample;
        }
    }

    fn advance(&mut self, stamp: Option<u64>, returned: u64) -> Option<u64> {
        let previous = self.played;
        if let Some(sample) = stamp {
            if !self.fallback {
                let delta = sample.saturating_sub(self.device);
                self.played = self.played.saturating_add(delta).min(self.submitted);
            }
            self.device = sample;
            self.fallback = false;
        } else if returned > self.played {
            // A route may temporarily have no sample timestamp. Count only
            // completed buffers and re-anchor when the timebase returns.
            self.played = returned.min(self.submitted);
            self.fallback = true;
        }
        (previous < self.played).then_some(self.played)
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use std::{
        ffi::c_void,
        ptr,
        sync::atomic::{AtomicPtr, AtomicU64, Ordering},
        time::{Duration, Instant},
    };

    const SLOTS: usize = 8;
    const PREROLL: usize = 6; // 60 ms, independent of the video seek latency
    type Queue = *mut c_void;
    type Slot = AtomicPtr<Buffer>;

    // AudioStreamBasicDescription and AudioQueueBuffer in the macOS SDK.
    #[repr(C)]
    struct Format {
        rate: f64,
        format: u32,
        flags: u32,
        packet_bytes: u32,
        packet_frames: u32,
        frame_bytes: u32,
        channels: u32,
        bits: u32,
        reserved: u32,
    }
    #[repr(C)]
    struct Buffer {
        capacity: u32,
        data: *mut u8,
        size: u32,
        user: *mut c_void,
        description_capacity: u32,
        descriptions: *mut c_void,
        description_count: u32,
    }

    // CoreAudioBaseTypes.h. The unused SMPTETime occupies 24 aligned bytes.
    #[repr(C)]
    #[derive(Default)]
    struct AudioTimeStamp {
        sample_time: f64,
        host_time: u64,
        rate_scalar: f64,
        word_clock_time: u64,
        smpte_time: [u32; 6],
        flags: u32,
        reserved: u32,
    }
    const _: () = assert!(std::mem::size_of::<AudioTimeStamp>() == 64);

    #[link(name = "AudioToolbox", kind = "framework")]
    unsafe extern "C" {
        fn AudioQueueNewOutput(
            format: *const Format,
            callback: unsafe extern "C" fn(*mut c_void, Queue, *mut Buffer),
            user: *mut c_void,
            run_loop: *const c_void,
            mode: *const c_void,
            flags: u32,
            out: *mut Queue,
        ) -> i32;
        fn AudioQueueAllocateBuffer(queue: Queue, size: u32, buffer: *mut *mut Buffer) -> i32;
        fn AudioQueueEnqueueBuffer(
            queue: Queue,
            buffer: *mut Buffer,
            count: u32,
            descriptions: *const c_void,
        ) -> i32;
        fn AudioQueueCreateTimeline(queue: Queue, timeline: *mut *mut c_void) -> i32;
        fn AudioQueueGetCurrentTime(
            queue: Queue,
            timeline: *mut c_void,
            out: *mut AudioTimeStamp,
            discontinuity: *mut u8,
        ) -> i32;
        fn AudioQueueGetProperty(
            queue: Queue,
            property: u32,
            data: *mut c_void,
            size: *mut u32,
        ) -> i32;
        fn AudioQueueStart(queue: Queue, time: *const c_void) -> i32;
        fn AudioQueueStop(queue: Queue, immediate: u8) -> i32;
        fn AudioQueueDispose(queue: Queue, immediate: u8) -> i32;
    }

    fn check(status: i32) -> Result<()> {
        ensure!(
            status == 0,
            "Private audio output unavailable (AudioQueue {status})"
        );
        Ok(())
    }

    // No allocations, locks, decoding or I/O on the real-time callback. Each
    // queue-owned buffer points to its own fixed slot until synchronous dispose.
    unsafe extern "C" fn returned(user: *mut c_void, _: Queue, buffer: *mut Buffer) {
        unsafe {
            (*user.cast::<AtomicU64>()).fetch_add(
                u64::from((*buffer).size) / FRAME_BYTES as u64,
                Ordering::Relaxed,
            );
            (*(*buffer).user.cast::<Slot>()).store(buffer, Ordering::Release);
        }
    }

    pub(super) struct Output<'m> {
        meter: &'m Meter,
        timeline: *mut c_void,
        queue: Queue,
        slots: Box<[Slot; SLOTS]>,
        returned_frames: Box<AtomicU64>,
        clock: Clock,
        index: usize,
        started: bool,
    }
    impl<'m> Output<'m> {
        pub(super) fn open(meter: &'m Meter) -> Result<Self> {
            let format = Format {
                rate: 48_000.,
                format: u32::from_be_bytes(*b"lpcm"),
                flags: (1 << 2) | (1 << 3), // signed integer, packed, little endian
                packet_bytes: 4,
                packet_frames: 1,
                frame_bytes: 4,
                channels: 2,
                bits: 16,
                reserved: 0,
            };
            let mut queue = ptr::null_mut();
            let returned_frames = Box::new(AtomicU64::new(0));
            unsafe {
                check(AudioQueueNewOutput(
                    &format,
                    returned,
                    ptr::from_ref(returned_frames.as_ref()).cast_mut().cast(),
                    ptr::null(),
                    ptr::null(),
                    0,
                    &mut queue,
                ))?;
            }
            // AudioQueueDispose releases all associated timelines. A route
            // lacking timeline support still supplies the ordinary clock.
            let mut timeline = ptr::null_mut();
            if unsafe { AudioQueueCreateTimeline(queue, &mut timeline) } != 0 {
                timeline = ptr::null_mut();
            }
            let output = Self {
                meter,
                timeline,
                queue,
                returned_frames,
                clock: Clock::default(),
                slots: Box::new(std::array::from_fn(|_| Slot::new(ptr::null_mut()))),
                index: 0,
                started: false,
            };
            for slot in output.slots.iter() {
                let mut buffer = ptr::null_mut();
                unsafe {
                    check(AudioQueueAllocateBuffer(queue, BLOCK as u32, &mut buffer))?;
                    (*buffer).user = ptr::from_ref(slot).cast_mut().cast();
                }
                slot.store(buffer, Ordering::Release);
            }
            Ok(output)
        }

        fn start(
            &mut self,
            active: &impl Fn() -> bool,
            ready: &impl Fn(u64) -> bool,
        ) -> Result<()> {
            if self.started {
                return Ok(());
            }
            let deadline = Instant::now() + Duration::from_secs(15);
            while active() && !ready(0) {
                ensure!(
                    Instant::now() < deadline,
                    "Picture did not arrive for audio preview"
                );
                std::thread::sleep(Duration::from_millis(2));
            }
            if active() {
                unsafe {
                    check(AudioQueueStart(self.queue, ptr::null()))?;
                }
                // AudioQueueStart can return a full frame before the device
                // starts. Keep the current still until update() observes the
                // first played sample, so device warmup does not stretch
                // frame zero. Queue admission depends only on picture preroll.
                self.started = true;
            }
            Ok(())
        }

        pub(super) fn update(&mut self, position: &impl Fn(u64)) {
            if !self.started {
                return;
            }
            let mut ts = AudioTimeStamp::default();
            let mut discontinuity = 0u8;
            let flag = if self.timeline.is_null() {
                ptr::null_mut()
            } else {
                &mut discontinuity
            };
            let status =
                unsafe { AudioQueueGetCurrentTime(self.queue, self.timeline, &mut ts, flag) };
            // kAudioTimeStampSampleTimeValid. A scheduled start may yield
            // negative queue time while the hardware warms up.
            let sample = (status == 0 && ts.flags & 1 != 0 && ts.sample_time.is_finite())
                .then_some(ts.sample_time.max(0.) as u64);
            if status == 0 && discontinuity != 0 {
                self.clock.reanchor(sample);
                self.meter.reanchored();
                return;
            }
            let returned = self.returned_frames.load(Ordering::Relaxed);
            if let Some(frame) = self.clock.advance(sample, returned) {
                position(frame);
            }
        }

        pub(super) fn push(
            &mut self,
            bytes: &[u8],
            active: &impl Fn() -> bool,
            ready: &impl Fn(u64) -> bool,
            position: &impl Fn(u64),
        ) -> Result<()> {
            let until = Instant::now() + Duration::from_secs(3);
            while active() {
                self.update(position);
                if self.started && !ready(self.clock.submitted) {
                    ensure!(
                        Instant::now() < until,
                        "Picture stalled during audio preview"
                    );
                    std::thread::sleep(Duration::from_millis(2));
                    continue;
                }
                let buffer = self.slots[self.index].swap(ptr::null_mut(), Ordering::Acquire);
                if !buffer.is_null() {
                    // The callback has returned ownership of this buffer.
                    unsafe {
                        ensure!(
                            bytes.len() <= (*buffer).capacity as usize,
                            "Audio buffer too small"
                        );
                        ptr::copy_nonoverlapping(bytes.as_ptr(), (*buffer).data, bytes.len());
                        // Detached benchmarks mix real audio and exercise the device clock
                        // without playing a second copy of the show to the user.
                        #[cfg(debug_assertions)]
                        if std::env::var_os("PRODUCER_DEV_MOTION_BENCH").is_some() {
                            ptr::write_bytes((*buffer).data.cast::<u8>(), 0, bytes.len());
                        }
                        (*buffer).size = bytes.len() as u32;
                        check(AudioQueueEnqueueBuffer(self.queue, buffer, 0, ptr::null()))?;
                    }
                    self.clock.submitted += (bytes.len() / FRAME_BYTES) as u64;
                    self.index = (self.index + 1) % SLOTS;
                    if !self.started && self.index == PREROLL {
                        self.start(active, ready)?;
                    }
                    break;
                }
                ensure!(Instant::now() < until, "Private audio output stalled");
                std::thread::sleep(Duration::from_millis(2));
            }
            Ok(())
        }

        pub(super) fn finish(
            &mut self,
            active: &impl Fn() -> bool,
            ready: &impl Fn(u64) -> bool,
            position: &impl Fn(u64),
        ) -> Result<()> {
            // Even a one-frame seek can have less PCM than our preroll.
            self.start(active, ready)?;
            if !active() {
                return Ok(());
            }
            unsafe {
                check(AudioQueueStop(self.queue, 0))?;
            }
            let until = Instant::now() + Duration::from_secs(3);
            while active() {
                self.update(position);
                // Buffer ownership can return before the sound reaches the
                // device. Wait for an asynchronous stop before disposing.
                let mut running = 0u32;
                let mut size = std::mem::size_of_val(&running) as u32;
                unsafe {
                    check(AudioQueueGetProperty(
                        self.queue,
                        u32::from_be_bytes(*b"aqrn"),
                        ptr::from_mut(&mut running).cast(),
                        &mut size,
                    ))?;
                }
                if running == 0
                    && self
                        .slots
                        .iter()
                        .all(|s| !s.load(Ordering::Acquire).is_null())
                {
                    if active() && self.clock.played < self.clock.submitted {
                        position(self.clock.submitted);
                    }
                    break;
                }
                ensure!(
                    Instant::now() < until,
                    "Private audio output did not finish"
                );
                std::thread::sleep(Duration::from_millis(2));
            }
            Ok(())
        }
    }

    impl Drop for Output<'_> {
        fn drop(&mut self) {
            // Synchronous disposal from the worker ends callbacks before the
            // boxed slot array is released and frees all allocated buffers.
            unsafe {
                if self.started {
                    let _ = AudioQueueStop(self.queue, 1);
                }
                let _ = AudioQueueDispose(self.queue, 1);
            }
        }
    }
}

// Exercise only the decoder transport. No test opens an audio device.
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn device_warmup_is_not_the_first_frame() {
        let mut device = Clock { submitted: 2_880, ..Clock::default() };
        let transport = super::super::clock::Transport::new(2, true);
        transport.picture(0, 0);
        transport.picture(1, 0);
        // Buffer ownership is allowed to return during hardware warmup.
        for returned in [0, 480, 960] {
            assert!(transport.can_queue(device.submitted, 30));
            assert_eq!(device.advance(Some(0), returned), None);
            assert_eq!(transport.frame(30), None);
        }
        transport.audio(device.advance(Some(96), 960).unwrap());
        assert_eq!(transport.frame(30), Some(0));
        transport.audio(device.advance(Some(1_600), 1_920).unwrap());
        assert_eq!(transport.frame(30), Some(1));
    }

    #[test]
    fn audio_clock_waits_for_rendered_samples_and_freezes_on_underrun() {
        let mut c = Clock {
            submitted: 2_880, // 60 ms in the queue
            ..Clock::default()
        };
        // Buffers can be returned before playback reaches the speaker.
        assert_eq!(c.advance(Some(0), 960), None);
        assert_eq!(c.advance(Some(480), 1_440), Some(480));
        assert_eq!(c.advance(Some(2_880), 2_880), Some(2_880));
        // Two seconds waiting on the card are not two seconds of media.
        assert_eq!(c.advance(Some(98_880), 2_880), None);
        c.submitted += 480;
        assert_eq!(c.advance(Some(98_928), 2_880), Some(2_928));
        assert_eq!(c.advance(Some(99_360), 3_360), Some(3_360));
    }

    #[test]
    fn route_discontinuity_never_consumes_pending_sound() {
        let mut c = Clock {
            submitted: 3_840,
            ..Clock::default()
        };
        assert_eq!(c.advance(Some(480), 960), Some(480));
        c.reanchor(Some(96_000));
        assert_eq!(c.played, 480);
        assert_eq!(c.advance(Some(96_480), 3_840), Some(960));
        c.reanchor(None);
        assert_eq!(c.advance(Some(120_000), 3_840), None);
        assert_eq!(c.advance(Some(120_480), 3_840), Some(1_440));
        c.reanchor(Some(0));
        assert_eq!(c.advance(Some(480), 3_840), Some(1_920));
    }

    #[test]
    fn audio_clock_reanchors_after_timestamp_loss_and_device_reset() {
        let mut c = Clock {
            submitted: 2_917,
            ..Clock::default()
        };
        assert_eq!(c.advance(Some(480), 0), Some(480));
        assert_eq!(c.advance(None, 0), None);
        assert_eq!(c.advance(None, 960), Some(960));
        assert_eq!(c.advance(Some(1_000), 960), None);
        assert_eq!(c.advance(Some(1_480), 960), Some(1_440));
        assert_eq!(c.advance(Some(0), 960), None);
        assert_eq!(c.advance(Some(480), 1_440), Some(1_920));
        assert_eq!(c.advance(Some(3_000), 2_917), Some(2_917));
        assert_eq!(c.advance(None, 2_917), None);
    }

    #[test]
    fn cancellation_interrupts_a_silent_decoder() -> Result<()> {
        let start = Instant::now();
        let mut cmd = Command::new("/bin/sleep");
        cmd.arg("10");
        pump(
            cmd,
            &|| start.elapsed() < Duration::from_millis(25),
            |block| {
                assert!(block.is_none());
                Ok(())
            },
        )?;
        assert!(start.elapsed() < Duration::from_secs(2));
        Ok(())
    }

    #[test]
    fn transport_keeps_partial_blocks_and_rejects_truncated_frames() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("audio.pcm");
        let cat = || {
            let mut cmd = Command::new("/bin/cat");
            cmd.arg(&path);
            cmd
        };
        let input: Vec<u8> = (0..2 * BLOCK + 12).map(|n| n as u8).collect();
        std::fs::write(&path, &input)?;
        let mut received = vec![];
        pump(cat(), &|| true, |bytes| {
            if let Some(bytes) = bytes {
                received.extend_from_slice(bytes);
            }
            Ok(())
        })?;
        assert_eq!(input, received);
        std::fs::write(&path, [1, 2, 3])?;
        assert!(pump(cat(), &|| true, |_| Ok(())).is_err());
        assert!(pump(Command::new("/usr/bin/false"), &|| true, |_| Ok(())).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "requires packaged ffmpeg in LIVE_TEST_FFMPEG"]
    fn decoder_delivers_stereo_pcm_to_memory_only() -> Result<()> {
        let mut cmd =
            Command::new(std::env::var_os("LIVE_TEST_FFMPEG").context("Set LIVE_TEST_FFMPEG")?);
        cmd.args([
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "sine=f=440:r=48000",
            "-t",
            "0.25",
            "-ar",
            "48000",
            "-ac",
            "2",
            "-f",
            "s16le",
            "pipe:1",
        ]);
        let mut received = 0;
        pump(cmd, &|| true, |bytes| {
            let Some(bytes) = bytes else { return Ok(()) };
            assert!(bytes.chunks_exact(4).all(|frame| frame[..2] == frame[2..]));
            received += bytes.len();
            Ok(())
        })?;
        assert_eq!(received, 12_000 * FRAME_BYTES);
        Ok(())
    }
}

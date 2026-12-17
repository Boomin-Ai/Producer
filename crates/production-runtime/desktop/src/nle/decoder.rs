//! Own only private timeline decoder children. A stopped player invalidates
//! its generation. A process exit also has to reclaim the detached workers'
//! children, since std::process::exit does not run their destructors.
use std::{
    io,
    process::{Child, ChildStdout, Command, ExitStatus},
    sync::{Arc, Mutex, RwLock, Weak},
    time::{Duration, Instant},
};

type Handle = Arc<Mutex<Child>>;

#[derive(Default)]
struct Registry {
    // Independent picture and audio spawns may run concurrently. Shutdown
    // fences the gap between a successful spawn and registering its handle.
    closed: RwLock<bool>,
    children: Mutex<Vec<Weak<Mutex<Child>>>>,
}

static PRIVATE: std::sync::LazyLock<Registry> = std::sync::LazyLock::new(Registry::default);

pub(in crate::nle) struct Process(Handle);

fn canceled() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "Timeline decode canceled")
}

impl Registry {
    fn spawn(&self, cmd: &mut Command, active: &impl Fn() -> bool) -> io::Result<Process> {
        let closed = self.closed.read().unwrap();
        if *closed || !active() {
            return Err(canceled());
        }
        let child = Process(Arc::new(Mutex::new(cmd.spawn()?)));
        let mut children = self.children.lock().unwrap();
        children.retain(|weak| weak.strong_count() != 0);
        children.push(Arc::downgrade(&child.0));
        drop(children);
        drop(closed);
        // An expensive process launch may overlap a seek or a tab change.
        if !active() {
            return Err(canceled());
        }
        Ok(child)
    }

    fn shutdown(&self) {
        *self.closed.write().unwrap() = true;
        let live: Vec<_> = self.children.lock().unwrap().drain(..)
            .filter_map(|child| child.upgrade()).collect();
        // Signal all decoders before waiting for any one of them. Child
        // caches its exit status, so racing the worker's Drop is safe.
        for child in &live {
            let _ = child.lock().unwrap().kill();
        }
        for child in live {
            let _ = child.lock().unwrap().wait();
        }
    }
}

impl Process {
    pub(in crate::nle) fn spawn(cmd: &mut Command, active: &impl Fn() -> bool) -> io::Result<Self> {
        Self::launch(cmd, active, false)
    }

    pub(in crate::nle) fn launch(cmd: &mut Command, active: &impl Fn() -> bool, background: bool) -> io::Result<Self> {
        #[cfg(windows)] {
            use std::os::windows::process::CommandExt;
            // creation_flags replaces previous flags. Apply both here so cache
            // fills yield CPU while interactive decoders keep normal priority.
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x4000;
            cmd.creation_flags(CREATE_NO_WINDOW | if background { BELOW_NORMAL_PRIORITY_CLASS } else { 0 });
        }
        #[cfg(not(windows))]
        let _ = background;
        PRIVATE.spawn(cmd, active)
    }

    #[cfg(windows)]
    pub(in crate::nle) fn take_stdin(&mut self) -> Option<std::process::ChildStdin> {
        self.0.lock().unwrap().stdin.take()
    }

    pub(in crate::nle) fn take_stdout(&mut self) -> Option<ChildStdout> {
        self.0.lock().unwrap().stdout.take()
    }

    pub(in crate::nle) fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.0.lock().unwrap().try_wait()
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let mut child = self.0.lock().unwrap();
        let _ = child.kill();
        let _ = child.wait();
    }
}

pub(super) fn status(
    cmd: &mut Command,
    active: &impl Fn() -> bool,
    timeout: Duration,
) -> io::Result<ExitStatus> {
    let start = Instant::now();
    let mut child = Process::spawn(cmd, active)?;
    while active() {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if start.elapsed() >= timeout {
            return Err(io::ErrorKind::TimedOut.into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Err(canceled())
}

pub(super) fn shutdown() {
    PRIVATE.shutdown();
}

/// Lives for the application lifetime, across room and timeline changes.
pub(crate) struct DecoderShutdown;

impl Drop for DecoderShutdown {
    fn drop(&mut self) {
        shutdown();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn sleeper() -> Command {
        let mut child = Command::new("/bin/sleep");
        child.arg("10");
        child
    }

    #[test]
    fn canceled_generation_skips_process_creation() {
        let registry = Registry::default();
        let mut cmd = Command::new("/does/not/exist");
        assert_eq!(registry.spawn(&mut cmd, &|| false).err().unwrap().kind(), io::ErrorKind::Interrupted);
    }

    #[test]
    fn canceled_reader_is_reaped_even_with_a_blocked_pipe() {
        let registry = Registry::default();
        let mut child = registry.spawn(sleeper().stdout(std::process::Stdio::piped()), &|| true).unwrap();
        let handle = child.0.clone();
        let _open_pipe = child.take_stdout().unwrap();
        drop(child);
        assert!(!handle.lock().unwrap().try_wait().unwrap().unwrap().success());
    }

    #[test]
    fn exiting_reaps_private_decoders_and_rejects_late_workers() {
        let registry = Registry::default();
        let mut a = registry.spawn(&mut sleeper(), &|| true).unwrap();
        let mut b = registry.spawn(&mut sleeper(), &|| true).unwrap();
        registry.shutdown();
        for child in [&mut a, &mut b] {
            assert!(!child.try_wait().unwrap().unwrap().success());
        }
        assert_eq!(registry.spawn(&mut sleeper(), &|| true).err().unwrap().kind(), io::ErrorKind::Interrupted);
        registry.shutdown();
    }

    #[test]
    fn index_timeout_and_success_are_distinct() {
        assert_eq!(status(&mut sleeper(), &|| true, Duration::ZERO).unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert!(status(&mut Command::new("/usr/bin/true"), &|| true, Duration::from_secs(5)).unwrap().success());
    }
}

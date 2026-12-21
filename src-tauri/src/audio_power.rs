use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OutputStreamState {
    Running,
    SuspendedPaused,
}

pub(crate) static STREAM_FADE_SILENT: AtomicBool = AtomicBool::new(false);

pub(crate) struct StreamWake {
    seq: Mutex<u64>,
    cv: Condvar,
}

impl StreamWake {
    pub(crate) fn new() -> Self {
        Self {
            seq: Mutex::new(0),
            cv: Condvar::new(),
        }
    }

    pub(crate) fn notify(&self) {
        let mut seq = self.seq.lock().unwrap_or_else(|e| e.into_inner());
        *seq = seq.wrapping_add(1);
        self.cv.notify_all();
    }

    pub(crate) fn current(&self) -> u64 {
        *self.seq.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn wait_since(&self, seen: u64, timeout: Duration) {
        let seq = self.seq.lock().unwrap_or_else(|e| e.into_inner());
        let _ = self
            .cv
            .wait_timeout_while(seq, timeout, |current| *current == seen);
    }
}

pub(crate) fn should_suspend_stream(
    paused: bool,
    fade_silent: bool,
    auditioning: bool,
    audition_preparing: bool,
    has_capture: bool,
) -> bool {
    paused && fade_silent && !auditioning && !audition_preparing && !has_capture
}

pub(crate) fn set_fade_silent(silent: bool) {
    STREAM_FADE_SILENT.store(silent, Ordering::Release);
}

pub(crate) fn is_fade_silent() -> bool {
    STREAM_FADE_SILENT.load(Ordering::Acquire)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suspends_only_when_paused_silent_and_unobserved() {
        assert!(should_suspend_stream(true, true, false, false, false));
        assert!(!should_suspend_stream(false, true, false, false, false));
        assert!(!should_suspend_stream(true, false, false, false, false));
        assert!(!should_suspend_stream(true, true, true, false, false));
        assert!(!should_suspend_stream(true, true, false, true, false));
        assert!(!should_suspend_stream(true, true, false, false, true));
    }

    #[test]
    fn stream_wake_returns_immediately_on_notify_during_wait() {
        use std::sync::Arc;
        use std::time::Instant;

        let wake = Arc::new(StreamWake::new());
        let seen = wake.current();
        let wake_bg = Arc::clone(&wake);
        let start = Instant::now();
        let handle = std::thread::spawn(move || wake_bg.wait_since(seen, Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(10));
        wake.notify();
        handle.join().unwrap();
        assert!(start.elapsed() < Duration::from_millis(200));
    }

    #[test]
    fn stream_wake_does_not_lose_notify_before_wait() {
        use std::time::Instant;

        let wake = StreamWake::new();
        let seen = wake.current();
        wake.notify();
        let start = Instant::now();
        wake.wait_since(seen, Duration::from_secs(5));
        assert!(start.elapsed() < Duration::from_millis(200));
    }
}

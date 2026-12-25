use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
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

/// `fade_silent`, read while no data callback is halfway through. The callback
/// holds the render lock from reading `paused` until it stores the flag, so in
/// between the flag still describes the previous pause. Call it only while
/// paused: a callback that finds the lock taken delivers silence.
pub(crate) fn fade_finished<T>(fade_silent: &AtomicBool, render: &Mutex<T>) -> bool {
    fade_silent.load(Ordering::Acquire) && {
        let _callback_done = render.lock().unwrap_or_else(|e| e.into_inner());
        fade_silent.load(Ordering::Acquire)
    }
}

/// What cpal's error callback reported that the open stream has not recovered
/// from. A suspended stream runs no callback, so there a mark alone means that
/// the output is lost; one left over from healthy playback must not survive.
pub(crate) struct StreamErrorMark(AtomicU8);

impl StreamErrorMark {
    const NONE: u8 = 0;
    const UNTIL_CALLBACK: u8 = 1;
    const UNTIL_REOPEN: u8 = 2;

    pub(crate) const fn new() -> Self {
        Self(AtomicU8::new(Self::NONE))
    }

    pub(crate) fn report(&self, kind: cpal::ErrorKind) {
        use cpal::ErrorKind;
        let mark = match kind {
            // cpal documents that the stream keeps running after these.
            ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied => return,
            // WASAPI reports a changed default device this way and keeps
            // calling back on the old one; only reopening follows the change.
            ErrorKind::StreamInvalidated => Self::UNTIL_REOPEN,
            _ => Self::UNTIL_CALLBACK,
        };
        self.0.fetch_max(mark, Ordering::Relaxed);
    }

    /// Call when a data callback starts, not when it ends: an error reported
    /// while it runs has not been survived yet.
    pub(crate) fn callback_started(&self) {
        let _ = self.0.compare_exchange(
            Self::UNTIL_CALLBACK,
            Self::NONE,
            Ordering::Relaxed,
            Ordering::Relaxed,
        );
    }

    pub(crate) fn is_set(&self) -> bool {
        self.0.load(Ordering::Relaxed) != Self::NONE
    }

    /// Call once the stream that reported the error is dropped.
    pub(crate) fn clear(&self) {
        self.0.store(Self::NONE, Ordering::Relaxed);
    }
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
    fn pause_right_after_resume_waits_for_the_callback_in_progress() {
        let fade_silent = AtomicBool::new(true); // left over from the previous pause
        let render = Mutex::new(());
        std::thread::scope(|scope| {
            let callback = render.lock().unwrap();
            let audio_thread = scope.spawn(|| fade_finished(&fade_silent, &render));
            std::thread::sleep(Duration::from_millis(20));
            fade_silent.store(false, Ordering::Release); // the resumed sound has not faded
            drop(callback);
            assert!(!audio_thread.join().unwrap());
        });

        fade_silent.store(true, Ordering::Release); // a later callback finished the fade
        assert!(fade_finished(&fade_silent, &render));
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

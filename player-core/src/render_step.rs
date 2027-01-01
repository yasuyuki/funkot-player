//! The device owns the outer guard. The pull and its hooks run synchronously
//! under one try-lock. Implementations must only render and record bounded facts.
use crate::audio_power::{FadeSignal, StreamErrorMark};
use crate::engine_observation::{EngineObservation, EngineSnapshot};
use crate::playback_diagnostics::PlaybackDiagnostics;
use crate::ports::driven::audio_out::CallbackProgress;
use crate::transport_fade::TransportFade;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc::SyncSender, Arc, Mutex};

pub trait RenderSource {
    type Events: Default;
    fn poll_events(&mut self, frames: usize) -> Self::Events;
    fn position(&self) -> u64;
    fn render(&mut self, out: &mut [f32]) -> usize;
    /// Auditions leave the main observation alone.
    fn main_snapshot(&self) -> Option<EngineSnapshot>;
}

pub struct Rendered<E> {
    pub events: E,
    pub start: u64,

    pub requested_pause: bool,
    pub already_silent: bool,
    pub finished: bool,
}

/// While the queue is full, retain the latest observation of each kind in
/// producer-owned storage. Later changes must not overtake this tail. The
/// consumer takes it under the render lock after draining the older events.
pub struct Overflow<E, const N: usize> {
    pending: [Option<E>; N],
}
impl<E, const N: usize> Default for Overflow<E, N> {
    fn default() -> Self {
        Self {
            pending: std::array::from_fn(|_| None),
        }
    }
}
impl<E, const N: usize> Overflow<E, N> {
    pub fn record(
        &mut self,
        tx: &SyncSender<E>,
        dropped: &AtomicU64,
        event: E,
        kind: impl Fn(&E) -> Option<usize>,
    ) {
        let event = if self.pending[0].is_none() {
            let Err(error) = tx.try_send(event) else {
                return;
            };
            match error {
                std::sync::mpsc::TrySendError::Full(e)
                | std::sync::mpsc::TrySendError::Disconnected(e) => e,
            }
        } else {
            event
        };
        dropped.fetch_add(1, Ordering::Relaxed);
        if let Some(key) = kind(&event) {
            let index = self
                .pending
                .iter()
                .position(|slot| slot.as_ref().is_none_or(|other| kind(other) == Some(key)))
                .expect("one slot per observation kind");
            self.pending[index] = None;
            self.pending[index..].rotate_left(1);
            let last = self
                .pending
                .iter()
                .position(Option::is_none)
                .unwrap_or(N - 1);
            self.pending[last] = Some(event);
        }
    }

    pub fn drain(&mut self) -> impl Iterator<Item = E> + use<E, N> {
        std::mem::take(self).pending.into_iter().flatten()
    }
}

pub fn record_event<E>(events: &SyncSender<E>, dropped: &AtomicU64, event: E) {
    if events.try_send(event).is_err() {
        dropped.fetch_add(1, Ordering::Relaxed);
    }
}

/// The virtual device can process a logical pull in smaller blocks. Account
/// for the entire pull on contention and silence the device's output buffer.
pub fn try_render<'a, T>(
    render: &'a Mutex<T>,
    diagnostics: &PlaybackDiagnostics,
    frames: u64,
    output: &mut [f32],
) -> Option<std::sync::MutexGuard<'a, T>> {
    match render.try_lock() {
        Ok(state) => Some(state),
        Err(_) => {
            diagnostics.record_render_lock_miss(frames);
            output.fill(0.0);
            None
        }
    }
}

pub struct RenderStep<'a> {
    fade: TransportFade,
    signal: &'a FadeSignal,
    paused: Arc<AtomicBool>,
    observation: Arc<EngineObservation>,
    diagnostics: Arc<PlaybackDiagnostics>,
}

impl<'a> RenderStep<'a> {
    pub fn new(
        sample_rate: u32,
        signal: &'a FadeSignal,
        paused: Arc<AtomicBool>,
        observation: Arc<EngineObservation>,
        diagnostics: Arc<PlaybackDiagnostics>,
    ) -> Self {
        Self {
            fade: TransportFade::new(sample_rate),
            signal,
            paused,
            observation,
            diagnostics,
        }
    }

    pub fn begin(errors: &StreamErrorMark, ticks: &AtomicU64) -> CallbackProgress {
        errors.callback_started();
        CallbackProgress(ticks.fetch_add(1, Ordering::Relaxed).wrapping_add(1))
    }

    /// False means contention. No source hook runs in that case.
    pub fn pull<T: RenderSource>(
        &mut self,
        render: &Mutex<T>,
        out: &mut [f32],
        record: impl FnOnce(&mut T, &mut [f32], Rendered<T::Events>),
    ) -> bool {
        let Some(mut state) = try_render(render, &self.diagnostics, (out.len() / 2) as u64, out)
        else {
            return false;
        };
        let generation = self.signal.generation();
        let paused = &self.paused;
        let requested_pause = paused.load(Ordering::Relaxed);
        let start = state.position();
        let already_silent = requested_pause && self.fade.is_silent();
        let frames = self
            .fade
            .render(out, requested_pause, |out| state.render(out));
        let mut finished = false;
        let mut events = T::Events::default();
        if !already_silent {
            events = state.poll_events(frames);
            if let Some(snapshot) = state.main_snapshot() {
                self.observation
                    .publish(snapshot.current, snapshot.finished);
                finished = snapshot.finished;
                if finished {
                    paused.store(true, Ordering::Relaxed);
                    self.fade.silence();
                }
            }
        }
        record(
            &mut state,
            out,
            Rendered {
                start,
                events,
                requested_pause,
                already_silent,
                finished,
            },
        );
        self.signal.publish(
            generation,
            paused.load(Ordering::Relaxed) && self.fade.is_silent(),
        );
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::driven::audio_out::StreamError::*;

    #[test]
    fn callback_progress_clears_only_recoverable_errors() {
        let errors = StreamErrorMark::new();
        let ticks = AtomicU64::new(0);
        for kind in [Xrun, DeviceChanged, RealtimeDenied] {
            errors.report(kind);
            assert!(!errors.is_set());
        }
        errors.report(Other);
        assert!(errors.is_set());
        assert_eq!(RenderStep::begin(&errors, &ticks), CallbackProgress(1));
        assert!(!errors.is_set());
        errors.report(StreamInvalidated);
        errors.report(Other);
        assert_eq!(RenderStep::begin(&errors, &ticks), CallbackProgress(2));
        assert!(errors.is_set());
        errors.clear();
        assert!(!errors.is_set());
    }

    #[test]
    fn overflow_keeps_the_latest_changes_in_order_until_drained() {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let dropped = AtomicU64::new(0);
        let mut overflow = Overflow::<usize, 3>::default();
        let mut record = |event| overflow.record(&tx, &dropped, event, |n| Some(n % 3));
        record(0);
        record(1);
        record(2);
        assert_eq!(rx.recv(), Ok(0));
        record(4);
        record(3);
        record(5);
        assert!(rx.try_recv().is_err());
        assert_eq!(overflow.drain().collect::<Vec<_>>(), [4, 3, 5]);
        assert_eq!(dropped.load(Ordering::Relaxed), 5);
        overflow.record(&tx, &dropped, 6, |_| Some(0));
        assert_eq!(rx.recv(), Ok(6));
    }

    #[test]
    fn overflow_counts_every_dropped_event() {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let dropped = AtomicU64::new(0);
        for event in 0..3 {
            record_event(&tx, &dropped, event);
        }
        assert_eq!(dropped.load(Ordering::Relaxed), 2);
        assert_eq!(rx.try_recv(), Ok(0));
    }
}

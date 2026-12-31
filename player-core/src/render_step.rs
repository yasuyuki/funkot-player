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

//! The labeling mode: for judging many tracks quickly, each one plays only its beginning.
//! The mode is fixed when playback starts, and a change applies to the next start.
use serde::Serialize;
use std::sync::atomic::{AtomicU8, Ordering};

const HEAD_SECS: f64 = 20.0;

/// How one start sets up the engine.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct StartSettings {
    /// Play only this much of each track.
    pub head_only_secs: Option<f64>,
    /// Keep the audio of earlier tracks.
    pub retain_history: bool,
    /// Show that the first track is being prepared. The short beginning needs no such wait.
    pub first_track_preparing: bool,
}

impl StartSettings {
    pub fn new(labeling: bool) -> Self {
        Self {
            head_only_secs: labeling.then_some(HEAD_SECS),
            retain_history: labeling,
            first_track_preparing: !labeling,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct LabelingMode {
    /// The mode of the current start, or None before one.
    pub active: Option<bool>,
    /// The mode that the next start will use.
    pub next: bool,
}

const NEXT: u8 = 1;
const ACTIVE: u8 = 2;
const STARTED: u8 = 4;

/// Both modes in one word, so that an observer never mixes two moments.
#[derive(Default)]
pub(crate) struct LabelingState(AtomicU8);

impl LabelingState {
    pub(crate) fn observe(&self) -> LabelingMode {
        let bits = self.0.load(Ordering::Acquire);
        LabelingMode {
            active: (bits & STARTED != 0).then_some(bits & ACTIVE != 0),
            next: bits & NEXT != 0,
        }
    }
    pub(crate) fn set_next(&self, next: bool) {
        if next {
            self.0.fetch_or(NEXT, Ordering::AcqRel);
        } else {
            self.0.fetch_and(!NEXT, Ordering::AcqRel);
        }
    }
    pub(crate) fn start(&self) -> bool {
        let before = self.0.update(Ordering::AcqRel, Ordering::Acquire, |bits| {
            (bits & NEXT) | STARTED | if bits & NEXT != 0 { ACTIVE } else { 0 }
        });
        before & NEXT != 0
    }
    pub(crate) fn stop(&self) {
        self.0.fetch_and(NEXT, Ordering::AcqRel);
    }
}

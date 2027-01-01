//! Per-player control state. The callback never waits for a command lock.
use crate::audio_power::{self, FadeSignal, OutputStreamState, StreamWake};
use crate::labeling::{LabelingMode, LabelingState, StartSettings};
use crate::now_playing::NowPlaying;
use crate::ports::driven::{core_engine::CoreEngine, media_session::FocusEvent};
use crate::ports::driving::observation::Observation;
use crate::store;
use serde::Serialize;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering},
    Mutex,
};

use std::{path::PathBuf, time::Instant};
#[derive(Default)]
pub struct AuditionSession {
    interrupted_during_prepare: bool,
    pub pair: Option<(PathBuf, PathBuf)>,
    pub parked_now: Option<PathBuf>,
    pub parked_previous: Option<PathBuf>,
    pub parked_in_progress: Option<(PathBuf, PathBuf, Origin, u64, u64)>,
    pub parked_now_started_frames: Option<u64>,
    pub parked_now_entry_frame_out: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Origin {
    Automatic,
    Manual,
    Audition,
}

pub struct CompletedTransition {
    pub from: PathBuf,
    pub to: PathBuf,
    pub origin: Origin,
    pub at: Instant,
}

#[derive(Default)]
pub struct NowTracker {
    pub now: Option<PathBuf>,
    pub previous: Option<PathBuf>,
    pub in_progress: Option<(PathBuf, PathBuf, Origin, u64, u64)>,
    pub last_transition: Option<CompletedTransition>,
    pub now_started_frames: Option<u64>,
    pub now_entry_frame_out: u64,
}

impl NowTracker {
    pub const fn new() -> Self {
        Self {
            now: None,
            previous: None,
            in_progress: None,
            last_transition: None,
            now_started_frames: None,
            now_entry_frame_out: 0,
        }
    }

    pub fn on_transition_started(
        &mut self,
        from: PathBuf,
        to: PathBuf,
        origin: Origin,
        at_frames: u64,
        entry_frame_out: u64,
    ) {
        if let Some((old_from, old_to, _, stamp, entry)) = self.in_progress.take() {
            self.previous = Some(old_from);
            self.now = Some(old_to);
            self.now_started_frames = Some(stamp);
            self.now_entry_frame_out = entry;
        }
        // Overflow can coalesce A -> B and B -> C into just B -> C.
        // The source is authoritative, but B's start stamp was lost.
        if self.now.as_ref() != Some(&from) {
            self.previous = self.now.replace(from.clone());
            self.now_started_frames = None;
            self.now_entry_frame_out = 0;
        }
        self.in_progress = Some((from, to, origin, at_frames, entry_frame_out));
    }

    pub fn on_track_started(&mut self, path: PathBuf, at_frames: u64, entry_frame_out: u64) {
        if self.in_progress.is_none() {
            self.now = Some(path);
            self.now_started_frames = Some(at_frames);
            self.now_entry_frame_out = entry_frame_out;
        }
    }

    pub fn on_transition_ended(&mut self) -> Option<(PathBuf, PathBuf, Origin)> {
        let (from, to, origin, stamp, entry) = self.in_progress.take()?;
        self.previous = Some(from.clone());
        self.now = Some(to.clone());
        self.now_started_frames = Some(stamp);
        self.now_entry_frame_out = entry;
        if origin == Origin::Automatic && from != to {
            self.last_transition = Some(CompletedTransition {
                from: from.clone(),
                to: to.clone(),
                origin,
                at: Instant::now(),
            });
        }
        Some((from, to, origin))
    }
}

const STUCK_SECS_BEFORE_LOST: u32 = 3;

/// Turns "is the cpal data callback still being invoked at all" into a UI
/// phase decision.
///
/// This exists for exactly the failure `StallWatch` cannot see: when the
/// output device disconnects (e.g. a Bluetooth speaker drops), cpal's AAudio
/// host on Android stops calling the data callback — not "produces silence",
/// *stops running*. `StallWatch` lives inside that same callback, so it cannot
/// report anything once the callback itself is gone; only an outside observer
/// comparing `callback_ticks` against its own clock can notice. `audio_thread`
/// then drops the stream and retries reopen.
///
/// Like `StallWatch`, this is a pure state machine with no channel, lock, or
/// clock of its own, so it can be driven and tested without any of those —
/// the caller (`audio_thread`'s idle loop) supplies both the current tick
/// count and its own once-a-second cadence.
pub struct CallbackWatch {
    last_ticks: u64,
    stuck_secs: u32,
}

impl CallbackWatch {
    pub fn new(ticks: u64) -> Self {
        Self {
            last_ticks: ticks,
            stuck_secs: 0,
        }
    }

    /// Call once a second with the current value of `callback_ticks` and
    /// whether the stream's error callback has fired since the last stream
    /// (re)start. Returns whether the callback should be reported lost.
    ///
    /// `error_seen` alone never reports a loss: if `ticks` is still moving the
    /// stream is plainly still alive (cpal can call the error callback for
    /// conditions it recovers from on its own), and a false "disconnected"
    /// would be worse than staying silent about a hiccup that already passed.
    /// It only shortens how long a genuine stall has to run before it is
    /// reported, from `STUCK_SECS_BEFORE_LOST` seconds down to one.
    pub fn observe(&mut self, ticks: u64, error_seen: bool) -> bool {
        if ticks != self.last_ticks {
            self.last_ticks = ticks;
            self.stuck_secs = 0;
            return false;
        }
        self.stuck_secs += 1;
        error_seen || self.stuck_secs >= STUCK_SECS_BEFORE_LOST
    }
}

/// A suspended stream runs no callback, so there only an error tells a loss.
pub fn output_lost(
    state: audio_power::OutputStreamState,
    watch: &mut CallbackWatch,
    ticks: u64,
    error_seen: bool,
) -> bool {
    match state {
        audio_power::OutputStreamState::SuspendedPaused => error_seen,
        audio_power::OutputStreamState::Running => watch.observe(ticks, error_seen),
    }
}

pub const REOPEN_COOLDOWN: std::time::Duration = std::time::Duration::from_secs(2);
pub const ALREADY_STARTED: &str = "already started";
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Intent {
    Ended,
    Playing,
    UserPaused,
    InterruptedPaused,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Supply {
    Idle,
    Starting,
    Ready,
    Stalled,
    Failed,
    /// The last published pause remains visible until a callback reports supply.
    Paused,
}
pub enum PauseRequest {
    Toggle,
    Set(bool),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Output {
    Running,
    SuspendedPaused,
    Reopening,
    Lost,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Audition {
    Idle,
    Auditioning,
}
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Snapshot {
    pub intent: Intent,
    pub supply: Supply,
    pub output: Output,
    pub audition: Audition,
    pub phase: Phase,
    pub resume_owed: bool,
    pub pause_reason: Option<&'static str>,
}

impl Snapshot {
    fn project(&self) -> Phase {
        match (self.supply, self.output, self.intent) {
            (Supply::Idle, ..) => Phase::Idle,
            (Supply::Failed, ..) => Phase::Failed,
            (_, Output::Lost, _) => Phase::Disconnected,
            (Supply::Paused, ..) => Phase::Paused,
            (Supply::Starting, ..) => Phase::Starting,
            (_, _, Intent::UserPaused | Intent::InterruptedPaused | Intent::Ended)
                if self.audition == Audition::Idle =>
            {
                Phase::Paused
            }
            (Supply::Stalled, ..) => Phase::Stalled,
            _ => Phase::Playing,
        }
    }
    // All four axes fit into one atomic word. A listener
    // pause must not overwrite a concurrent Failed or Disconnected (#162).
    fn pack(self) -> u8 {
        self.intent as u8
            | (self.supply as u8) << 2
            | (self.output as u8) << 5
            | (self.audition as u8) << 7
    }
    fn unpack(bits: u8) -> Self {
        let intent = match bits & 3 {
            1 => Intent::Playing,
            2 => Intent::UserPaused,
            3 => Intent::InterruptedPaused,
            _ => Intent::Ended,
        };
        let mut s = Self {
            intent,
            supply: match (bits >> 2) & 7 {
                1 => Supply::Starting,
                2 => Supply::Ready,
                3 => Supply::Stalled,
                4 => Supply::Failed,
                5 => Supply::Paused,
                _ => Supply::Idle,
            },
            output: match (bits >> 5) & 3 {
                1 => Output::SuspendedPaused,
                2 => Output::Reopening,
                3 => Output::Lost,
                _ => Output::Running,
            },
            audition: if bits & 128 != 0 {
                Audition::Auditioning
            } else {
                Audition::Idle
            },
            phase: Phase::Idle,
            resume_owed: intent == Intent::InterruptedPaused,
            pause_reason: match intent {
                Intent::UserPaused => Some("user"),
                Intent::InterruptedPaused => Some("interruption"),
                _ => None,
            },
        };
        s.phase = s.project();
        s
    }
}
impl Observation for ControlCore {
    fn snapshot(&self) -> Snapshot {
        Snapshot::unpack(self.axes.load(Ordering::Acquire))
    }
    /// Under this lock the track cannot change, no audition can end and no preparation can begin
    /// or end, so everything read here holds at the moment when the axes are read.
    fn now_playing(&self) -> NowPlaying {
        let now = self.now.lock().unwrap_or_else(|e| e.into_inner());
        let state = self.snapshot();
        if state.audition == Audition::Auditioning
            || self.audition_preparing.load(Ordering::Acquire)
        {
            return NowPlaying::default();
        }
        NowPlaying {
            playing: now.now.is_some() && state.phase == Phase::Playing,
            track: now.now.clone(),
        }
    }
    fn labeling_mode(&self) -> LabelingMode {
        self.labeling.observe()
    }
}
#[derive(Debug, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Phase {
    Idle = 0,
    Starting = 1,
    Playing = 2,
    Paused = 3,
    Stalled = 4,
    Failed = 5,
    Disconnected = 6,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
        match self {
            Phase::Idle => "idle",
            Phase::Starting => "starting",
            Phase::Playing => "playing",
            Phase::Paused => "paused",
            Phase::Stalled => "stalled",
            Phase::Failed => "failed",
            Phase::Disconnected => "disconnected",
        }
    }

    pub fn from_u8(v: u8) -> Phase {
        match v {
            1 => Phase::Starting,
            2 => Phase::Playing,
            3 => Phase::Paused,
            4 => Phase::Stalled,
            5 => Phase::Failed,
            6 => Phase::Disconnected,
            _ => Phase::Idle,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ManualNextPress {
    /// An earlier Next is still pending or in flight; this press adds nothing.
    Ignored,
    Sent,
    /// Accepted, but the next track is not ready; a waiter must dispatch it.
    Waiting,
}

pub fn manual_next_owns_analysis(pending: bool, in_flight: bool) -> bool {
    pending || in_flight
}

pub fn manual_next_completed(expected: usize, current: Option<usize>, finished: bool) -> bool {
    finished || current != Some(expected)
}

pub trait NextPlayback {
    type Render: CoreEngine;
    fn render(&self) -> &Mutex<Self::Render>;
    fn current(&self) -> Option<usize>;
    fn paused(&self) -> bool;
    fn paused_by_user(&self, render: &Self::Render) -> bool;
    fn publish_paused_engine(&self, render: &mut Self::Render);
    fn end_transition(&self, render: &mut Self::Render);
    fn send_next(&self) -> Result<(), std::sync::mpsc::TrySendError<()>>;
}
pub enum PlaybackChange {
    Started {
        path: PathBuf,
        entry: u64,
    },
    Transition {
        from: PathBuf,
        to: PathBuf,
        origin: Origin,
        entry: u64,
    },
    TransitionEnded,
}
pub struct PlaybackEffect {
    pub changed: bool,
    pub heard: Option<PathBuf>,
    pub completed: Option<(PathBuf, PathBuf, Origin)>,
}
pub fn is_stale_audition_event(audition: bool, auditioning: bool) -> bool {
    audition && !auditioning
}

pub struct ControlCore {
    pub now: Mutex<NowTracker>,
    pub audition_session: Mutex<AuditionSession>,
    axes: AtomicU8,
    labeling: LabelingState,
    pub started: Mutex<bool>,
    pub wake: StreamWake,
    pub fade: FadeSignal,
    pub folder_pos: AtomicUsize,
    pub folder_len: AtomicUsize,

    pub audition_preparing: AtomicBool,
    pub audition_lock: Mutex<()>,
    pub session: Mutex<store::Session>,
    progress_save: Mutex<store::ProgressSave>,
    pub events_dropped: AtomicU64,
    pub callback_ticks: AtomicU64,
    pub main_frames: AtomicU64,
    pub next_prepared: AtomicBool,
    pub first_track_preparing: AtomicBool,
    pub yield_for_loader: AtomicBool,
    pub frames_until_transition: AtomicU64,
    pub stream_error_seen: audio_power::StreamErrorMark,
    pub library_analysis_busy: AtomicUsize,
    pub manual_next_pending: AtomicBool,
    pub manual_next_in_flight: AtomicBool,
    pub manual_next_expected_index: AtomicUsize,
    pub manual_next_request_lock: Mutex<()>,
}
impl Default for ControlCore {
    fn default() -> Self {
        Self::new()
    }
}
impl ControlCore {
    pub fn new() -> Self {
        Self {
            axes: AtomicU8::new(0),
            labeling: LabelingState::default(),
            now: Mutex::default(),
            audition_session: Mutex::default(),
            started: Mutex::new(false),
            wake: StreamWake::new(),
            fade: FadeSignal::new(),
            folder_pos: AtomicUsize::new(0),
            folder_len: AtomicUsize::new(0),

            audition_preparing: AtomicBool::new(false),
            audition_lock: Mutex::new(()),
            session: Mutex::new(store::Session::new()),
            progress_save: Mutex::default(),
            events_dropped: AtomicU64::new(0),
            callback_ticks: AtomicU64::new(0),
            main_frames: AtomicU64::new(0),
            next_prepared: AtomicBool::new(false),
            first_track_preparing: AtomicBool::new(false),
            yield_for_loader: AtomicBool::new(false),
            frames_until_transition: AtomicU64::new(u64::MAX),
            stream_error_seen: audio_power::StreamErrorMark::new(),
            library_analysis_busy: AtomicUsize::new(0),
            manual_next_pending: AtomicBool::new(false),
            manual_next_in_flight: AtomicBool::new(false),
            manual_next_expected_index: AtomicUsize::new(0),
            manual_next_request_lock: Mutex::new(()),
        }
    }
    /// The host serializes save attempts. Never retain an obsolete snapshot
    /// for retry: a pause or a reservation may have changed since the failure.
    pub fn record_progress_save(&self, outcome: store::ProgressSave) {
        *self.progress_save.lock().unwrap_or_else(|e| e.into_inner()) = outcome;
    }

    pub fn progress_save(&self) -> store::ProgressSave {
        self.progress_save
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Fold a callback event while holding the same lock used to park and
    /// restore the main title. The host performs I/O only after we release it.
    pub fn apply_event(&self, audition: bool, change: PlaybackChange) -> Option<PlaybackEffect> {
        let stamp = self.main_frames.load(Ordering::Relaxed);
        let mut now = self.now.lock().unwrap_or_else(|e| e.into_inner());
        if is_stale_audition_event(audition, self.auditioning()) {
            return None;
        }
        let before = now.now.clone();
        let end = matches!(change, PlaybackChange::TransitionEnded);
        let completed = match change {
            PlaybackChange::Started { path, entry } => {
                now.on_track_started(path, stamp, entry);
                None
            }
            PlaybackChange::Transition {
                from,
                to,
                origin,
                entry,
            } => {
                now.on_transition_started(from, to, origin, stamp, entry);
                None
            }
            PlaybackChange::TransitionEnded => now.on_transition_ended(),
        };
        let changed = now.now != before;
        let audible = if end { completed.is_some() } else { changed };
        let heard = if !audition && audible {
            now.now.clone()
        } else {
            None
        };
        Some(PlaybackEffect {
            changed,
            heard,
            completed,
        })
    }
    pub fn begin_start(&self) -> Result<std::sync::MutexGuard<'_, bool>, String> {
        let started = self.started.lock().unwrap_or_else(|e| e.into_inner());
        if *started {
            return Err(ALREADY_STARTED.into());
        }
        Ok(started)
    }
    fn update(&self, change: impl Fn(&mut Snapshot)) {
        self.axes
            .update(Ordering::AcqRel, Ordering::Acquire, |bits| {
                let mut state = Snapshot::unpack(bits);
                change(&mut state);
                state.pack()
            });
    }
    /// Tell the core the saved setting. It applies to the next start, and only where the
    /// platform offers the mode.
    pub fn set_next_labeling_mode(&self, setting: bool, available: bool) {
        self.labeling.set_next(setting && available);
    }
    /// Fix the mode of the playback that starts now.
    pub fn start_labeling_mode(&self) -> StartSettings {
        let settings = StartSettings::new(self.labeling.start());
        self.first_track_preparing
            .store(settings.first_track_preparing, Ordering::Relaxed);
        settings
    }
    pub fn set_phase(&self, p: Phase) {
        self.publish_phase(p, false)
    }
    pub fn publish_phase(&self, p: Phase, finished: bool) {
        if p == Phase::Idle {
            self.labeling.stop();
        }
        self.update(|s| match p {
            Phase::Idle => *s = Snapshot::unpack(0),
            Phase::Starting => {
                s.output = Output::Running;
                s.supply = Supply::Starting;
                s.intent = Intent::Playing;
            }
            Phase::Failed => s.supply = Supply::Failed,
            Phase::Disconnected => s.output = Output::Lost,
            Phase::Paused => {
                // A silent pull can be a temporary audition mute, even one
                // published after rollback. Only transport owns pause intent.
                s.supply = Supply::Paused;
                if finished {
                    s.intent = Intent::Ended;
                }
                s.output = Output::Running;
            }
            Phase::Playing | Phase::Stalled => {
                s.supply = if p == Phase::Playing {
                    Supply::Ready
                } else {
                    Supply::Stalled
                };
                s.output = Output::Running;
                if s.audition == Audition::Idle {
                    s.intent = Intent::Playing;
                }
            }
        });
    }
    pub fn phase(&self) -> Phase {
        self.snapshot().phase
    }
    pub fn record_pause_change(&self, now_paused: bool) {
        self.fade.invalidate();
        self.update(|s| {
            s.intent = if now_paused {
                Intent::UserPaused
            } else {
                Intent::Playing
            };
            // A focus interruption can project Paused before any paused callback.
            // A listener play still needs audio confirmation in that case.
            if (now_paused || s.phase == Phase::Paused)
                && !matches!(s.phase, Phase::Disconnected | Phase::Failed)
            {
                s.supply = Supply::Paused;
            }
        });
    }
    pub fn output_state(&self, state: OutputStreamState) {
        self.update(|s| {
            // Opening or waking a stream does not prove that callbacks resumed.
            if matches!(s.output, Output::Lost | Output::Reopening) {
                return;
            }
            s.output = match state {
                OutputStreamState::Running => Output::Running,
                OutputStreamState::SuspendedPaused => Output::SuspendedPaused,
            }
        });
    }
    /// A device may invoke the callback inside open. Never overwrite a
    /// successful callback with a later store when open returns.
    pub fn reopen<T, E>(&self, open: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        self.fade.invalidate();
        self.update(|s| {
            if s.output != Output::Lost {
                s.output = Output::Reopening;
            }
        });
        open().inspect_err(|_| self.set_phase(Phase::Disconnected))
    }
    /// The adapter serializes transport and audition installation with this
    /// operation. Restore the parked mix without ever starting it on a loss.
    pub fn focus(
        &self,
        event: FocusEvent,
        paused: &AtomicBool,
        remove_audition: impl FnOnce(),
    ) -> bool {
        use FocusEvent::*;
        let before = self.snapshot();
        let intrusion = matches!(
            event,
            InterruptionBegan | FocusLostPermanently | OutputBecameNoisy
        );
        let preparing = self.audition_preparing.load(Ordering::Acquire);
        let cancel_build = intrusion && preparing;
        if cancel_build {
            self.audition_session
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .interrupted_during_prepare = true;
        }
        let stop = intrusion && before.audition == Audition::Auditioning;
        let intent = match event {
            _ if stop || cancel_build => Intent::UserPaused,
            _ if before.audition == Audition::Auditioning => return false,
            InterruptionBegan if before.intent == Intent::Playing => Intent::InterruptedPaused,
            InterruptionEnded if before.resume_owed => Intent::Playing,
            ObservationLost | ObservationFailed if before.resume_owed => Intent::UserPaused,
            FocusLostPermanently | OutputBecameNoisy if before.intent != Intent::Ended => {
                Intent::UserPaused
            }
            _ => return false,
        };
        if !stop && !cancel_build && intent == before.intent {
            return false;
        }
        // Focus gain changes the listener's intent, but only the installer
        // (or rollback on failure) may release the temporary decode mute.
        let pause = preparing || intent != Intent::Playing;
        let changed = paused.swap(pause, Ordering::AcqRel) != pause;
        if stop {
            self.restore_mix(intent);
            remove_audition();
        } else {
            self.update(|s| s.intent = intent);
        }
        if stop || changed || cancel_build {
            self.fade.invalidate();
            self.wake.notify();
        }
        true
    }
    /// A temporary decode mute must not abandon focus or persist as a pause.
    pub fn listener_paused(&self, paused: &AtomicBool) -> bool {
        paused.load(Ordering::Acquire)
            && !(self.audition_preparing.load(Ordering::Acquire)
                && self.snapshot().intent == Intent::Playing)
    }
    pub fn report_stream_error(&self, error: crate::ports::driven::audio_out::StreamError) {
        self.stream_error_seen.report(error);
        if self.dormant_error() {
            self.wake.notify();
        }
    }
    pub fn dormant_error(&self) -> bool {
        self.snapshot().output == Output::SuspendedPaused && self.stream_error_seen.is_set()
    }
    pub fn want_suspend(&self, paused: bool, silent: bool, capture: bool) -> bool {
        audio_power::should_suspend_stream(
            paused,
            silent,
            self.auditioning(),
            self.audition_preparing.load(Ordering::Relaxed),
            capture,
        )
    }
    pub fn set_fade_silent(&self, silent: bool) {
        if silent {
            self.fade.publish(self.fade.generation(), true)
        } else {
            self.fade.invalidate()
        }
    }
    /// The lock keeps `now_playing` from mixing two moments.
    fn set_audition_preparing(&self, preparing: bool) {
        let _now = self.now.lock().unwrap_or_else(|e| e.into_inner());
        self.audition_preparing.store(preparing, Ordering::Release);
    }
    pub fn prepare_audition<E>(
        &self,
        transport: std::sync::MutexGuard<'_, ()>,
        paused: &AtomicBool,
        build: impl FnOnce() -> Result<E, String>,
        install: impl FnOnce(E) -> Result<(), String>,
    ) -> Result<(), String> {
        self.set_audition_preparing(true);
        let before_intent = self.snapshot().intent;
        let before = paused.swap(true, Ordering::AcqRel);
        // Preparation still excludes other commands. OS facts must not wait
        // for decoding, and a cancelled build must never unmute the mix.
        drop(transport);
        let built = build();
        let _transport = self.audition_lock.lock().unwrap_or_else(|e| e.into_inner());
        let interrupted = std::mem::take(
            &mut self
                .audition_session
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .interrupted_during_prepare,
        );
        let result = if interrupted {
            Err("audition interrupted".into())
        } else {
            built.and_then(install)
        };
        if result.is_err() && !interrupted {
            let intent = self.snapshot().intent;
            if intent == before_intent {
                paused.store(before, Ordering::Relaxed);
            } else {
                self.fade.invalidate();
                paused.store(intent != Intent::Playing, Ordering::Release);
            }
        }
        self.set_audition_preparing(false);
        if result.is_err() {
            self.wake.notify();
        }
        result
    }
    pub fn press_manual_next(
        &self,
        playback: &impl NextPlayback,
    ) -> Result<ManualNextPress, String> {
        let _request = self
            .manual_next_request_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if manual_next_owns_analysis(
            self.manual_next_pending.load(Ordering::Acquire),
            self.manual_next_in_flight.load(Ordering::Acquire),
        ) {
            return Ok(ManualNextPress::Ignored);
        }
        let current = playback.current().ok_or("current track not ready")?;
        self.manual_next_expected_index
            .store(current, Ordering::Release);
        self.manual_next_pending.store(true, Ordering::Release);
        drop(_request);
        let try_now = self.next_dispatch_ready() || playback.paused();
        if try_now && self.dispatch_manual_next(playback)? {
            return Ok(ManualNextPress::Sent);
        }
        Ok(ManualNextPress::Waiting)
    }

    /// Called with the render lock held, right after the engine discarded every
    /// queued and accepted navigation (`commit_future_update`, `revoke_next`).
    /// A sent Next is gone, so it must no longer block the next press. The engine
    /// no longer has the next track it had, so a press must wait for the callback
    /// to publish one again; that callback drains the channel first.
    pub fn forget_discarded_manual_next(&self) {
        self.next_prepared.store(false, Ordering::SeqCst);
        self.manual_next_in_flight.store(false, Ordering::SeqCst);
    }

    /// What one main-engine render leaves for the Next button: whether a next
    /// track is ready, and whether a sent Next has resolved.
    pub fn publish_next_state(
        &self,
        next_ready: bool,
        finished: bool,
        current: Option<usize>,
    ) -> (bool, bool) {
        self.next_prepared.store(next_ready, Ordering::Relaxed);
        let expected = self.manual_next_expected_index.load(Ordering::Acquire);
        if manual_next_completed(expected, current, finished) {
            self.manual_next_pending.store(false, Ordering::Release);
            self.manual_next_in_flight.store(false, Ordering::Release);
        }
        (next_ready, finished)
    }

    pub fn next_dispatch_ready(&self) -> bool {
        self.next_prepared.load(Ordering::Acquire)
            && self.library_analysis_busy.load(Ordering::SeqCst) == 0
    }

    pub fn dispatch_manual_next(&self, playback: &impl NextPlayback) -> Result<bool, String> {
        use std::sync::mpsc::TrySendError;
        // The message names no track, so the track must not change between the
        // check and the send (#166). Tracks change, the callback clears the
        // flags and discards drain the channel only under the render lock.
        let mut render = playback.render().lock().unwrap_or_else(|e| e.into_inner());
        if !self.manual_next_pending.load(Ordering::Acquire) {
            return Ok(false);
        }
        if playback.paused_by_user(&render) {
            return Ok(self.switch_while_paused(playback, &mut render));
        }
        // The caller's readiness check may belong to an earlier press; the
        // analysis may have started decoding since.
        if self.library_analysis_busy.load(Ordering::SeqCst) != 0 {
            return Ok(false);
        }
        if !render.next_ready() {
            return Ok(false);
        }
        let expected = self.manual_next_expected_index.load(Ordering::Acquire);
        if render.current_index() != Some(expected) || render.finished() {
            self.manual_next_pending.store(false, Ordering::Release);
            return Ok(false);
        }
        self.manual_next_in_flight.store(true, Ordering::SeqCst);
        match playback.send_next() {
            Ok(()) => {
                self.manual_next_pending.store(false, Ordering::Release);
                Ok(true)
            }
            Err(error) => {
                self.manual_next_in_flight.store(false, Ordering::Release);
                match error {
                    TrySendError::Full(_) => Ok(false),
                    TrySendError::Disconnected(_) => {
                        self.manual_next_pending.store(false, Ordering::Release);
                        Err("navigation channel disconnected".into())
                    }
                }
            }
        }
    }

    /// Next while paused: the next track becomes the current one at once, with no
    /// transition, and playback stays paused (#171). Called with the render lock
    /// held. Returns false while the switch has to wait.
    pub fn switch_while_paused<P: NextPlayback>(
        &self,
        playback: &P,
        render: &mut P::Render,
    ) -> bool {
        // The callback is still fading the old track out.
        if self.fade.silent().is_none() {
            return false;
        }
        playback.publish_paused_engine(render);
        if !self.manual_next_pending.load(Ordering::Acquire) || !render.next_ready() {
            return false;
        }
        playback.end_transition(render);
        self.manual_next_in_flight.store(true, Ordering::SeqCst);
        self.manual_next_pending.store(false, Ordering::Release);
        render.jump_paused();
        // Two switches in one pause need two start stamps.
        self.main_frames.fetch_add(1, Ordering::Relaxed);
        playback.publish_paused_engine(render);
        true
    }
}

impl ControlCore {
    pub fn try_audition_lock(&self) -> Result<std::sync::MutexGuard<'_, ()>, String> {
        let guard = match self.audition_lock.try_lock() {
            Ok(guard) => guard,
            Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return Err("audition in progress".into()),
        };
        if self.audition_preparing.load(Ordering::Acquire) {
            return Err("audition in progress".into());
        }
        Ok(guard)
    }

    pub fn auditioning(&self) -> bool {
        self.snapshot().audition == Audition::Auditioning
    }
    pub fn set_auditioning(&self, active: bool) {
        self.update(|s| {
            s.audition = if active {
                Audition::Auditioning
            } else {
                Audition::Idle
            }
        });
    }
    pub fn park_audition(&self) {
        let first_install = !self.auditioning();
        if first_install {
            let mut now = self
                .now
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let mut session = self
                .audition_session
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            session.parked_now = now.now.clone();
            session.parked_previous = now.previous.clone();
            session.parked_in_progress = now.in_progress.clone();
            session.parked_now_started_frames = now.now_started_frames;
            session.parked_now_entry_frame_out = now.now_entry_frame_out;
            now.in_progress = None;
        }
        self.set_auditioning(true);
    }
    fn restore_mix(&self, intent: Intent) {
        {
            let mut now = self
                .now
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            self.update(|s| {
                s.audition = Audition::Idle;
                s.intent = intent;
            });
            let mut session = self
                .audition_session
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            now.now = session.parked_now.take();
            now.previous = session.parked_previous.take();
            now.in_progress = session.parked_in_progress.take();
            now.now_started_frames = session.parked_now_started_frames.take();
            now.now_entry_frame_out = session.parked_now_entry_frame_out;
        }
    }
    pub fn resume_autodj(
        &self,
        paused: &AtomicBool,
        restore: impl FnOnce(),
        notify: impl FnOnce(),
    ) {
        paused.store(true, Ordering::Relaxed);
        self.restore_mix(Intent::Playing);
        restore();
        self.record_pause_change(false);
        paused.store(false, Ordering::Relaxed);
        self.wake.notify();
        notify();
        let mut session = self.session.lock().unwrap_or_else(|e| e.into_inner());
        session.paused = false;
    }
    pub fn request_skip_next(
        &self,
        playback: &impl NextPlayback,
    ) -> Result<ManualNextPress, String> {
        if self.auditioning() || self.audition_preparing.load(Ordering::Relaxed) {
            return Err("skip is disabled while auditioning".into());
        }
        self.press_manual_next(playback)
    }
    /// The caller holds the audition lock and has admitted this press.
    /// Return the pause value to persist, or None for an idempotent press.
    pub fn change_pause(
        &self,
        paused: &AtomicBool,
        request: PauseRequest,
        resume_finished_engine_before_play: impl FnOnce(),
    ) -> Option<bool> {
        let now_paused = match request {
            PauseRequest::Toggle => {
                if paused.load(Ordering::Relaxed) {
                    resume_finished_engine_before_play();
                }
                !paused.fetch_xor(true, Ordering::Relaxed)
            }
            PauseRequest::Set(desired) => {
                let prior = paused.load(Ordering::Relaxed);
                if prior == desired {
                    // An explicit listener pause also cancels an owed resume.
                    if desired && self.snapshot().resume_owed {
                        self.record_pause_change(true);
                    }
                    return None;
                }
                if !desired {
                    resume_finished_engine_before_play();
                }
                let previous = paused.swap(desired, Ordering::Relaxed);
                if previous == desired {
                    return None;
                }
                desired
            }
        };
        self.record_pause_change(now_paused);
        Some(now_paused)
    }
}

#[cfg(test)]
mod characterization {
    use super::*;

    // Temporary CT (W1-04): retire only on product decision to retry without
    // restart or promotion of post-Failed Start to the TCK (T-05).
    #[test]
    fn failed_after_spawn_requires_restart() {
        let c = ControlCore::new();
        *c.begin_start().unwrap() = true;
        c.set_phase(Phase::Failed);
        assert_eq!(c.begin_start().unwrap_err(), "already started");
        assert!(ControlCore::new().begin_start().is_ok());
    }
}

#[cfg(test)]
mod observation_tests {
    use super::*;

    fn playing(track: &str) -> ControlCore {
        let core = ControlCore::new();
        core.set_phase(Phase::Starting);
        start(&core, false, track);
        core.set_phase(Phase::Playing);
        core
    }
    fn start(core: &ControlCore, audition: bool, track: &str) {
        let path = track.into();
        core.apply_event(audition, PlaybackChange::Started { path, entry: 0 });
    }
    fn heard(track: &str, playing: bool) -> NowPlaying {
        NowPlaying {
            track: Some(track.into()),
            playing,
        }
    }

    #[test]
    fn now_playing_is_empty_while_an_audition_is_prepared_or_plays() {
        for installs in [true, false] {
            let core = playing("main");
            assert_eq!(core.now_playing(), heard("main", true));
            let paused = AtomicBool::new(false);
            let transport = core.try_audition_lock().unwrap();
            let build = || {
                assert_eq!(core.now_playing(), NowPlaying::default());
                installs.then_some(()).ok_or("decode failed".to_string())
            };
            let install = |()| {
                core.park_audition();
                Ok(())
            };
            let _ = core.prepare_audition(transport, &paused, build, install);
            if installs {
                start(&core, true, "audition");
                assert_eq!(core.now_playing(), NowPlaying::default());
                core.resume_autodj(&paused, || {}, || {});
            }
            // A new callback confirms the sound.
            core.set_phase(Phase::Playing);
            assert_eq!(core.now_playing(), heard("main", true));
        }
    }

    #[test]
    fn now_playing_keeps_a_track_that_is_not_heard() {
        assert_eq!(ControlCore::new().now_playing(), NowPlaying::default());
        for phase in [
            Phase::Paused,
            Phase::Stalled,
            Phase::Disconnected,
            Phase::Failed,
        ] {
            let core = playing("main");
            core.set_phase(phase);
            assert_eq!(core.now_playing(), heard("main", false), "{phase:?}");
        }
    }

    #[test]
    fn now_playing_never_shows_the_audition_track_between_two_states() {
        let core = playing("main");
        let done = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for _ in 0..20_000 {
                    core.park_audition();
                    start(&core, true, "audition");
                    core.restore_mix(Intent::Playing);
                }
                done.store(true, Ordering::Release);
            });
            while !done.load(Ordering::Acquire) {
                let track = core.now_playing().track;
                assert!(track.is_none_or(|track| track.as_os_str() == "main"));
            }
        });
    }

    #[test]
    fn labeling_mode_is_fixed_at_the_start() {
        let core = ControlCore::new();
        let mode = |active, next| LabelingMode { active, next };
        assert_eq!(core.labeling_mode(), mode(None, false));
        core.set_next_labeling_mode(true, true);
        assert_eq!(core.labeling_mode(), mode(None, true));
        let settings = core.start_labeling_mode();
        assert_eq!(settings.head_only_secs, Some(20.0));
        assert!(settings.retain_history);
        assert!(!core.first_track_preparing.load(Ordering::Relaxed));
        core.set_phase(Phase::Starting);
        core.set_next_labeling_mode(false, true);
        assert_eq!(core.labeling_mode(), mode(Some(true), false));
        core.set_phase(Phase::Idle);
        assert_eq!(core.labeling_mode(), mode(None, false));
        assert_eq!(core.start_labeling_mode(), StartSettings::new(false));
        assert!(core.first_track_preparing.load(Ordering::Relaxed));
        assert_eq!(core.labeling_mode(), mode(Some(false), false));
    }

    #[test]
    fn labeling_mode_stays_off_where_it_is_not_available() {
        let core = ControlCore::new();
        core.set_next_labeling_mode(true, false);
        let settings = core.start_labeling_mode();
        assert_eq!(settings.head_only_secs, None);
        assert!(!settings.retain_history);
        assert_eq!(core.labeling_mode().active, Some(false));
    }
}

#[cfg(test)]
mod transport_tests {
    use super::*;
    #[test]
    fn starting_callback_clears_lost_output() {
        let core = ControlCore::new();
        core.set_phase(Phase::Starting);
        core.set_phase(Phase::Disconnected);
        core.set_phase(Phase::Starting);
        assert_eq!(core.phase(), Phase::Starting);
        assert_eq!(core.snapshot().output, Output::Running);
    }
    #[test]
    fn an_interruption_during_decode_prevents_install_and_resume() {
        let core = ControlCore::new();
        core.set_phase(Phase::Playing);
        let paused = AtomicBool::new(false);
        let result = core.prepare_audition(
            core.try_audition_lock().unwrap(),
            &paused,
            || {
                assert!(core.try_audition_lock().is_err());
                let _transport = core.audition_lock.try_lock().unwrap();
                assert!(core.focus(FocusEvent::InterruptionBegan, &paused, || unreachable!()));
                Ok(())
            },
            |_| panic!("interrupted engine installed"),
        );
        assert!(result.is_err());
        assert!(paused.load(Ordering::Acquire));
        assert!(!core.snapshot().resume_owed);
        assert!(core.try_audition_lock().is_ok());
    }

    #[test]
    fn call_ends_during_successful_audition_decode() {
        call_ends_during_decode(Ok(()));
    }

    #[test]
    fn call_ends_during_failed_audition_decode() {
        call_ends_during_decode(Err("decode failed".into()));
    }

    fn call_ends_during_decode(decoded: Result<(), String>) {
        let core = ControlCore::new();
        core.set_phase(Phase::Playing);
        let paused = AtomicBool::new(false);
        assert!(core.focus(FocusEvent::InterruptionBegan, &paused, || unreachable!()));
        core.set_phase(Phase::Paused);
        assert!(core.snapshot().resume_owed);
        let succeeds = decoded.is_ok();
        let result = core.prepare_audition(
            core.try_audition_lock().unwrap(),
            &paused,
            || {
                let _transport = core.audition_lock.try_lock().unwrap();
                assert!(core.focus(FocusEvent::InterruptionEnded, &paused, || unreachable!()));
                assert!(paused.load(Ordering::Acquire), "mix must stay muted");
                core.set_phase(Phase::Paused);
                assert_eq!(core.snapshot().intent, Intent::Playing);
                assert!(!core.snapshot().resume_owed);
                assert!(!core.listener_paused(&paused));
                decoded
            },
            |_| {
                assert!(paused.load(Ordering::Acquire));
                core.park_audition();
                paused.store(false, Ordering::Release);
                Ok(())
            },
        );
        assert_eq!(result.is_ok(), succeeds);
        assert_eq!(core.auditioning(), succeeds);
        assert!(!paused.load(Ordering::Acquire));
        // A callback that sampled the temporary mute can finish late.
        core.set_phase(Phase::Paused);
        assert_eq!(core.snapshot().intent, Intent::Playing);
        assert!(!core.snapshot().resume_owed);
        core.set_phase(Phase::Playing);
        assert_eq!(core.phase(), Phase::Playing);
    }

    #[test]
    fn overflow_recovers_the_current_track_during_the_next_transition() {
        let core = ControlCore::new();
        core.now
            .lock()
            .unwrap()
            .on_track_started("a".into(), 10, 20);
        let (tx, _rx) = std::sync::mpsc::sync_channel(0);
        let mut overflow = crate::render_step::Overflow::<_, 1>::default();
        let dropped = AtomicU64::new(0);
        for (from, to) in [("a", "b"), ("b", "c")] {
            let change = PlaybackChange::Transition {
                from: from.into(),
                to: to.into(),
                origin: Origin::Automatic,
                entry: 42,
            };
            overflow.record(&tx, &dropped, change, |_| Some(0));
        }
        let mut tail = overflow.drain();
        let effect = core.apply_event(false, tail.next().unwrap()).unwrap();
        assert!(tail.next().is_none());
        assert_eq!(effect.heard, Some("b".into()));
        {
            let now = core.now.lock().unwrap();
            assert_eq!(now.now, Some("b".into()));
            assert_eq!(now.previous, Some("a".into()));
            assert_eq!(now.now_started_frames, None);
            assert_eq!(now.now_entry_frame_out, 0);
        }
        core.apply_event(false, PlaybackChange::TransitionEnded);
        let now = core.now.lock().unwrap();
        assert_eq!(now.now, Some("c".into()));
        assert_eq!(now.previous, Some("b".into()));
        assert_eq!(now.now_entry_frame_out, 42);
    }

    #[test]
    fn a_dormant_error_wakes_the_waiter_even_before_it_parks() {
        use crate::ports::driven::audio_out::StreamError;
        for error in [StreamError::StreamInvalidated, StreamError::Other] {
            let core = ControlCore::new();
            core.output_state(OutputStreamState::SuspendedPaused);
            let seen = core.wake.current();
            core.report_stream_error(StreamError::Xrun);
            assert_eq!(core.wake.current(), seen);
            core.report_stream_error(error);
            assert_ne!(core.wake.current(), seen);
            assert!(core.dormant_error());
        }
    }

    #[test]
    fn reopening_waits_for_callback_and_does_not_clobber_an_early_callback() {
        let core = ControlCore::new();
        core.set_phase(Phase::Playing);
        core.set_phase(Phase::Disconnected);
        core.reopen(|| Ok::<_, ()>(())).unwrap();
        assert_eq!(core.phase(), Phase::Disconnected);
        core.output_state(OutputStreamState::Running);
        assert_eq!(core.phase(), Phase::Disconnected);
        core.set_phase(Phase::Paused);
        assert_eq!(core.phase(), Phase::Paused);
        core.set_phase(Phase::Disconnected);
        core.reopen(|| {
            core.set_phase(Phase::Starting);
            Ok::<_, ()>(())
        })
        .unwrap();
        assert_eq!(core.phase(), Phase::Starting);
        assert!(core.reopen(|| Err::<(), _>(())).is_err());
        assert_eq!(core.snapshot().output, Output::Lost);
    }
    #[test]
    fn explicit_play_during_interruption_waits_for_callback() {
        let core = ControlCore::new();
        core.set_phase(Phase::Playing);
        core.focus(
            FocusEvent::InterruptionBegan,
            &AtomicBool::new(false),
            || {},
        );
        assert_eq!(core.phase(), Phase::Paused);
        let paused = AtomicBool::new(true);
        core.change_pause(&paused, PauseRequest::Set(false), || {});
        assert!(!core.snapshot().resume_owed);
        assert_eq!(core.phase(), Phase::Paused);
        core.set_phase(Phase::Playing);
        assert_eq!(core.phase(), Phase::Playing);
    }
    #[test]
    fn play_and_toggle_wait_for_callback_before_changing_phase() {
        for initial in [Phase::Starting, Phase::Playing, Phase::Stalled] {
            for play in [PauseRequest::Toggle, PauseRequest::Set(false)] {
                let core = ControlCore::new();
                let paused = AtomicBool::new(false);
                core.set_phase(initial);
                assert_eq!(
                    core.change_pause(&paused, PauseRequest::Set(true), || unreachable!()),
                    Some(true)
                );
                assert_eq!(core.phase(), Phase::Paused);
                let mut resumed = false;
                assert_eq!(
                    core.change_pause(&paused, play, || resumed = true),
                    Some(false)
                );
                assert!(resumed);
                assert_eq!(core.snapshot().intent, Intent::Playing);
                assert_eq!(core.phase(), Phase::Paused);
                core.set_phase(initial);
                assert_eq!(core.phase(), initial);
            }
        }
    }
}

//! The wire endpoint supervises a disposable player. Only the supervisor
//! reports a crash, after killing and reaping the owner of the state.
use funkot_player_core::{
    control_core::{
        ControlCore, ManualNextPress, NextPlayback, PauseRequest, Phase, PlaybackChange, Snapshot,
    },
    current_track_api::Response,
    labeling::StartSettings,
    playback_diagnostics::PlaybackDiagnostics,
    ports::{
        driven::{
            audio_out::{AudioOut, OutputStreamState},
            core_engine::{CoreEngine, FutureUpdate},
            execution::Execution,
            media_files::MediaFiles,
            media_session::MediaSession,
            persistence::{FilePersistence, Persistence},
            time::Time,
        },
        driving::{
            observation::Observation,
            source_order::PlaybackSource,
            transport::{Action, Origin, Outcome, Transport},
        },
    },
    render_step::{try_render, Overflow, RenderStep},
    store::ProgressSave,
    wire::{Command, ControlRequest, EngineEvent, Fault},
};
use serde_json::{json, Value};
use std::{
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Mutex,
    },
};
#[path = "history.rs"]
mod history;
#[path = "library.rs"]
mod library;
#[path = "virtual_ports.rs"]
mod virtual_ports;
pub use history::hold_history_lock;
use virtual_ports::{Clock, Device, Fake, Store, Stream};

struct Worker {
    child: Child,
    output: BufReader<ChildStdout>,
}
impl Worker {
    fn spawn(dir: Option<&tempfile::TempDir>) -> io::Result<Self> {
        let mut command = std::process::Command::new(std::env::current_exe()?);
        if let Some(dir) = dir {
            command.env("FUNKOT_TCK_WORKDIR", dir.path());
        }
        let mut child = command
            .arg("--control-worker")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let output = BufReader::new(child.stdout.take().unwrap());
        Ok(Self { child, output })
    }
    fn exchange(&mut self, req: &ControlRequest) -> io::Result<Value> {
        let input = self.child.stdin.as_mut().unwrap();
        serde_json::to_writer(&mut *input, req)?;
        input.write_all(b"\n")?;
        input.flush()?;
        let mut line = String::new();
        self.output.read_line(&mut line)?;
        Ok(serde_json::from_str(&line)?)
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
#[derive(Default)]
pub struct Supervisor {
    worker: Option<Worker>,
    run: Option<String>,
    seq: u64,
    dir: Option<tempfile::TempDir>,
}
impl Supervisor {
    pub fn request(&mut self, r: ControlRequest, out: &mut impl Write) -> io::Result<()> {
        if self.run.get_or_insert_with(|| r.run_id.clone()) != &r.run_id {
            serde_json::to_writer(
                out,
                &json!({"type":"res","id":r.id,"ok":false,"error":{"code":"invalid_request","message":"run_id changed"}}),
            )?;
            return Ok(());
        }
        if self.worker.is_none() {
            if std::env::var_os("FUNKOT_TCK_WORKDIR").is_none() {
                self.dir = Some(tempfile::tempdir()?);
            }
            self.worker = Some(Worker::spawn(self.dir.as_ref())?);
        }
        let crash = matches!(r.command, Command::CrashRestart {});
        if crash {
            let mut old = self.worker.take().unwrap();
            old.child.kill()?;
            old.child.wait()?;
            self.worker = Some(Worker::spawn(self.dir.as_ref())?);
        }
        // Exclusive access spans command execution, observation and numbering.
        // No request or timer can mutate the worker outside this section.
        let mut result = self.worker.as_mut().unwrap().exchange(&r)?;
        if crash {
            result["actor"] = json!("process");
            result["outcome"] = json!("crashed");
        }
        let cmd = serde_json::to_value(&r.command)?;
        let op = cmd.get("action").unwrap_or(&cmd["kind"]);
        self.seq += 1;
        let trace = json!({"v":1,"seq":self.seq,"run_id":r.run_id,"actor":result["actor"],"ev":result["outcome"],"op":op,"data":{"command":cmd,"snapshot":result["snapshot"],"dropped":result["dropped"],"error":result["error"]}});
        serde_json::to_writer(
            &mut *out,
            &json!({"type":"event","ev":"trace","data":trace}),
        )?;
        out.write_all(b"\n")?;
        serde_json::to_writer(
            out,
            &json!({"type":"res","id":r.id,"ok":true,"snapshot":result["snapshot"],"outcome":result["outcome"],"dropped":result["dropped"],"error":result["error"]}),
        )?;
        Ok(())
    }
}
const STATE: &str = "control.json";
const RETRY: u64 = 1;
struct Player<'a> {
    history: history::Fixture,
    library: library::Fixture<'a>,
    core: &'a ControlCore,
    main: Mutex<Fake>,
    audition: Option<Fake>,
    pending_audition: bool,
    paused: AtomicBool,
    has_pair: bool,
    watch: funkot_player_core::control_core::CallbackWatch,
    next_watch: u64,
    clock: Clock,
    device: Device,
    diagnostics: PlaybackDiagnostics,
    silent: bool,
    stream: Option<Stream>,
    store: Store,
    dir: PathBuf,
    nav: AtomicBool,
    source: u64,
    plays: u64,
    labeling: bool,
    start_settings: Option<StartSettings>,
}
impl NextPlayback for Player<'_> {
    type Render = Fake;
    fn render(&self) -> &Mutex<Fake> {
        &self.main
    }
    fn current(&self) -> Option<usize> {
        self.main.lock().unwrap().current_index()
    }
    fn paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }
    fn paused_by_user(&self, _: &Fake) -> bool {
        self.paused() && self.audition.is_none()
    }
    fn publish_paused_engine(&self, e: &mut Fake) {
        self.core
            .publish_next_state(e.next_ready(), e.finished(), e.current_index());
    }
    fn end_transition(&self, _: &mut Fake) {}
    fn send_next(&self) -> Result<(), mpsc::TrySendError<()>> {
        self.nav.store(true, Ordering::Release);
        Ok(())
    }
}
impl PlaybackSource for Player<'_> {
    type Order = u64;
    type Receipt = ();
    type Error = String;
    fn switch_source(&mut self, source: u64) -> Result<(), String> {
        let main = self.main.get_mut().unwrap();
        let token = main.begin()?;
        if let Err(e) = self.store.save_data(
            &self.dir,
            STATE,
            &serde_json::to_vec(&(
                source,
                self.plays,
                self.paused.load(Ordering::Relaxed),
                self.labeling,
            ))
            .unwrap(),
        ) {
            main.abort(token);
            return Err(e.to_string());
        }
        main.commit(token, source);
        self.core.forget_discarded_manual_next();
        self.nav.store(false, Ordering::Release);
        self.source = source;
        self.reserve();
        Ok(())
    }
}
impl Transport for Player<'_> {
    fn transport(&mut self, action: Action, _origin: Origin) -> Result<Outcome, String> {
        use Action::*;
        match action {
            Start => self.start(false)?,
            Stop if self.core.phase() == Phase::Failed => return Err("restart required".into()),
            Stop => {
                self.main.get_mut().unwrap().stop();
                self.audition = None;
                self.pending_audition = false;
                self.core.audition_preparing.store(false, Ordering::Release);
                self.stream = None;

                self.core.set_phase(Phase::Idle);
                self.start_settings = None;
                *self.core.started.lock().unwrap() = false;
                self.core.forget_discarded_manual_next();
                self.core
                    .manual_next_pending
                    .store(false, Ordering::Release);
                self.nav.store(false, Ordering::Release);
                Time::cancel(&mut self.clock, RETRY);
            }
            Next if matches!(
                self.core.phase(),
                Phase::Idle | Phase::Failed | Phase::Disconnected
            ) =>
            {
                return Ok(Outcome::Discarded)
            }
            Next => {
                let result = self.core.request_skip_next(self)?;
                if self.paused() && result == ManualNextPress::Sent {
                    self.poll_engine();
                    self.reserve();
                }
                return Ok(match result {
                    ManualNextPress::Ignored => Outcome::Ignored,
                    ManualNextPress::Sent => Outcome::Sent,
                    ManualNextPress::Waiting => Outcome::Waiting,
                });
            }
            Audition | AuditionAgain => {
                let transport = self.core.try_audition_lock()?;
                if matches!(action, AuditionAgain) && !self.has_pair {
                    return Err("no audition pair".into());
                }
                if self.core.phase() == Phase::Idle {
                    self.start(true)?;
                }
                if self.core.phase() == Phase::Failed {
                    return Err("not playing".into());
                }
                if self.device.audition_prepare {
                    drop(transport);
                    self.core.audition_preparing.store(true, Ordering::Release);
                    self.paused.store(true, Ordering::Release);
                    self.pending_audition = true;
                    return Ok(Outcome::Accepted);
                }
                self.finish_audition(transport)?;
            }
            ResumeAutodj => {
                let _lock = self.core.try_audition_lock()?;
                if self.audition.is_none() {
                    return Err("no audition".into());
                }
                self.core.resume_autodj(
                    &self.paused,
                    || {
                        self.audition.take();
                    },
                    || {},
                );
                self.wake()?;
                self.persist();
            }
            Play if self.core.phase() == Phase::Idle => self.start(false)?,
            Play | Pause | Resume | Toggle => {
                if matches!(self.core.phase(), Phase::Idle | Phase::Failed) {
                    return Err("not playing".into());
                }
                let _lock = self.core.try_audition_lock()?;
                if self.core.auditioning() || self.core.audition_preparing.load(Ordering::Acquire) {
                    return Err("audition in progress".into());
                }
                let request = match action {
                    Toggle => PauseRequest::Toggle,
                    _ => PauseRequest::Set(matches!(action, Pause)),
                };
                if let Some(paused) = self.core.change_pause(&self.paused, request, || {
                    let engine = self.main.get_mut().unwrap();
                    if engine.finished() {
                        engine.stopped = false;
                    }
                }) {
                    if !paused {
                        self.wake()?;
                    }
                    self.persist();
                }
            }
        }
        Ok(Outcome::Accepted)
    }
}
impl Player<'_> {
    fn reserve(&mut self) {
        let id = self.clock.next_id();
        self.clock.submit(id, ());
        if !self.device.blocked && self.clock.completed().is_some() {
            let main = self.main.get_mut().unwrap();
            main.prepared = true;
            self.core
                .publish_next_state(true, false, main.current_index());
        }
    }
    fn start(&mut self, cold: bool) -> Result<(), String> {
        let mut started = self.core.begin_start()?;
        self.device
            .list(Path::new("fixture"))
            .map_err(|e| e.to_string())?;
        if self.device.blocked {
            return Err("execution refused".into());
        }
        self.start_settings = Some(self.core.start_labeling_mode());
        self.core.set_phase(Phase::Starting);
        *started = true;
        self.stream = Some(
            Stream::open(self.device.open_failed)
                .inspect_err(|_| self.core.set_phase(Phase::Failed))?,
        );
        *self.main.get_mut().unwrap() = Fake {
            source: self.source,
            next_source: self.source,
            ..Default::default()
        };
        self.paused.store(cold, Ordering::Release);
        if cold {
            self.core.record_pause_change(true)
        }
        *self.core.now.lock().unwrap() = Default::default();
        self.core.stream_error_seen.clear();
        self.next_watch = self.clock.now.saturating_add(1000);
        self.core.fade.invalidate();
        self.watch = funkot_player_core::control_core::CallbackWatch::new(
            self.core.callback_ticks.load(Ordering::Relaxed),
        );
        self.reserve();
        Ok(())
    }
    fn save(&self, labeling: bool) -> Result<(), String> {
        let state = (self.source, self.plays, self.paused(), labeling);
        self.store
            .save_data(&self.dir, STATE, &serde_json::to_vec(&state).unwrap())
            .map_err(|error| error.to_string())
    }
    /// A mode that could not be saved does not take effect either.
    fn set_labeling_mode(&mut self, labeling: bool) -> Result<(), String> {
        self.save(labeling)?;
        self.labeling = labeling;
        self.core.set_next_labeling_mode(labeling, true);
        Ok(())
    }
    fn persist(&mut self) {
        let failure = self.save(self.labeling).err();
        self.core.record_progress_save(ProgressSave {
            retry_pending: failure.is_some(),
            failure,
        });
    }
    fn poll_engine(&mut self) {
        let audition = self.audition.is_some();
        let engine = funkot_player_core::ports::driven::core_engine::active(
            self.main.get_mut().unwrap(),
            &mut self.audition,
        );
        if engine.poll_events() {
            let change = PlaybackChange::Started {
                path: engine.track(audition),
                entry: 0,
            };
            self.record_change(audition, change);
        }
    }
    fn record_change(&mut self, audition: bool, change: PlaybackChange) {
        // Drain between steps. Capacity zero forces the same try_send failure
        // as a full native queue, including events from the audition engine.
        let (tx, rx) = mpsc::sync_channel(usize::from(!self.device.overflow));
        let mut overflow = Overflow::<_, 1>::default();
        overflow.record(&tx, &self.core.events_dropped, change, |_| Some(0));
        for change in rx.try_iter().chain(overflow.drain()) {
            if let Some(effect) = self.core.apply_event(audition, change) {
                if let Some(path) = effect.heard {
                    self.plays += 1;
                    self.persist();
                    self.clock.now = self.clock.now.saturating_add(1);
                    self.history.record_heard(&self.dir, &self.clock, &path);
                }
            }
        }
    }
    fn inject(&mut self, event: EngineEvent) -> Result<(), String> {
        if self.stream.is_none() {
            return Err("no stream".into());
        }
        let audition = self.audition.is_some();
        let engine = funkot_player_core::ports::driven::core_engine::active(
            self.main.get_mut().unwrap(),
            &mut self.audition,
        );
        let change = engine.inject(event, audition)?;
        if !audition {
            self.core.publish_next_state(
                engine.next_ready(),
                engine.finished(),
                engine.current_index(),
            );
        }
        if let Some(change) = change {
            self.record_change(audition, change);
        } else if !audition {
            // Finished is a snapshot published by the callback even if
            // event delivery is saturated.
            self.paused.store(true, Ordering::Release);
            self.silent = true;
            self.core.publish_phase(Phase::Paused, true);
            self.core.set_fade_silent(true);
        }
        Ok(())
    }
    fn finish_audition(&mut self, transport: std::sync::MutexGuard<'_, ()>) -> Result<(), String> {
        self.core.prepare_audition(
            transport,
            &self.paused,
            || {
                self.device
                    .read(Path::new("fixture"))
                    .map_err(|e| e.to_string())?;
                Ok(Fake::default())
            },
            |e| {
                self.audition = Some(e);
                self.core.park_audition();
                self.paused.store(false, Ordering::Release);
                Ok(())
            },
        )?;
        self.has_pair = true;
        self.pending_audition = false;
        self.wake()
    }
    fn wake(&mut self) -> Result<(), String> {
        if let Some(s) = &mut self.stream {
            if s.state() == OutputStreamState::SuspendedPaused {
                if self.device.resume_failed {
                    self.stream.take();
                    self.core.set_fade_silent(false);
                    self.core.stream_error_seen.clear();
                    match self.core.reopen(|| Stream::open(self.device.open_failed)) {
                        Ok(s) => {
                            self.watch = funkot_player_core::control_core::CallbackWatch::new(
                                self.core.callback_ticks.load(Ordering::Relaxed),
                            );
                            self.stream = Some(s);
                            self.next_watch = self.clock.now.saturating_add(1000);
                        }
                        Err(_) => self.clock.schedule(
                            RETRY,
                            self.clock.monotonic()
                                + funkot_player_core::control_core::REOPEN_COOLDOWN,
                        ),
                    }
                    return Ok(());
                }
                s.play()?;
                self.next_watch = self.clock.now.saturating_add(1000);
                self.core.output_state(s.state())
            }
        }
        Ok(())
    }
    fn advance_watchdog(&mut self) {
        if self.stream.is_none() {
            return self.watchdog();
        }
        while self.clock.now >= self.next_watch {
            let dormant = self
                .stream
                .as_ref()
                .is_some_and(|s| s.state() == OutputStreamState::SuspendedPaused);
            self.watchdog();
            if self.stream.is_none() {
                break;
            }
            // A dormant stream cannot progress without an injected error.
            if dormant {
                self.next_watch = self.clock.now.saturating_add(60000);
                break;
            }
            let Some(next) = self.next_watch.checked_add(1000) else {
                break;
            };
            self.next_watch = next;
        }
    }
    fn watchdog(&mut self) {
        if self.stream.as_ref().is_some_and(|s| {
            funkot_player_core::control_core::output_lost(
                s.state(),
                &mut self.watch,
                self.core.callback_ticks.load(Ordering::Relaxed),
                self.core.stream_error_seen.is_set(),
            )
        }) {
            self.stream.take();
            self.core.stream_error_seen.clear();
        } else if !self.clock.due(RETRY) {
            return;
        }
        match self.core.reopen(|| Stream::open(self.device.open_failed)) {
            Ok(s) => {
                self.watch = funkot_player_core::control_core::CallbackWatch::new(
                    self.core.callback_ticks.load(Ordering::Relaxed),
                );
                self.stream = Some(s);
                self.next_watch = self.clock.now.saturating_add(1000);
            }
            Err(_) => self.clock.schedule(
                RETRY,
                self.clock.monotonic() + funkot_player_core::control_core::REOPEN_COOLDOWN,
            ),
        }
    }
    fn pull(&mut self, frames: u32) -> Result<(), String> {
        if self
            .stream
            .as_ref()
            .is_none_or(|s| s.state() != OutputStreamState::Running)
        {
            return Err("output not running".into());
        }
        RenderStep::begin(&self.core.stream_error_seen, &self.core.callback_ticks);
        let mut block = [0.25; 1024];
        let held = self
            .device
            .render_lock_miss
            .then(|| self.main.lock().unwrap());
        let Some(mut main) = try_render(&self.main, &self.diagnostics, frames.into(), &mut block)
        else {
            self.silent = block.iter().all(|&x| x == 0.);
            return Ok(());
        };
        drop(held);
        if self.paused() {
            drop(main);
            self.silent = true;
            self.core.set_phase(Phase::Paused);
            self.core.set_fade_silent(true);
            if self.core.dispatch_manual_next(self)? {
                self.poll_engine();
                self.reserve();
            }
            return Ok(());
        }
        let audition = self.audition.is_some();
        if !audition {
            main.pending = self.nav.swap(false, Ordering::AcqRel);
        }
        let engine =
            funkot_player_core::ports::driven::core_engine::active(&mut *main, &mut self.audition);
        engine.silent = self.device.stalled;
        self.silent = engine.silent || engine.finished();
        let mut remaining = frames;
        while remaining > 0 {
            let n = remaining.min((block.len() / 2) as u32);
            engine.render(&mut block[..2 * n as usize]);
            remaining -= n;
        }
        if !audition {
            self.core
                .main_frames
                .store(engine.frames, Ordering::Relaxed);
            self.core.publish_next_state(
                engine.prepared,
                engine.finished(),
                engine.current_index(),
            );
        }
        drop(main);
        self.poll_engine();
        if !audition {
            self.reserve();
            if self.core.manual_next_pending.load(Ordering::Acquire) {
                self.core.dispatch_manual_next(self)?;
            }
        }
        self.core.set_phase(if self.silent {
            Phase::Stalled
        } else {
            Phase::Playing
        });
        Ok(())
    }
    fn execute(&mut self, c: Command) -> Result<&'static str, String> {
        match c {
            Command::Transport { action, origin } => {
                return self.transport(action, origin).map(|r| match r {
                    Outcome::Accepted => "accepted",
                    Outcome::Waiting => "waiting",
                    Outcome::Ignored => "ignored",
                    Outcome::Sent => "sent",
                    Outcome::Discarded => "discarded",
                })
            }
            Command::Library { action } => {
                self.library
                    .step(action, &self.dir, &mut self.device, self.core)?
            }
            Command::History(command) => return self.history.step(command, &self.dir, &self.clock),
            Command::SwitchSource { source } => self.switch_source(source)?,
            Command::LabelingMode { enabled } => self.set_labeling_mode(enabled)?,
            Command::EngineEvent { event } => self.inject(event)?,
            Command::AudioPull { frames } => self.pull(frames.get())?,
            Command::AudioSleep {} => {
                if !self
                    .core
                    .want_suspend(self.paused(), self.core.fade.silent().is_some(), false)
                {
                    return Err("fade not silent".into());
                }
                let s = self.stream.as_mut().ok_or("no stream")?;
                s.pause()?;
                self.next_watch = self.clock.now.saturating_add(60000);
                self.core.output_state(s.state());
                if self.core.dormant_error() {
                    self.watchdog();
                }
            }
            Command::AudioError { error } => {
                self.core.report_stream_error(error);
                if self.core.dormant_error() {
                    self.watchdog();
                }
            }
            Command::Advance { ms } => {
                self.clock.now = self.clock.now.checked_add(ms).ok_or("clock overflow")?;
                self.advance_watchdog();
                if self.core.progress_save().retry_pending {
                    self.persist();
                }
            }
            Command::MediaSession { event } => {
                if self
                    .core
                    .focus(event, &self.paused, || self.audition = None)
                {
                    if !self.paused() {
                        self.wake()?;
                    }
                    self.persist();
                }
            }
            Command::Fault { port, enabled } => match port {
                Fault::Open => self.device.open_failed = enabled,
                Fault::MediaFiles => self.device.unreadable = enabled,
                Fault::Execution => {
                    self.device.blocked = enabled;
                    if !enabled {
                        self.reserve();
                    }
                }
                Fault::Persistence => self.store.0 = enabled,
                Fault::Stall => self.device.stalled = enabled,
                Fault::RenderLockMiss => self.device.render_lock_miss = enabled,
                Fault::Overflow => self.device.overflow = enabled,
                Fault::AuditionPrepare => {
                    self.device.audition_prepare = enabled;
                    if !enabled && self.pending_audition {
                        self.core.audition_preparing.store(false, Ordering::Release);
                        let transport = self.core.try_audition_lock()?;
                        self.finish_audition(transport)?;
                    }
                }
                Fault::ResumeFailed => self.device.resume_failed = enabled,
            },
            Command::Observe {} => return Ok("snapshot"),
            Command::CrashRestart {} => return Ok("snapshot"),
        }
        Ok("accepted")
    }
    fn step(&mut self, c: Command) -> Value {
        let actor = match c {
            Command::AudioPull { .. } | Command::EngineEvent { .. } => "audio",
            Command::AudioSleep {} | Command::AudioError { .. } | Command::MediaSession { .. } => {
                "device"
            }
            Command::Library { action } => library::actor(action),
            Command::History(_) => "store",
            Command::SwitchSource { .. } | Command::LabelingMode { .. } => "store",
            _ => "control",
        };
        let result = self.execute(c);
        let state = self.core.snapshot();
        self.device.publish(state);
        let running = self.stream.is_some() && !self.paused();
        self.device.foreground(running);
        if running || state.resume_owed {
            self.device.request_focus()
        } else {
            self.device.abandon_focus()
        }
        let e = self.main.get_mut().unwrap();
        let mut snapshot = serde_json::to_value(state).unwrap();
        snapshot["library"] = self.library.snapshot(&self.dir, self.core);
        snapshot["history"] = self.history.snapshot(&self.dir);
        snapshot["source"] = json!(self.source);
        snapshot["current_source"] = json!(e.source);
        snapshot["index"] = json!(e.index);
        snapshot["main_frames"] = json!(e.frames);
        snapshot["main_polls"] = json!(e.polls);
        snapshot["audition_frames"] = json!(self.audition.as_ref().map(|e| e.frames));
        snapshot["plays"] = json!(self.plays);
        snapshot["finished"] = json!(e.finished());
        snapshot["audition_finished"] = json!(self.audition.as_ref().map(CoreEngine::finished));
        snapshot["silent"] = json!(self.silent);
        let diagnostics = self.diagnostics.read().unwrap();
        snapshot["render_lock_misses"] = json!(diagnostics.render_lock_misses);
        snapshot["render_lock_missed_frames"] = json!(diagnostics.render_lock_missed_frames);
        let now = self.core.now.lock().unwrap();
        snapshot["now"] = json!(now.now);
        snapshot["in_progress"] = json!(now.in_progress.as_ref().map(|(from, to, ..)| [from, to]));
        snapshot["parked_in_progress"] = json!(self
            .core
            .audition_session
            .lock()
            .unwrap()
            .parked_in_progress
            .as_ref()
            .map(|(from, to, ..)| [from, to]));
        drop(now);
        // The fixture files have no tags.
        snapshot["now_playing"] =
            json!(Response::new(&self.core.now_playing(), &Default::default()));
        let mode = self.core.labeling_mode();
        snapshot["labeling"] =
            json!({"active": mode.active, "next": mode.next, "start": self.start_settings});
        snapshot["now_ms"] = json!(self.clock.wall_ms());
        snapshot["save_failed"] = json!(self.core.progress_save().failure.is_some());
        snapshot["pending"] = json!(self.core.manual_next_pending.load(Ordering::Acquire));
        snapshot["in_flight"] = json!(self.core.manual_next_in_flight.load(Ordering::Acquire));
        snapshot["foreground"] = json!(self.device.foreground);
        snapshot["focus"] = json!(self.device.focus);
        json!({"actor":actor,"snapshot":snapshot,"outcome":result.as_ref().copied().unwrap_or("rejected"),"error":result.err(),"dropped":self.core.events_dropped.load(Ordering::Relaxed)})
    }
}
pub fn worker() -> io::Result<()> {
    let dir = PathBuf::from(std::env::var_os("FUNKOT_TCK_WORKDIR").ok_or(io::ErrorKind::NotFound)?);
    let (source, plays, paused, labeling) = FilePersistence
        .read_optional(&dir, STATE)?
        .map(|bytes| serde_json::from_slice(&bytes))
        .transpose()?
        .unwrap_or((0, 0, false, false));
    let core = ControlCore::new();
    core.set_next_labeling_mode(labeling, true);
    let mut player = Player {
        history: history::Fixture::default(),
        library: library::Fixture::open(&dir),
        core: &core,
        main: Mutex::new(Fake::default()),
        audition: None,
        pending_audition: false,
        paused: AtomicBool::new(paused),
        has_pair: false,
        nav: AtomicBool::new(false),
        watch: funkot_player_core::control_core::CallbackWatch::new(0),
        next_watch: 0,
        clock: Clock::default(),
        device: Device::default(),
        diagnostics: PlaybackDiagnostics::new(),
        silent: true,
        stream: None,
        store: Store::default(),
        dir,
        source,
        plays,
        labeling,
        start_settings: None,
    };
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let r: ControlRequest = serde_json::from_str(&line?)?;
        serde_json::to_writer(&mut out, &player.step(r.command))?;
        out.write_all(b"\n")?;
        out.flush()?;
    }
    Ok(())
}

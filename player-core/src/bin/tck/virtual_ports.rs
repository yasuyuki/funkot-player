use super::*;
use funkot_player_core::ports::driven::{
    execution::Execution,
    media_files::{Listing, MediaFiles},
    media_session::MediaSession,
    time::Time,
};
use std::collections::BTreeMap;
use std::time::Duration;

#[derive(Default)]
pub struct Clock {
    pub now: u64,
    timers: BTreeMap<u64, Duration>,
    next: u64,
    jobs: BTreeMap<u64, ()>,
}
impl Time for Clock {
    fn wall_ms(&self) -> u64 {
        self.now
    }
    fn monotonic(&self) -> Duration {
        Duration::from_millis(self.now)
    }
    fn schedule(&mut self, id: u64, at: Duration) {
        self.timers.insert(id, at);
    }
    fn cancel(&mut self, id: u64) {
        self.timers.remove(&id);
    }
}
impl Clock {
    pub fn due(&mut self, id: u64) -> bool {
        if self.timers.get(&id).is_some_and(|d| *d <= self.monotonic()) {
            Time::cancel(self, id);
            true
        } else {
            false
        }
    }
}
impl Execution for Clock {
    type Job = ();
    fn next_id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }
    fn submit(&mut self, id: u64, job: ()) {
        self.jobs.insert(id, job);
    }
    fn cancel(&mut self, id: u64) {
        self.jobs.remove(&id);
    }
    fn completed(&mut self) -> Option<u64> {
        self.jobs.pop_first().map(|(id, _)| id)
    }
}
#[derive(Default)]
pub struct Device {
    pub open_failed: bool,
    pub unreadable: bool,
    pub empty: bool,
    pub partial: bool,
    pub blocked: bool,
    pub stalled: bool,
    pub overflow: bool,
    pub render_lock_miss: bool,
    pub audition_prepare: bool,
    pub resume_failed: bool,
    pub snapshot: Option<Snapshot>,
    pub focus: bool,
    pub foreground: bool,
}
impl MediaSession for Device {
    fn publish(&mut self, s: Snapshot) {
        self.snapshot = Some(s);
    }
    fn request_focus(&mut self) {
        self.focus = true;
    }
    fn abandon_focus(&mut self) {
        self.focus = false;
    }
    fn foreground(&mut self, running: bool) {
        self.foreground = running;
    }
}
impl MediaFiles for Device {
    fn is_file(&self, _: &Path) -> io::Result<bool> {
        if self.unreadable {
            Err(io::ErrorKind::PermissionDenied.into())
        } else {
            Ok(true)
        }
    }
    fn list(&self, p: &Path) -> io::Result<Listing> {
        self.is_file(p)?;
        Ok(Listing {
            complete: !self.partial,
            files: if self.empty || self.partial {
                vec![]
            } else {
                vec![p.join("fixture")]
            },
        })
    }
    fn read(&self, p: &Path) -> io::Result<Vec<u8>> {
        self.is_file(p)?;
        Ok(vec![])
    }
}
pub struct Stream(OutputStreamState);
impl AudioOut for Stream {
    type Config = bool;
    type Error = String;
    fn open(fail: bool) -> Result<Self, String> {
        if fail {
            Err("open failed".into())
        } else {
            Ok(Self(OutputStreamState::Running))
        }
    }
    fn state(&self) -> OutputStreamState {
        self.0
    }
    fn play(&mut self) -> Result<(), String> {
        self.0 = OutputStreamState::Running;
        Ok(())
    }
    fn pause(&mut self) -> Result<(), String> {
        self.0 = OutputStreamState::SuspendedPaused;
        Ok(())
    }
}
#[derive(Default)]
pub struct Store(pub bool);
impl Persistence for Store {
    fn save_data(&self, dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
        if self.0 {
            return Err(io::Error::other("save failed"));
        }
        FilePersistence.save_data(dir, name, bytes)
    }
}

#[derive(Default)]
pub struct Fake {
    pub index: usize,
    pub frames: u64,
    pub polls: u64,
    pub prepared: bool,
    pub pending: bool,
    pub started: bool,
    pub silent: bool,
    pub stopped: bool,
    pub transition_source: Option<u64>,
    pub source: u64,
    pub next_source: u64,
}
impl Fake {
    pub fn track(&self, audition: bool) -> PathBuf {
        if audition {
            format!("audition-{}", self.index).into()
        } else {
            format!("{}-{}", self.source, self.index).into()
        }
    }
    pub fn inject(
        &mut self,
        event: EngineEvent,
        audition: bool,
    ) -> Result<Option<PlaybackChange>, String> {
        use funkot_player_core::control_core::Origin;
        if self.finished() {
            return Err("engine already ended".into());
        }
        match event {
            EngineEvent::Transition => {
                if self.transition_source.is_some() {
                    return Err("transition in progress".into());
                }
                self.transition_source = Some(self.next_source);
                let to = if audition {
                    format!("audition-{}", self.index + 1)
                } else {
                    format!("{}-{}", self.next_source, self.index + 1)
                };
                Ok(Some(PlaybackChange::Transition {
                    from: self.track(audition),
                    to: to.into(),
                    entry: 0,
                    origin: if audition {
                        Origin::Audition
                    } else {
                        Origin::Automatic
                    },
                }))
            }
            EngineEvent::TransitionEnded => {
                self.source = self.transition_source.take().ok_or("no transition")?;
                self.index += 1;
                self.prepared = false;
                self.started = true;
                Ok(Some(PlaybackChange::TransitionEnded))
            }
            EngineEvent::Ended => {
                self.stop();
                self.prepared = false;
                Ok(None)
            }
        }
    }
}
impl CoreEngine for Fake {
    type Events = bool;
    fn current_index(&self) -> Option<usize> {
        Some(self.index)
    }
    fn next_ready(&self) -> bool {
        // A running transition has already taken the next item.
        self.prepared && self.transition_source.is_none()
    }
    fn finished(&self) -> bool {
        self.stopped
    }
    fn jump_paused(&mut self) {
        self.transition_source = None;
        self.index += 1;
        self.source = self.next_source;
        self.prepared = false;
        self.started = false;
    }
    fn stop(&mut self) {
        self.stopped = true;
    }
    fn render(&mut self, out: &mut [f32]) -> usize {
        if self.stopped {
            out.fill(0.);
            return 0;
        }
        if std::mem::take(&mut self.pending) {
            self.jump_paused()
        }
        self.frames += (out.len() / 2) as u64;
        out.fill(if self.silent { 0.0 } else { 0.25 });
        out.len() / 2
    }
    fn poll_events(&mut self) -> bool {
        self.polls += 1;
        !self.stopped && !std::mem::replace(&mut self.started, true)
    }
}
impl FutureUpdate for Fake {
    type Token = bool;
    type Replacement = u64;
    type Retired = ();
    type Error = String;
    fn begin(&mut self) -> Result<bool, String> {
        Ok(std::mem::take(&mut self.prepared))
    }
    fn commit(&mut self, _: bool, source: u64) {
        self.next_source = source;
        self.pending = false;
    }
    fn abort(&mut self, token: bool) {
        self.prepared = token;
    }
}

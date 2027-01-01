//! One source owner for the queue, playlist IPC and loader. Lock order is
//! service -> INDEX -> SAVE -> control().session -> queue -> render. Persistence never
//! holds render; the core future fence makes its commit reversible until save.
use crate::{
    playlists::*,
    queue::{self, QueueItem, QueueOrigin, SharedQueue},
    store, HostSource,
};
use funkot_core::engine::{FutureUpdateBusy, PreparedSourceReplacement, TrackSource};
use funkot_player_core::ports::driven::core_engine::FutureUpdate as _;
#[cfg(test)]
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct SourceTarget {
    pub playlist_id: Option<String>,
    pub generation: u64,
    pub revision: u64,
}
#[derive(Clone, Debug, serde::Serialize)]
pub struct CommandError {
    pub code: String,
    pub message: String,
}
fn error(code: &str) -> CommandError {
    CommandError {
        code: code.into(),
        message: code.into(),
    }
}
impl From<PlaylistError> for CommandError {
    fn from(value: PlaylistError) -> Self {
        match value {
            PlaylistError::StoreReadOnly { state } => Self {
                code: "store_read_only".into(),
                message: serde_json::to_string(&state).unwrap_or_else(|_| "io_error".into()),
            },
            other => {
                let json = serde_json::to_value(other).unwrap();
                Self {
                    code: json["code"].as_str().unwrap_or("persist_failed").into(),
                    message: json["message"].as_str().unwrap_or("").into(),
                }
            }
        }
    }
}
impl From<FutureUpdateBusy> for CommandError {
    fn from(value: FutureUpdateBusy) -> Self {
        error(match value {
            FutureUpdateBusy::Transition => "transition_in_progress",
            FutureUpdateBusy::Navigation => "navigation_pending",
            FutureUpdateBusy::PreviewUpgrade => "active_upgrade_pending",
            FutureUpdateBusy::NoRunway => "no_runway",
            _ => "busy",
        })
    }
}
#[derive(Clone, serde::Serialize)]
pub struct Summary {
    pub id: String,
    pub name: String,
    pub revision: u64,
    pub total: usize,
    pub remaining: usize,
    /// On-air length of every saved entry; filled by the catalog command, which reads the analysis cache outside this lock.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<crate::mix_duration::MixDuration>,
}
#[derive(serde::Serialize)]
pub struct CatalogView {
    pub revision: u64,
    pub active_id: Option<String>,
    pub generation: u64,
    pub store_status: String,
    pub lists: Vec<Summary>,
    pub favorite_hashes: Vec<String>,
}
#[derive(Clone, serde::Serialize)]
pub struct EntryView {
    pub entry_id: String,
    pub path: String,
    pub title: String,
    pub artist: String,
    pub status: String,
    pub reason: Option<String>,
}
#[derive(Clone, serde::Serialize)]
pub struct Details {
    pub id: String,
    pub name: String,
    pub revision: u64,
    pub run_id: u64,
    pub total: usize,
    pub ended: bool,
    pub skipped: usize,
    pub rows: Vec<EntryView>,
}
#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub struct TrackTarget {
    pub path: String,
    pub expected_hash: Option<String>,
}
#[derive(Clone, serde::Deserialize, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    Select {
        id: Option<String>,
    },
    Create {
        name: String,
    },
    SaveQueue {
        name: String,
    },
    Rename {
        id: String,
        name: String,
    },
    Duplicate {
        id: String,
    },
    Delete {
        id: String,
        confirm_name: String,
    },
    Restart {
        id: String,
    },
    Remove {
        id: String,
        entry_id: String,
    },
    UndoRemove {
        undo_id: String,
    },
    Move {
        id: String,
        entry_id: String,
        to: usize,
        scope: String,
    },
    Append {
        tracks: Vec<TrackTarget>,
        mode: String,
    },
    SetFavorite {
        track: TrackTarget,
        favorite: bool,
    },
    QueueMove {
        from: usize,
        to: usize,
        expect: QueueItem,
    },
    QueueRemove {
        index: usize,
        expect: QueueItem,
    },
    /// Internal: put manual items ahead of an automatic pick that an append had to keep.
    #[serde(skip_deserializing)]
    PrioritizeManual,
}
#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub struct Request {
    pub request_id: String,
    pub target: SourceTarget,
    pub action: Action,
}
#[derive(Clone, Default, serde::Serialize)]
pub struct CommandResult {
    pub created_id: Option<String>,
    pub undo_id: Option<String>,
    pub added: usize,
    pub rejected: usize,
    pub skipped: usize,
}

#[derive(Clone)]
struct Claim {
    source: Option<String>,
    run: u64,
    entry: Option<String>,
    track: TrackRef,
    item: QueueItem,
    live: bool,
    cancelled: bool,
    restoring: bool,
    admitted: bool,
}
impl Claim {
    fn progress(&self, index: usize) -> Option<crate::playlist_progress::Claim<&str>> {
        Some(crate::playlist_progress::Claim {
            occurrence: crate::playlist_progress::Occurrence {
                playlist: self.source.as_deref()?,
                run: self.run,
                entry: self.entry.as_deref()?,
            },
            index,
            live: self.live,
            cancelled: self.cancelled,
        })
    }
}
use crate::playlist_progress::Observation;
use crate::queue_progress::{transition as queue_transition, Event as QueueEvent};

pub struct Service {
    data: PathBuf,
    cache: PathBuf,
    queue: SharedQueue,
    disk: PlaylistStore,
    catalog: Catalog,
    normal_source: Option<Arc<Mutex<NormalSource>>>,
    claims: BTreeMap<usize, Claim>,
    next_index: usize,
    current_index: Option<usize>,
    epoch: u64,
    exhausted: bool,
    ended: bool,
    restored: Option<CurrentOccurrence>,
    undo: BTreeMap<String, (String, RemovedEntry)>,
    receipts: BTreeMap<String, (String, CommandResult)>,
    progress_error: bool,
    availability: BTreeMap<String, (String, String)>,
    admission_blocked: BTreeSet<(String, String)>,
}

pub struct RestoredPlayback {
    pub session: store::Session,
    pub settings: store::Settings,
    pub folder_pos: Option<usize>,
}

#[cfg(test)]
type AdmissionHook = Box<dyn FnOnce(&QueueItem) + Send>;

#[cfg(test)]
thread_local! {
    static DURING_APPEND: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    static LOCAL_CLAIM_BEFORE_ADMISSION: RefCell<Option<AdmissionHook>> = const { RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn on_local_claim_before_admission_once(hook: impl FnOnce(&QueueItem) + Send + 'static) {
    LOCAL_CLAIM_BEFORE_ADMISSION.with(|slot| {
        assert!(
            slot.borrow().is_none(),
            "local-claim admission hook is already installed"
        );
        *slot.borrow_mut() = Some(Box::new(hook));
    });
}

struct NormalSource {
    epoch: u64,
    source: HostSource,
}

type Shared = Arc<Mutex<Service>>;
static SERVICE: OnceLock<Shared> = OnceLock::new();
static PRESTART_QUEUE_GATE: Mutex<()> = Mutex::new(());
pub fn lock_prestart_queue() -> MutexGuard<'static, ()> {
    PRESTART_QUEUE_GATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}
pub fn get(data: &Path, cache: &Path, queue: &SharedQueue) -> Shared {
    SERVICE
        .get_or_init(|| Arc::new(Mutex::new(Service::new(data, cache, queue.clone()))))
        .clone()
}
pub fn existing() -> Option<Shared> {
    SERVICE.get().cloned()
}

impl Service {
    fn new(data: &Path, cache: &Path, queue: SharedQueue) -> Self {
        let disk = PlaylistStore::load(data);
        let mut catalog = disk.snapshot().unwrap_or_default();
        catalog.ensure_favorites();
        let restored = catalog.resume_after_restart();
        let ended = catalog.active_id.as_deref().is_some_and(|id| {
            catalog.definition(id).is_ok_and(|d| !d.entries.is_empty())
                && catalog.remaining(id).is_ok_and(|r| r.is_empty())
        }) && restored.is_none();
        Self {
            data: data.into(),
            cache: cache.into(),
            queue,
            disk,
            catalog,
            normal_source: None,
            claims: BTreeMap::new(),
            next_index: 0,
            current_index: None,
            epoch: 0,
            exhausted: false,
            ended,
            restored,
            undo: BTreeMap::new(),
            receipts: BTreeMap::new(),
            progress_error: false,
            availability: BTreeMap::new(),
            admission_blocked: BTreeSet::new(),
        }
    }
    pub fn target(&self) -> SourceTarget {
        SourceTarget {
            playlist_id: self.catalog.active_id.clone(),
            generation: self.catalog.generation,
            revision: self.catalog.revision,
        }
    }
    pub fn active(&self) -> Option<&str> {
        self.catalog.active_id.as_deref()
    }
    pub fn store_status(&self) -> String {
        if self.progress_error {
            return "persist_failed".into();
        }
        serde_json::to_value(self.disk.load_state())
            .unwrap()
            .as_str()
            .unwrap_or("io_error")
            .into()
    }
    pub fn recovery_status(&self) -> crate::playback_state::PlaybackRecoveryStatus {
        self.disk.recovery_status()
    }
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn is_favorite(&self, hash: &str) -> bool {
        self.catalog.definition(FAVORITES_ID).is_ok_and(|list| {
            list.entries
                .iter()
                .any(|entry| entry.track.content_hash == hash)
        })
    }
    pub fn catalog_view(&self) -> CatalogView {
        CatalogView {
            revision: self.catalog.revision,
            active_id: self.catalog.active_id.clone(),
            generation: self.catalog.generation,
            favorite_hashes: self
                .catalog
                .definition(FAVORITES_ID)
                .map(|list| {
                    list.entries
                        .iter()
                        .map(|entry| entry.track.content_hash.clone())
                        .collect()
                })
                .unwrap_or_default(),
            store_status: self.store_status(),
            lists: self
                .catalog
                .definitions
                .iter()
                .map(|d| Summary {
                    id: d.id.clone(),
                    name: d.name.clone(),
                    revision: d.revision,
                    total: d.entries.len(),
                    remaining: self.catalog.remaining(&d.id).map_or(0, |r| r.len()),
                    duration: None,
                })
                .collect(),
        }
    }
    /// Content hashes of each list's saved entries, in order.
    pub fn list_hashes(&self) -> Vec<(String, Vec<String>)> {
        self.catalog
            .definitions
            .iter()
            .map(|d| {
                (
                    d.id.clone(),
                    d.entries
                        .iter()
                        .map(|e| e.track.content_hash.clone())
                        .collect(),
                )
            })
            .collect()
    }
    pub fn details(&self, id: &str, all: bool) -> Result<Details, CommandError> {
        let d = self.catalog.definition(id)?;
        let run = self.catalog.run(id)?;
        let entries = if all {
            d.entries.clone()
        } else {
            self.catalog.remaining(id)?
        };
        let rows = entries
            .into_iter()
            .map(|entry| {
                let claim = self.claims.iter().find(|(_, c)| {
                    c.live
                        && !c.cancelled
                        && c.source.as_deref() == Some(id)
                        && c.run == run.run_id
                        && c.entry.as_deref() == Some(&entry.entry_id)
                });
                let reason = run
                    .failures
                    .get(&entry.entry_id)
                    .cloned()
                    .or_else(|| self.availability.get(&entry.entry_id).map(|v| v.1.clone()));
                let status = if run.failures.contains_key(&entry.entry_id) {
                    if reason.as_deref() == Some("missing") {
                        "missing"
                    } else {
                        "unplayable"
                    }
                } else if claim.is_some_and(|(index, _)| Some(*index) == self.current_index) {
                    "current"
                } else if run.consumed.contains(&entry.entry_id) {
                    "played"
                } else if let Some((index, claim)) = claim {
                    if claim.admitted
                        && self
                            .future_claims()
                            .first()
                            .is_some_and(|(i, _)| *i == *index)
                        && crate::control().next_prepared.load(Ordering::Relaxed)
                    {
                        "prepared"
                    } else {
                        "preparing"
                    }
                } else if let Some((state, _)) = self.availability.get(&entry.entry_id) {
                    state.as_str()
                } else {
                    "pending"
                };
                EntryView {
                    entry_id: entry.entry_id,
                    path: claim
                        .map(|(_, c)| c.item.path.clone())
                        .unwrap_or(entry.track.preferred_path)
                        .to_string_lossy()
                        .into(),
                    title: entry.track.title,
                    artist: entry.track.artist,
                    status: status.into(),
                    reason,
                }
            })
            .collect();
        Ok(Details {
            id: d.id.clone(),
            name: d.name.clone(),
            revision: d.revision,
            run_id: run.run_id,
            total: d.entries.len(),
            ended: self.active() == Some(id) && self.ended,
            skipped: run.failures.len(),
            rows,
        })
    }
    fn future_claims(&self) -> Vec<(usize, &Claim)> {
        self.claims
            .iter()
            .filter(|(i, c)| c.live && !c.cancelled && Some(**i) != self.current_index)
            .map(|(i, c)| (*i, c))
            .collect()
    }
    fn normal_future_items(&self) -> Vec<QueueItem> {
        let mut items: Vec<_> = self
            .future_claims()
            .into_iter()
            .filter(|(_, claim)| claim.source.is_none())
            .map(|(_, claim)| claim.item.clone())
            .collect();
        if let Some(reserved) = queue::reserved_item(&self.queue) {
            let is_current = self
                .current_index
                .and_then(|index| self.claims.get(&index))
                .is_some_and(|claim| {
                    claim.source.is_none() && claim.item.entry_id == reserved.entry_id
                });
            if !is_current && !items.iter().any(|item| item.entry_id == reserved.entry_id) {
                items.push(reserved);
            }
        }
        items
    }
    pub fn normal_items(&self) -> Vec<QueueItem> {
        queue::pending_snapshot(&self.queue)
    }
    fn normal_items_for_update(&self) -> Result<Vec<QueueItem>, CommandError> {
        let live = self.normal_items();
        if self.normal_source.is_some() {
            return Ok(live);
        }
        let canonical = match self.restore_normal() {
            Some(resume) => resume.items,
            None => {
                let saved = crate::playback_state::PlaybackStore::open(&self.data)
                    .snapshot()
                    .map_err(|error| CommandError {
                        code: "persist_failed".into(),
                        message: format!("cannot load playback state: {error:?}"),
                    })?;
                store::restored_pending(&saved.session.in_flight, &saved.queue)
            }
        };
        Ok(merge_normal_items(canonical, live))
    }
    pub fn queue_view(&self) -> (Option<QueueItem>, Vec<QueueItem>, Vec<QueueItem>) {
        if let Some(id) = self.active() {
            // The incoming track leaves remaining() before the crossfade changes now_playing.
            let current = self
                .current_index
                .and_then(|i| self.claims.get(&i))
                .filter(|claim| {
                    claim.live
                        && !claim.cancelled
                        && claim.source.as_deref() == Some(id)
                        && self
                            .catalog
                            .run(id)
                            .is_ok_and(|run| run.run_id == claim.run)
                });
            return (
                None,
                vec![],
                current
                    .map(|claim| claim.item.clone())
                    .into_iter()
                    .collect(),
            );
        }
        let reserved = self
            .future_claims()
            .into_iter()
            .find(|(_, claim)| claim.source.is_none())
            .map(|(_, claim)| claim.item.clone());
        let pending = queue::pending_snapshot(&self.queue)
            .into_iter()
            .filter(|item| {
                reserved
                    .as_ref()
                    .is_none_or(|next| next.entry_id != item.entry_id)
            })
            .collect();
        let inflight = self
            .claims
            .values()
            .filter(|c| c.live && !c.cancelled && c.source.is_none())
            .map(|c| c.item.clone())
            .collect();
        (reserved, pending, inflight)
    }
    fn capture_normal(&self, catalog: &mut Catalog, items: Option<Vec<QueueItem>>) {
        catalog.normal = Some(NormalResume {
            items: items.unwrap_or_else(|| self.normal_items()),
            folder_pos: if self.normal_source.is_some() {
                Some(crate::control().folder_pos.load(Ordering::Relaxed))
            } else {
                self.catalog.normal.as_ref().and_then(|n| n.folder_pos)
            },
        });
        if catalog.current.is_none() {
            if let Some(claim) = self
                .current_index
                .and_then(|i| self.claims.get(&i))
                .filter(|c| !c.cancelled)
            {
                let valid = match (&claim.source, &claim.entry) {
                    (Some(id), Some(entry)) => {
                        catalog.run(id).is_ok_and(|r| r.run_id == claim.run)
                            && catalog
                                .definition(id)
                                .is_ok_and(|d| d.entries.iter().any(|e| &e.entry_id == entry))
                    }
                    (None, None) => true,
                    _ => false,
                };
                if valid {
                    catalog.current = Some(CurrentOccurrence {
                        playlist_id: claim.source.clone(),
                        run_id: claim.run,
                        entry_id: claim.entry.clone(),
                        track_ref: claim.track.clone(),
                        origin: if claim.source.is_some() {
                            PlaybackOrigin::Playlist
                        } else {
                            PlaybackOrigin::Normal
                        },
                        queue_origin: claim.source.is_none().then_some(claim.item.origin),
                        queue_item: claim.source.is_none().then(|| claim.item.clone()),
                    });
                }
            }
        }
        if self.current_index.is_none() && catalog.current.is_none() {
            if let Some(current) = self.restored.as_ref().filter(|c| {
                c.origin == PlaybackOrigin::Normal
                    || c.playlist_id.as_deref().is_some_and(|id| {
                        catalog.run(id).is_ok_and(|r| r.run_id == c.run_id)
                            && catalog.definition(id).is_ok_and(|d| {
                                d.entries
                                    .iter()
                                    .any(|e| Some(&e.entry_id) == c.entry_id.as_ref())
                            })
                    })
            }) {
                catalog.current = Some(current.clone());
            }
        }
    }
    fn save_progress(&mut self) {
        let _saving = crate::SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut candidate = self.catalog.clone();
        self.capture_normal(&mut candidate, None);
        let queue = queue::pending_snapshot(&self.queue);
        let session = crate::control()
            .session
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let saved = self.disk.update(|state| {
            state.catalog = candidate.clone();
            state.queue = queue;
            state.session = session;
            Ok(())
        });
        if let Err(error) = &saved {
            log::warn!("cannot save playback progress: {error:?}");
        }
        self.progress_error = saved.is_err();
        self.catalog = candidate;
    }
    fn started(&mut self, index: usize) {
        if self.current_index == Some(index) {
            return;
        }
        let Some(claim) = self.claims.get(&index).filter(|c| !c.cancelled).cloned() else {
            return;
        };
        if let Some(old) = self.current_index.and_then(|i| self.claims.get_mut(&i)) {
            old.live = false;
        }
        self.current_index = Some(index);
        self.claims.get_mut(&index).unwrap().live = true;
        self.claims.get_mut(&index).unwrap().restoring = false;
        let valid = if claim.source.is_some() {
            self.catalog
                .observe_progress(claim.progress(index), Observation::Current(index), None)
        } else {
            self.catalog.revision += 1;
            true
        };
        let retired =
            valid && claim.source.is_none() && queue::mark_started(&self.queue, &claim.item);
        if retired {
            crate::retire_started_in_flight_in_memory(&claim.item);
        }
        self.catalog.current = valid.then(|| CurrentOccurrence {
            playlist_id: claim.source.clone(),
            run_id: claim.run,
            entry_id: claim.entry,
            track_ref: claim.track,
            origin: if claim.source.is_some() {
                PlaybackOrigin::Playlist
            } else {
                PlaybackOrigin::Normal
            },
            queue_origin: claim.source.is_none().then_some(claim.item.origin),
            queue_item: claim.source.is_none().then(|| claim.item.clone()),
        });
        self.ended = false;
        self.save_progress();
    }
    /// The engine starts the tracks it was handed in order and only ever replays
    /// one that already started. So a normal-queue claim older than a started one
    /// that never started was dropped: its preparation failed, or Previous pushed
    /// it out of the next slot. Its item is free to be selected again. Start events
    /// arrive in order, so an older item that did start has already left the queue.
    fn release_overtaken(&mut self, index: usize) {
        if !self
            .claims
            .get(&index)
            .is_some_and(|claim| !claim.cancelled)
        {
            return;
        }
        let overtaken: Vec<_> = self
            .claims
            .range(..index)
            .filter(|(_, claim)| claim.source.is_none() && !claim.cancelled)
            .map(|(i, claim)| (*i, claim.item.clone()))
            .collect();
        for (i, item) in overtaken {
            if queue::discard_reserved(&self.queue, &item) {
                self.claims.remove(&i);
                crate::retire_started_in_flight(&item);
            }
        }
    }
    fn observe_started(&mut self, index: usize, playback: Option<&crate::Playback>) {
        self.release_overtaken(index);
        let snapshot = playback.and_then(|p| p.observation.read());
        if snapshot.is_some_and(|snapshot| snapshot.current == Some(index)) {
            self.started(index);
            return;
        }
        if let Some(claim) = self.claims.get_mut(&index).filter(|c| !c.cancelled) {
            if self.current_index != Some(index) {
                claim.live = false;
            }
            self.catalog
                .observe_progress(claim.progress(index), Observation::Started(index), None);
            if claim.source.is_none() {
                let retired = queue::mark_started(&self.queue, &claim.item);
                if retired {
                    crate::retire_started_in_flight_in_memory(&claim.item);
                }
            }
        }
        if let Some(snapshot) = snapshot {
            self.reconcile_snapshot(snapshot);
        }
        self.save_progress();
    }
    fn failed(&mut self, index: usize, message: &str) {
        let Some(claim) = self
            .claims
            .get_mut(&index)
            .filter(|c| !c.cancelled && c.live)
        else {
            return;
        };
        if message.trim().is_empty() {
            return;
        }
        self.catalog.observe_progress(
            claim.progress(index),
            Observation::Failed {
                index,
                reason_present: false,
            },
            Some(message),
        );
        claim.live = false;
        if claim.restoring {
            self.catalog.current = None;
            claim.restoring = false;
        }
        let item = claim.item.clone();
        if claim.source.is_none() && queue::remove_failed_automatic(&self.queue, &item) {
            self.claims.remove(&index);
            crate::retire_started_in_flight_in_memory(&item);
        }
        self.save_progress();
    }
    pub fn reconcile(&mut self) {
        self.reconcile_with(crate::runtime().playback.get());
    }
    fn reconcile_with(&mut self, playback: Option<&crate::Playback>) {
        let Some(snapshot) = playback.and_then(|playback| playback.observation.read()) else {
            return;
        };
        self.reconcile_snapshot(snapshot);
    }
    fn reconcile_snapshot(&mut self, snapshot: crate::engine_observation::EngineSnapshot) {
        let (current, finished) = (snapshot.current, snapshot.finished);
        if let Some(index) = current {
            self.started(index);
        }
        if finished {
            let had_current = self.current_index.take();
            if let Some(old) = had_current.and_then(|i| self.claims.get_mut(&i)) {
                old.live = false;
            }
            self.ended = self.active().is_some_and(|id| {
                self.catalog
                    .definition(id)
                    .is_ok_and(|d| !d.entries.is_empty())
                    && self.catalog.remaining(id).is_ok_and(|r| r.is_empty())
            });
            if had_current.is_some() || self.catalog.current.is_some() {
                self.catalog.current = None;
                self.catalog.revision += 1;
                self.save_progress();
            }
        }
    }
    fn lookup_in_index(
        &self,
        track: &TrackRef,
        index: &store::HashIndex,
    ) -> Result<PathBuf, &'static str> {
        let matches = |path: &Path, entry: &store::HashIndexEntry| {
            entry.hash == track.content_hash && store::fingerprint_matches(path, entry)
        };
        if index
            .get(track.preferred_path.to_string_lossy().as_ref())
            .is_some_and(|e| matches(&track.preferred_path, e))
        {
            return Ok(track.preferred_path.clone());
        }
        if track.preferred_path.is_file()
            && funkot_core::cache::content_hash(&track.preferred_path)
                .is_ok_and(|h| h == track.content_hash)
        {
            return Ok(track.preferred_path.clone());
        }
        index
            .iter()
            .find(|(p, e)| matches(Path::new(p), e))
            .map(|(p, _)| PathBuf::from(p))
            .ok_or("missing")
    }
    fn lookup(&self, track: &TrackRef) -> Result<PathBuf, &'static str> {
        let _index = crate::INDEX_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let index = store::load_hash_index(&self.data).index;
        self.lookup_in_index(track, &index)
    }
    fn track_ref_in_index(
        &self,
        target: &TrackTarget,
        index: &mut store::HashIndex,
    ) -> Result<TrackRef, CommandError> {
        let path = PathBuf::from(&target.path);
        let resolved =
            store::resolve_library_file(&path, index).map_err(|_| error("identity_unavailable"))?;
        if target
            .expected_hash
            .as_ref()
            .is_some_and(|h| h != &resolved.hash)
        {
            return Err(error("identity_changed"));
        }
        Ok(TrackRef {
            content_hash: resolved.hash,
            preferred_path: path.clone(),
            title: resolved.title.unwrap_or_else(|| {
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into()
            }),
            artist: resolved.artist.unwrap_or_default(),
        })
    }
    fn track_ref(&self, target: &TrackTarget) -> Result<TrackRef, CommandError> {
        let _index = crate::INDEX_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut index = store::load_hash_index(&self.data).index;
        self.track_ref_in_index(target, &mut index)
    }
    pub fn inspect_entries(&mut self, id: &str) -> Result<Details, CommandError> {
        let entries = self.catalog.definition(id)?.entries.clone();
        let _index = crate::INDEX_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let index = store::load_hash_index(&self.data).index;
        for entry in entries {
            if self
                .admission_blocked
                .contains(&(id.into(), entry.entry_id.clone()))
            {
                self.availability
                    .insert(entry.entry_id, ("unplayable".into(), "non_funkot".into()));
            } else if let Err(reason) = self.lookup_in_index(&entry.track, &index) {
                self.availability
                    .insert(entry.entry_id, ("missing".into(), reason.into()));
            } else if !self
                .availability
                .get(&entry.entry_id)
                .is_some_and(|(_, reason)| reason == "admission_unavailable")
            {
                self.availability.remove(&entry.entry_id);
            }
        }
        drop(_index);
        self.details(id, true)
    }
    pub fn restore_saved_queue(&mut self) -> Result<RestoredPlayback, CommandError> {
        let _saving = crate::SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (restored, pending, clear_normal_current) = self
            .disk
            .update(|state| Ok(restored_playback_from_state(state)))?;
        crate::publish_labeling_setting(&restored.settings);
        if clear_normal_current {
            self.catalog.current = None;
            self.restored = None;
        }
        queue::replace_pending(&self.queue, pending);
        *crate::control()
            .session
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = store::Session::new();
        Ok(restored)
    }
    pub fn resolve_legacy_normal_conflict(
        &mut self,
        token: u64,
        choice: crate::playback_state::LegacyNormalChoice,
    ) -> Result<RestoredPlayback, CommandError> {
        let next_epoch = self
            .epoch
            .checked_add(1)
            .ok_or_else(|| error("persist_failed"))?;
        let (restored, pending, _, catalog) =
            self.disk
                .resolve_legacy_normal_conflict(token, choice, |state| {
                    let (restored, pending, clear_normal_current) =
                        restored_playback_from_state(state);
                    Ok((
                        restored,
                        pending,
                        clear_normal_current,
                        state.catalog.clone(),
                    ))
                })?;
        self.catalog = catalog;
        self.catalog.ensure_favorites();
        self.restored = self.catalog.resume_after_restart();
        self.normal_source = None;
        self.claims.clear();
        self.next_index = 0;
        self.current_index = None;
        self.epoch = next_epoch;
        self.exhausted = false;
        self.ended = self.catalog.active_id.as_deref().is_some_and(|id| {
            self.catalog
                .definition(id)
                .is_ok_and(|definition| !definition.entries.is_empty())
                && self
                    .catalog
                    .remaining(id)
                    .is_ok_and(|remaining| remaining.is_empty())
        }) && self.restored.is_none();
        self.undo.clear();
        self.receipts.clear();
        self.progress_error = false;
        self.availability.clear();
        self.admission_blocked.clear();
        queue::replace_pending(&self.queue, pending);
        Ok(restored)
    }
    pub fn restore_normal(&self) -> Option<NormalResume> {
        self.catalog
            .active_id
            .as_ref()
            .and(self.catalog.normal.clone())
    }
    pub fn has_playlist(&self) -> bool {
        self.active().is_some()
    }
}

fn restored_playback_from_state(
    state: &mut crate::playback_state::PlaybackState,
) -> (RestoredPlayback, Vec<QueueItem>, bool) {
    let session = state.session.clone();
    let settings = state.settings.clone();
    let folder_pos = state
        .catalog
        .normal
        .as_ref()
        .and_then(|resume| resume.folder_pos);
    let current = state
        .catalog
        .current
        .as_ref()
        .filter(|current| current.origin == PlaybackOrigin::Normal)
        .and_then(|current| current.queue_item.clone());
    let active = state.catalog.active_id.is_some();
    let pending = if active {
        let mut pending = state
            .catalog
            .normal
            .as_ref()
            .map(|normal| normal.items.clone())
            .unwrap_or_else(|| store::restored_pending(&session.in_flight, &state.queue));
        if let Some(current) = &current {
            pending.retain(|item| item.entry_id != current.entry_id);
        }
        pending
    } else {
        let mut in_flight = session.in_flight.clone();
        if let Some(current) = &current {
            in_flight.retain(|item| item.entry_id != current.entry_id);
            in_flight.insert(0, current.clone());
        }
        store::restored_pending(&in_flight, &state.queue)
    };
    let clear_normal_current = !active && current.is_some();
    if clear_normal_current {
        state.catalog.current = None;
    }
    state.queue = pending.clone();
    state.session = store::Session::new();
    (
        RestoredPlayback {
            session,
            settings,
            folder_pos,
        },
        pending,
        clear_normal_current,
    )
}

pub struct ManagedSource {
    service: Shared,
    epoch: u64,
}
type SuppliedTrack = (usize, PathBuf, Option<funkot_core::decode::AudioBuffer>);
pub(crate) struct EngineSource(
    pub(crate) funkot_player_core::supply_queue::SupplyQueue<SuppliedTrack>,
);

impl TrackSource for EngineSource {
    fn next(&mut self) -> Option<(usize, PathBuf)> {
        self.next_with_audio().map(|(index, path, _)| (index, path))
    }
    fn next_with_audio(&mut self) -> Option<SuppliedTrack> {
        self.0.pop()
    }
}

impl ManagedSource {
    pub fn into_engine_source(mut self) -> std::io::Result<EngineSource> {
        funkot_player_core::supply_queue::SupplyQueue::start(move || self.next_with_audio())
            .map(EngineSource)
    }
    #[cfg(test)]
    fn next(&mut self) -> Option<(usize, PathBuf)> {
        self.next_with_audio().map(|(index, path, _)| (index, path))
    }

    fn next_with_audio(
        &mut self,
    ) -> Option<(usize, PathBuf, Option<funkot_core::decode::AudioBuffer>)> {
        let mut unavailable_this_call = BTreeSet::new();
        {
            let owner = self.service.lock().unwrap_or_else(|e| e.into_inner());
            if owner.epoch != self.epoch {
                return None;
            }
            queue::unblock_all(&owner.queue);
        }
        loop {
            let normal_source = {
                let owner = self.service.lock().unwrap_or_else(|e| e.into_inner());
                if owner.epoch != self.epoch {
                    return None;
                }
                if owner.restored.is_none() && owner.catalog.active_id.is_none() {
                    owner.normal_source.clone()
                } else {
                    None
                }
            };
            let normal_selected = normal_source.map(|source| {
                let mut source = source.lock().unwrap_or_else(|e| e.into_inner());
                (source.epoch == self.epoch)
                    .then(|| source.source.next_with_audio())
                    .flatten()
            });
            let mut decoded = None;
            let (index, claim, cache, data, queue, restore) = {
                let mut owner = self.service.lock().unwrap_or_else(|e| e.into_inner());
                if owner.epoch != self.epoch {
                    return None;
                }
                let restored = owner.restored.clone().filter(|current| {
                    current.origin == PlaybackOrigin::Normal
                        || current.playlist_id.as_deref().is_some_and(|id| {
                            owner
                                .catalog
                                .run(id)
                                .is_ok_and(|run| run.run_id == current.run_id)
                                && owner.catalog.definition(id).is_ok_and(|definition| {
                                    definition.entries.iter().any(|entry| {
                                        Some(&entry.entry_id) == current.entry_id.as_ref()
                                    })
                                })
                        })
                });
                owner.restored = restored.clone();
                let claim = if let Some(current) = restored.as_ref() {
                    let path = if current.playlist_id.is_some() {
                        owner.lookup(&current.track_ref).ok()
                    } else {
                        Some(current.track_ref.preferred_path.clone())
                    };
                    if path.is_some() {
                        owner.catalog.current = Some(current.clone());
                    } else if let (Some(id), Some(entry)) =
                        (&current.playlist_id, &current.entry_id)
                    {
                        let _ = owner
                            .catalog
                            .unavailable(id, current.run_id, entry, "missing");
                        owner.catalog.current = None;
                    }
                    if path.is_none() {
                        owner.restored = None;
                    }
                    path.map(|path| Claim {
                        source: current.playlist_id.clone(),
                        run: current.run_id,
                        entry: current.entry_id.clone(),
                        track: current.track_ref.clone(),
                        item: current.queue_item.clone().unwrap_or_else(|| {
                            QueueItem::with_origin(
                                path,
                                current.queue_origin.unwrap_or(QueueOrigin::Manual),
                            )
                        }),
                        live: true,
                        cancelled: false,
                        restoring: true,
                        admitted: false,
                    })
                } else {
                    None
                };
                let claim = match claim {
                    Some(claim) => Some(claim),
                    None if owner.catalog.active_id.is_some() => {
                        let id = owner.catalog.active_id.clone().unwrap();
                        let run = owner.catalog.run(&id).ok()?.run_id;
                        let claimed: BTreeSet<_> = owner
                            .claims
                            .values()
                            .filter(|claim| {
                                claim.live
                                    && !claim.cancelled
                                    && claim.source.as_deref() == Some(&id)
                                    && claim.run == run
                            })
                            .filter_map(|claim| claim.entry.clone())
                            .collect();
                        let mut next = None;
                        for entry in owner.catalog.remaining(&id).ok()? {
                            if claimed.contains(&entry.entry_id)
                                || owner
                                    .admission_blocked
                                    .contains(&(id.clone(), entry.entry_id.clone()))
                                || unavailable_this_call
                                    .contains(&(id.clone(), entry.entry_id.clone()))
                            {
                                continue;
                            }
                            let path = match owner.lookup(&entry.track) {
                                Ok(path) => path,
                                Err(reason) => {
                                    let _ = owner.catalog.unavailable(
                                        &id,
                                        run,
                                        &entry.entry_id,
                                        reason,
                                    );
                                    owner.save_progress();
                                    continue;
                                }
                            };
                            next = Some(Claim {
                                source: Some(id.clone()),
                                run,
                                entry: Some(entry.entry_id),
                                track: entry.track,
                                item: QueueItem::manual(path),
                                live: true,
                                cancelled: false,
                                restoring: false,
                                admitted: false,
                            });
                            break;
                        }
                        next
                    }
                    None => {
                        let Some(selection) = normal_selected else {
                            if owner.normal_source.is_some() {
                                continue;
                            }
                            owner.exhausted = true;
                            return None;
                        };
                        let Some((_, path, audio)) = selection else {
                            owner.exhausted = true;
                            return None;
                        };
                        decoded = audio;
                        let Some(item) =
                            queue::reserved_item(&owner.queue).filter(|item| item.path == path)
                        else {
                            continue;
                        };
                        Some(Claim {
                            source: None,
                            run: 0,
                            entry: None,
                            track: TrackRef {
                                content_hash: String::new(),
                                preferred_path: path,
                                title: String::new(),
                                artist: String::new(),
                            },
                            item,
                            live: true,
                            cancelled: false,
                            restoring: false,
                            admitted: false,
                        })
                    }
                };
                let Some(claim) = claim else {
                    owner.exhausted = true;
                    return None;
                };
                let restore = claim.restoring.then(|| owner.restored.clone()).flatten();
                let index = owner.next_index;
                owner.next_index += 1;
                owner.claims.insert(index, claim.clone());
                (
                    index,
                    claim,
                    owner.cache.clone(),
                    owner.data.clone(),
                    owner.queue.clone(),
                    restore,
                )
            };
            #[cfg(test)]
            if let Some(hook) = LOCAL_CLAIM_BEFORE_ADMISSION.with(|slot| slot.borrow_mut().take()) {
                hook(&claim.item);
            }
            let allow_non_funkot = crate::ALLOW_NON_FUNKOT.load(Ordering::Relaxed);
            let admission = crate::admit_playback_path(
                &claim.item.path,
                &cache,
                &data,
                allow_non_funkot,
                &mut decoded,
            );
            log::info!(
                "playback admission: {} allow_non_funkot={} result={:?}",
                claim.item.path.display(),
                allow_non_funkot,
                admission
            );
            if admission != crate::PlaybackAdmission::Accepted {
                let rejected = admission == crate::PlaybackAdmission::Rejected;
                let blocked_normal = {
                    let mut owner = self.service.lock().unwrap_or_else(|e| e.into_inner());
                    owner.claims.remove(&index);
                    if owner.epoch != self.epoch {
                        return None;
                    }
                    if claim.restoring && owner.restored.as_ref() != restore.as_ref() {
                        return None;
                    }
                    if claim.restoring {
                        owner.restored = None;
                    }
                    let blocked_normal =
                        if let (Some(id), Some(entry)) = (&claim.source, &claim.entry) {
                            if (!claim.restoring && owner.catalog.active_id.as_deref() != Some(id))
                                || !owner
                                    .catalog
                                    .run(id)
                                    .is_ok_and(|run| run.run_id == claim.run)
                                || !owner.catalog.definition(id).is_ok_and(|definition| {
                                    definition
                                        .entries
                                        .iter()
                                        .any(|candidate| candidate.entry_id == *entry)
                                })
                            {
                                return None;
                            }
                            if rejected {
                                owner.admission_blocked.insert((id.clone(), entry.clone()));
                            } else {
                                unavailable_this_call.insert((id.clone(), entry.clone()));
                            }
                            owner.availability.insert(
                                entry.clone(),
                                (
                                    "unplayable".into(),
                                    if rejected {
                                        "non_funkot"
                                    } else {
                                        "admission_unavailable"
                                    }
                                    .into(),
                                ),
                            );
                            if claim.restoring {
                                owner.catalog.current = None;
                            }
                            false
                        } else {
                            if claim.restoring {
                                owner.catalog.current = None;
                            }
                            if rejected {
                                queue::remove_admission_disabled(&owner.queue, &claim.item)
                            } else {
                                queue::block_reserved(&owner.queue, &claim.item)
                            }
                        };
                    owner.save_progress();
                    blocked_normal
                };
                if rejected && blocked_normal {
                    let _saving = crate::SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                    let mut session = crate::control()
                        .session
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    session
                        .in_flight
                        .retain(|item| item.entry_id != claim.item.entry_id);
                    if let Err(error) = crate::store::save_session(&data, &session) {
                        log::warn!("cannot retire admission-disabled session item: {error}");
                    }
                    drop(session);
                    let pending = queue::pending_snapshot(&queue).into_iter().collect();
                    if let Err(error) = crate::store::save_queue(&data, &pending) {
                        log::warn!("cannot save queue after admission-disabled removal: {error}");
                    }
                }
                continue;
            }
            let mut owner = self.service.lock().unwrap_or_else(|e| e.into_inner());
            let live = owner
                .claims
                .get(&index)
                .is_some_and(|selected| selected.live && !selected.cancelled);
            let source_matches = match (&claim.source, &claim.entry) {
                (Some(id), Some(entry)) => {
                    (claim.restoring || owner.catalog.active_id.as_deref() == Some(id))
                        && owner
                            .catalog
                            .run(id)
                            .is_ok_and(|run| run.run_id == claim.run)
                        && owner.catalog.definition(id).is_ok_and(|definition| {
                            definition
                                .entries
                                .iter()
                                .any(|candidate| candidate.entry_id == *entry)
                        })
                }
                (None, None) => true,
                _ => false,
            };
            if owner.epoch != self.epoch
                || !live
                || !source_matches
                || (claim.restoring && owner.restored.as_ref() != restore.as_ref())
            {
                owner.claims.remove(&index);
                return None;
            }
            if claim.restoring {
                owner.restored = None;
            }
            if let Some(entry) = &claim.entry {
                owner.availability.remove(entry);
            }
            let path = claim.item.path.clone();
            owner.claims.get_mut(&index).unwrap().admitted = true;
            owner.save_progress();
            return Some((index, path, decoded));
        }
    }
}
pub fn configure(service: &Shared, normal: HostSource) -> ManagedSource {
    let mut owner = service.lock().unwrap_or_else(|e| e.into_inner());
    owner.normal_source = Some(Arc::new(Mutex::new(NormalSource {
        epoch: owner.epoch,
        source: normal,
    })));
    ManagedSource {
        service: service.clone(),
        epoch: owner.epoch,
    }
}

pub fn reconfigure_admission(
    service: &Shared,
    allow_non_funkot: bool,
    playback: Option<&crate::Playback>,
    mut persist_settings: impl FnMut(&mut store::Settings) -> Result<(), String>,
) -> Result<(), CommandError> {
    let mut owner = service.lock().unwrap_or_else(|e| e.into_inner());
    let previous = crate::ALLOW_NON_FUNKOT.load(Ordering::Relaxed);
    if previous == allow_non_funkot && allow_non_funkot {
        let _saving = crate::SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        return owner
            .disk
            .update(|state| {
                persist_settings(&mut state.settings)
                    .map_err(|message| PlaylistError::PersistFailed { message })
            })
            .map_err(CommandError::from);
    }
    owner.reconcile_with(playback);
    let Some(playback) = playback else {
        if owner.normal_source.is_some() {
            return Err(error("busy"));
        }
        let _saving = crate::SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut normal = owner.normal_items_for_update()?;
        if !allow_non_funkot {
            let overrides = store::load_overrides(&owner.data);
            normal.retain(|item| {
                !gated_non_funkot_for_reconfigure(&item.path, &owner.cache, &overrides)
                    || queue_transition(
                        item.entry_id.as_str(),
                        true,
                        QueueEvent::AdmissionDisabled(item.entry_id.as_str()),
                    )
                    .present
            });
        }
        let previous_catalog = owner.catalog.clone();
        let mut next_catalog = previous_catalog.clone();
        owner.capture_normal(&mut next_catalog, Some(normal.clone()));
        let queue_snapshot = normal.to_vec();
        let catalog_snapshot = next_catalog.clone();
        let session = owner
            .disk
            .update(|state| {
                state.queue = queue_snapshot;
                state.catalog = catalog_snapshot;
                state.session.in_flight.clear();
                persist_settings(&mut state.settings)
                    .map_err(|message| PlaylistError::PersistFailed { message })?;
                Ok(state.session.clone())
            })
            .map_err(CommandError::from)?;
        *crate::control()
            .session
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = session;
        queue::restore_all(&owner.queue, normal);
        owner.catalog = next_catalog;
        owner.progress_error = false;
        crate::ALLOW_NON_FUNKOT.store(allow_non_funkot, Ordering::Relaxed);
        owner.admission_blocked.clear();
        owner
            .availability
            .retain(|_, value| !(value.0 == "unplayable" && value.1 == "non_funkot"));
        return Ok(());
    };

    let next_epoch = owner.epoch + 1;
    let prepared = PreparedSourceReplacement::new(Box::new(
        ManagedSource {
            service: service.clone(),
            epoch: next_epoch,
        }
        .into_engine_source()
        .map_err(|_| error("busy"))?,
    ))
    .map_err(|_| error("busy"))?;
    let mut render = playback.render.lock().unwrap_or_else(|e| e.into_inner());
    let token = if crate::control().auditioning()
        || crate::control().audition_preparing.load(Ordering::Relaxed)
        || render.audition.is_some()
    {
        Err(error("auditioning"))
    } else {
        render.begin().map_err(|reason| {
            if reason == FutureUpdateBusy::Transition && playback.paused.load(Ordering::Relaxed) {
                error("transition_paused")
            } else {
                reason.into()
            }
        })
    }?;
    if token.current_index() != owner.current_index {
        render.abort(token);
        playback.publish_engine_observation(&render.engine);
        return Err(error("stale"));
    }
    drop(render);

    let normal_source = owner.normal_source.clone();
    let mut normal_source_guard = normal_source
        .as_ref()
        .map(|source| source.lock().unwrap_or_else(|e| e.into_inner()));
    let revoked_normal = owner.normal_future_items();
    let _saving = crate::SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut normal = owner.normal_items();
    preserve_claims(&mut normal, &revoked_normal);
    if !allow_non_funkot {
        let overrides = store::load_overrides(&owner.data);
        normal.retain(|item| {
            !gated_non_funkot_for_reconfigure(&item.path, &owner.cache, &overrides)
                || queue_transition(
                    item.entry_id.as_str(),
                    true,
                    QueueEvent::AdmissionDisabled(item.entry_id.as_str()),
                )
                .present
        });
    }
    let previous_catalog = owner.catalog.clone();
    let mut next_catalog = previous_catalog.clone();
    owner.capture_normal(&mut next_catalog, Some(normal.clone()));

    let updated_session = if revoked_normal.is_empty() {
        None
    } else {
        let session = crate::control()
            .session
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut updated = session.clone();
        updated.in_flight.retain(|item| {
            !revoked_normal
                .iter()
                .any(|claim| claim.entry_id == item.entry_id)
        });
        Some(updated)
    };
    let queue_snapshot = normal.to_vec();
    let catalog_snapshot = next_catalog.clone();
    let saved = owner.disk.update(|state| {
        if let Some(session) = updated_session.clone() {
            state.session = session;
        }
        state.queue = queue_snapshot;
        state.catalog = catalog_snapshot;
        persist_settings(&mut state.settings)
            .map_err(|message| PlaylistError::PersistFailed { message })
    });
    if let Err(error) = saved {
        drop(_saving);
        let mut render = playback.render.lock().unwrap_or_else(|e| e.into_inner());
        render.abort(token);
        playback.publish_engine_observation(&render.engine);
        return Err(error.into());
    }
    if let Some(session) = updated_session {
        *crate::control()
            .session
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = session;
    }
    owner.catalog = next_catalog;
    owner.progress_error = false;
    crate::ALLOW_NON_FUNKOT.store(allow_non_funkot, Ordering::Relaxed);
    let current_index = owner.current_index;
    for (index, claim) in owner.claims.iter_mut() {
        if Some(*index) != current_index && claim.live {
            claim.cancelled = true;
            claim.live = false;
        }
    }
    let blocked = std::mem::take(&mut owner.admission_blocked);
    for (_, entry) in blocked {
        if owner.availability.get(&entry) == Some(&("unplayable".into(), "non_funkot".into())) {
            owner.availability.remove(&entry);
        }
    }
    queue::restore_all(&owner.queue, normal);
    owner.epoch = next_epoch;
    owner.exhausted = false;
    if let Some(normal_source) = normal_source_guard.as_mut() {
        normal_source.epoch = next_epoch;
    }
    drop(normal_source_guard);
    drop(_saving);

    let retired = crate::commit_future_update_on(playback, token, prepared);
    crate::control()
        .yield_for_loader
        .store(true, Ordering::Relaxed);
    drop(owner);
    drop(retired);
    Ok(())
}
pub fn started(index: usize) -> Option<QueueOrigin> {
    if let Some(s) = existing() {
        let mut owner = s.lock().unwrap_or_else(|e| e.into_inner());
        let origin = owner
            .claims
            .get(&index)
            .filter(|claim| !claim.cancelled && claim.source.is_none())
            .map(|claim| claim.item.origin);
        owner.observe_started(index, crate::runtime().playback.get());
        return origin;
    }
    None
}
pub fn current_queue_origin() -> Option<QueueOrigin> {
    let service = existing()?;
    let owner = service.lock().unwrap_or_else(|e| e.into_inner());
    let claim = owner.claims.get(&owner.current_index?)?;
    (claim.source.is_none() && !claim.cancelled).then_some(claim.item.origin)
}
pub fn failed(index: usize, message: &str) {
    if let Some(s) = existing() {
        s.lock()
            .unwrap_or_else(|e| e.into_inner())
            .failed(index, message);
    }
}
pub fn finished() {
    if let Some(s) = existing() {
        s.lock().unwrap_or_else(|e| e.into_inner()).reconcile();
    }
}

#[cfg(any(target_os = "android", test))]
pub fn add_notification_favorite(
    service: &Shared,
    track: TrackTarget,
) -> Result<CommandResult, CommandError> {
    static REQUEST_SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if track.expected_hash.as_deref().is_none_or(str::is_empty) {
        return Err(error("identity_unavailable"));
    }
    let target = service.lock().unwrap_or_else(|e| e.into_inner()).target();
    command(
        service,
        Request {
            request_id: format!(
                "notification-favorite-{}",
                REQUEST_SEQUENCE.fetch_add(1, Ordering::Relaxed)
            ),
            target,
            action: Action::SetFavorite {
                track,
                favorite: true,
            },
        },
    )
}

/// Retries a failed progress save. The playback loop calls this on the same
/// tick as session-save retry.
pub fn retry_progress(service: &Shared) {
    let mut owner = service.lock().unwrap_or_else(|e| e.into_inner());
    if owner.progress_error {
        owner.save_progress();
    }
}

/// Gives manual additions the next slot once swapping it is safe.
///
/// An append keeps a prepared automatic pick when it cannot replace it then
/// (an audition, a pending navigation, fewer than [`crate::SWAP_DEADLINE_SECS`]
/// to the transition). The playback loop calls this every tick to retry.
pub fn retry_manual_priority(service: &Shared, playback: Option<&crate::Playback>) {
    if crate::control().auditioning() || crate::control().audition_preparing.load(Ordering::Relaxed)
    {
        return;
    }
    if playback.is_some_and(|p| {
        let frames = crate::control()
            .frames_until_transition
            .load(Ordering::Relaxed);
        p.sample_rate != 0
            && frames != u64::MAX
            && (frames as f64 / p.sample_rate as f64) <= crate::SWAP_DEADLINE_SECS
    }) {
        return;
    }
    let target = {
        let owner = service.lock().unwrap_or_else(|e| e.into_inner());
        if owner.active().is_some() || !queue::manual_priority_needed(&owner.queue) {
            return;
        }
        owner.target()
    };
    static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let request = Request {
        request_id: format!(
            "manual-priority-{}",
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ),
        target,
        action: Action::PrioritizeManual,
    };
    if let Err(reason) = command_with(service, request, playback) {
        log::debug!("manual priority deferred: {}", reason.code);
    }
}

pub fn command(service: &Shared, request: Request) -> Result<CommandResult, CommandError> {
    use funkot_player_core::ports::driving::source_order::PlaybackSource;
    NativeOrder(service).switch_source(request)
}
struct NativeOrder<'a>(&'a Shared);
impl funkot_player_core::ports::driving::source_order::PlaybackSource for NativeOrder<'_> {
    type Order = Request;
    type Receipt = CommandResult;
    type Error = CommandError;
    fn switch_source(&mut self, request: Request) -> Result<CommandResult, CommandError> {
        wait_for_first_track(&request, || {
            std::thread::sleep(std::time::Duration::from_millis(250))
        });
        command_with(self.0, request, crate::runtime().playback.get())
    }
}
fn wait_for_first_track(request: &Request, mut wait: impl FnMut()) {
    if request.target.playlist_id.is_none()
        && matches!(&request.action, Action::Append { mode, .. } if matches!(mode.as_str(), "many" | "arrivals"))
    {
        let until = std::time::Instant::now() + crate::STARTUP_WAIT;
        while crate::control()
            .first_track_preparing
            .load(Ordering::Relaxed)
            && matches!(
                crate::control().phase(),
                crate::Phase::Starting | crate::Phase::Playing | crate::Phase::Stalled
            )
            && std::time::Instant::now() < until
        {
            wait();
        }
    }
}

fn command_with(
    service: &Shared,
    request: Request,
    playback: Option<&crate::Playback>,
) -> Result<CommandResult, CommandError> {
    if request.request_id.trim().is_empty() {
        return Err(error("invalid_input"));
    }
    let fingerprint = serde_json::to_string(&request).unwrap();
    let mut bulk = None;
    let mut owner = loop {
        let owner = service.lock().unwrap_or_else(|e| e.into_inner());
        match owner.recovery_status() {
            crate::playback_state::PlaybackRecoveryStatus::Ready => {}
            crate::playback_state::PlaybackRecoveryStatus::Blocked {
                reason: LoadState::Stale,
                ..
            } => {
                return Err(error("stale"));
            }
            crate::playback_state::PlaybackRecoveryStatus::LegacyNormalConflict { .. }
            | crate::playback_state::PlaybackRecoveryStatus::Blocked { .. } => {
                return Err(error("store_read_only"));
            }
        }
        if let Some((old, receipt)) = owner.receipts.get(&request.request_id) {
            return if old == &fingerprint {
                Ok(receipt.clone())
            } else {
                Err(error("stale"))
            };
        }
        let Action::Append { tracks, mode } = &request.action else {
            break owner;
        };
        if request.target.playlist_id.is_some() || mode == "single" {
            break owner;
        }
        if !matches!(mode.as_str(), "many" | "arrivals") {
            return Err(error("invalid_input"));
        }
        if owner.target() != request.target {
            return Err(error("stale"));
        }
        let allow = crate::ALLOW_NON_FUNKOT.load(Ordering::Relaxed);
        if let Some((previous, _, _)) = &bulk {
            if *previous == allow {
                break owner;
            }
        }
        let (cache, data) = (owner.cache.clone(), owner.data.clone());
        drop(owner);
        #[cfg(test)]
        DURING_APPEND.with(|slot| {
            if let Some(hook) = slot.take() {
                hook();
            }
        });
        let overrides = (!allow).then(|| store::load_overrides(&data));
        let mut seen = std::collections::HashSet::new();
        let mut rejected = 0;
        let mut items = Vec::new();
        for track in tracks {
            let path = Path::new(&track.path);
            if overrides
                .as_ref()
                .is_some_and(|rules| crate::gated_with_overrides(path, &cache, &data, rules))
            {
                rejected += 1;
            } else if seen.insert(path) {
                let item = QueueItem::manual(path.to_owned());
                let id = item.entry_id.as_str();
                if queue_transition(id, false, QueueEvent::UserAdd(id)).present {
                    items.push(item);
                }
            }
        }
        bulk = Some((allow, items, rejected));
    };
    owner.reconcile_with(playback);
    let normal_source = owner.normal_source.clone();
    let mut normal_source_guard = normal_source
        .as_ref()
        .map(|source| source.lock().unwrap_or_else(|e| e.into_inner()));
    if owner.target() != request.target {
        return Err(error("stale"));
    }
    let old_normal = owner.normal_items();
    let mut next = owner.catalog.clone();
    let mut normal = owner.normal_items_for_update()?;
    let _normal_only = owner.active().is_none()
        && matches!(
            &request.action,
            Action::Append { .. } | Action::QueueMove { .. } | Action::QueueRemove { .. }
        );
    let append_action = matches!(&request.action, Action::Append { .. })
        || owner.active() == Some(FAVORITES_ID)
            && matches!(&request.action, Action::SetFavorite { favorite: true, .. });
    let normal_append = owner.active().is_none() && append_action;
    let prioritize = matches!(&request.action, Action::PrioritizeManual);
    let mut result = CommandResult::default();
    let mut removed = None;
    let mut undo_used = None;
    let mut removed_normal = None;
    let mut force_source = false;
    let mut retired = None;
    match request.action {
        Action::Create { name } => {
            result.created_id = Some(next.create(name, vec![])?);
        }
        Action::SaveQueue { name } => {
            if owner.active().is_some() {
                return Err(error("stale"));
            }
            let _index = crate::INDEX_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let mut index = store::load_hash_index(&owner.data).index;
            let tracks = normal
                .iter()
                .map(|item| {
                    owner.track_ref_in_index(
                        &TrackTarget {
                            path: item.path.to_string_lossy().into(),
                            expected_hash: None,
                        },
                        &mut index,
                    )
                })
                .collect::<Result<Vec<_>, _>>()?;
            drop(_index);
            result.created_id = Some(next.create(name, tracks)?);
        }
        Action::Select { id } => {
            force_source = next.active_id != id;
            next.select(id)?;
        }
        Action::Rename { id, name } => next.rename(&id, name)?,
        Action::Duplicate { id } => {
            result.created_id = Some(next.duplicate(&id)?);
        }
        Action::Delete { id, confirm_name } => {
            if next.definition(&id)?.name != confirm_name {
                return Err(error("stale"));
            }
            force_source = next.active_id.as_deref() == Some(id.as_str());
            next.delete(&id)?;
        }
        Action::Restart { id } => {
            next.restart(&id)?;
            force_source = owner.active() == Some(&id);
        }
        Action::Remove { id, entry_id } => {
            removed = Some((id.clone(), next.remove(&id, &entry_id)?));
            result.undo_id = Some(request.request_id.clone());
        }
        Action::UndoRemove { undo_id } => {
            let (id, entry) = owner
                .undo
                .get(&undo_id)
                .cloned()
                .ok_or_else(|| error("stale"))?;
            next.undo_remove(&id, entry)?;
            undo_used = Some(undo_id);
        }
        Action::Move {
            id,
            entry_id,
            to,
            scope,
        } => {
            if scope == "all" {
                next.move_entry(&id, &entry_id, to)?;
            } else if scope == "remaining" {
                let mut ids: Vec<_> = next
                    .remaining(&id)?
                    .into_iter()
                    .map(|e| e.entry_id)
                    .collect();
                let from = ids
                    .iter()
                    .position(|e| e == &entry_id)
                    .ok_or_else(|| error("stale"))?;
                if to >= ids.len() {
                    return Err(error("invalid_input"));
                }
                let entry = ids.remove(from);
                ids.insert(to, entry);
                next.reorder_remaining(&id, &ids)?;
            } else {
                return Err(error("invalid_input"));
            }
        }
        Action::SetFavorite { track, favorite } => {
            if favorite {
                let track = owner.track_ref(&track)?;
                result.added = next.append(FAVORITES_ID, vec![track])?.len();
                result.skipped = usize::from(result.added == 0);
                if result.added > 0 && owner.active() == Some(FAVORITES_ID) && owner.exhausted {
                    force_source = true;
                }
            } else {
                let hash = track
                    .expected_hash
                    .as_deref()
                    .filter(|hash| !hash.is_empty())
                    .ok_or_else(|| error("identity_unavailable"))?;
                if let Some(entry) = next.favorite(hash).cloned() {
                    next.remove(FAVORITES_ID, &entry.entry_id)?;
                } else {
                    result.skipped = 1;
                }
            }
        }
        Action::Append { tracks, .. } if bulk.is_some() => {
            let (_, mut items, rejected) = bulk.unwrap();
            let mut known: std::collections::HashSet<_> = normal.iter().map(|i| &i.path).collect();
            if let Some(current) = owner.current_index.and_then(|i| owner.claims.get(&i)) {
                known.insert(&current.item.path);
            }
            items.retain(|item| !known.contains(&item.path));
            result.added = items.len();
            result.rejected = rejected;
            result.skipped = tracks.len() - rejected - result.added;
            if !items.is_empty() {
                let at = normal
                    .iter()
                    .position(|i| i.origin == QueueOrigin::Automatic)
                    .unwrap_or(normal.len());
                normal.splice(at..at, items);
                next.revision += 1;
                force_source = owner.exhausted;
            }
        }
        Action::Append { tracks, mode } => {
            if !["single", "many", "arrivals"].contains(&mode.as_str()) {
                return Err(error("invalid_input"));
            }
            let overrides = (!crate::ALLOW_NON_FUNKOT.load(Ordering::Relaxed))
                .then(|| store::load_overrides(&owner.data));
            let active = owner.active().is_some();
            let _index_guard =
                active.then(|| crate::INDEX_LOCK.lock().unwrap_or_else(|e| e.into_inner()));
            let mut index = active.then(|| store::load_hash_index(&owner.data).index);
            let mut accepted = Vec::new();
            for track in tracks {
                let path = PathBuf::from(&track.path);
                if overrides.as_ref().is_some_and(|rules| {
                    crate::gated_with_overrides(&path, &owner.cache, &owner.data, rules)
                }) {
                    result.rejected += 1;
                    continue;
                }
                if let Some(index) = index.as_mut() {
                    accepted.push(owner.track_ref_in_index(&track, index)?);
                } else {
                    let at = normal
                        .iter()
                        .position(|i| i.origin == QueueOrigin::Automatic)
                        .unwrap_or(normal.len());
                    let item = QueueItem::manual(path);
                    if queue_transition(
                        item.entry_id.as_str(),
                        false,
                        QueueEvent::UserAdd(item.entry_id.as_str()),
                    )
                    .present
                    {
                        normal.insert(at, item);
                    }
                }
                result.added += 1;
            }
            drop(index);
            drop(_index_guard);
            if let Some(id) = next.active_id.clone() {
                if !accepted.is_empty() {
                    let added = next.append(&id, accepted)?.len();
                    result.skipped += result.added - added;
                    result.added = added;
                }
            } else if result.added > 0 {
                next.revision += 1;
            }
            if result.added > 0 && owner.exhausted {
                force_source = true;
            }
        }
        Action::QueueMove { from, to, expect } => {
            if owner.active().is_some() || normal.get(from) != Some(&expect) {
                return Err(error("stale"));
            }
            if to >= normal.len() || normal[to].origin != expect.origin {
                return Err(error("invalid_input"));
            }
            let item = normal.remove(from);
            normal.insert(to, item);
            next.revision += 1;
        }
        Action::PrioritizeManual => {
            if owner.active().is_some() {
                return Err(error("stale"));
            }
            let before = normal.clone();
            normal.sort_by_key(|item| item.origin == QueueOrigin::Automatic);
            if normal == before {
                return Err(error("stale"));
            }
            next.revision += 1;
        }
        Action::QueueRemove { index, expect } => {
            if owner.active().is_some() || normal.get(index) != Some(&expect) {
                return Err(error("stale"));
            }
            if !queue_transition(
                expect.entry_id.as_str(),
                true,
                QueueEvent::UserDelete(expect.entry_id.as_str()),
            )
            .present
            {
                normal.remove(index);
            }
            removed_normal = Some(expect);
            next.revision += 1;
        }
    }
    if force_source && !append_action && owner.current_index.is_none() {
        if let Some(current) = owner
            .restored
            .as_ref()
            .filter(|c| c.origin == PlaybackOrigin::Normal)
        {
            if let Some(item) = current.queue_item.as_ref() {
                normal.retain(|candidate| candidate.entry_id != item.entry_id);
            }
            normal.insert(
                0,
                QueueItem::with_origin(
                    current.track_ref.preferred_path.clone(),
                    current.queue_origin.unwrap_or(QueueOrigin::Manual),
                ),
            );
        } else if let Some(claim) = owner
            .claims
            .values()
            .find(|c| c.restoring && c.source.is_none() && c.live && !c.cancelled)
        {
            normal.insert(0, claim.item.clone());
        }
    }
    let future = owner.future_claims();
    let normal_claims = owner.normal_future_items();
    if (normal_append || prioritize) && !normal_claims.is_empty() {
        if let Some(playback) = playback {
            let render = playback.render.lock().unwrap_or_else(|e| e.into_inner());
            let frames = render.engine.frames_until_transition().unwrap_or(u64::MAX);
            let safe = !crate::control().auditioning()
                && !crate::control().audition_preparing.load(Ordering::Relaxed)
                && render.audition.is_none()
                && playback.sample_rate != 0
                && frames as f64 / playback.sample_rate as f64 > crate::SWAP_DEADLINE_SECS;
            if !safe && prioritize {
                return Err(error("busy"));
            }
            if !safe {
                preserve_claims(&mut normal, &normal_claims);
            }
        }
    }
    let invalidates_claim = if let Some(id) = next.active_id.as_deref() {
        let remaining = next.remaining(id)?;
        let expected: Vec<_> = remaining.iter().map(|e| e.entry_id.as_str()).collect();
        let actual: Vec<_> = future
            .iter()
            .filter(|(_, c)| c.source.as_deref() == Some(id))
            .filter_map(|(_, c)| c.entry.as_deref())
            .collect();
        expected.get(..actual.len()) != Some(actual.as_slice())
    } else {
        normal.get(..normal_claims.len()) != Some(normal_claims.as_slice())
    };
    if playback.is_none() && owner.normal_source.is_some() && (force_source || invalidates_claim) {
        return Err(error("busy"));
    }
    let mut replace = (force_source || invalidates_claim) && playback.is_some();
    let next_epoch = owner.epoch + usize::from(replace) as u64;
    let mut prepared = if replace {
        Some(
            PreparedSourceReplacement::new(Box::new(
                ManagedSource {
                    service: service.clone(),
                    epoch: next_epoch,
                }
                .into_engine_source()
                .map_err(|_| error("busy"))?,
            ))
            .map_err(|_| error("busy"))?,
        )
    } else {
        None
    };
    let fence = if replace {
        let playback = playback.unwrap();
        let mut render = playback.render.lock().unwrap_or_else(|e| e.into_inner());
        let token = if crate::control().auditioning()
            || crate::control().audition_preparing.load(Ordering::Relaxed)
            || render.audition.is_some()
        {
            Err(error("auditioning"))
        } else {
            render.begin().map_err(|reason| {
                if reason == FutureUpdateBusy::Transition && playback.paused.load(Ordering::Relaxed)
                {
                    error("transition_paused")
                } else {
                    reason.into()
                }
            })
        };
        match token {
            Ok(token) => {
                if token.current_index() != owner.current_index {
                    render.abort(token);
                    playback.publish_engine_observation(&render.engine);
                    return Err(error("stale"));
                }
                Some(token)
            }
            Err(_) if normal_append && !force_source => {
                preserve_claims(&mut normal, &normal_claims);
                replace = false;
                prepared = None;
                None
            }
            Err(reason) => return Err(reason),
        }
    } else {
        None
    };
    owner.capture_normal(&mut next, Some(normal.clone()));
    if force_source && !append_action && owner.current_index.is_none() {
        next.current = None;
    }
    let _saving = crate::SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let offline = owner.normal_source.is_none();
    let mut updated_session =
        if !offline && ((replace && !normal_claims.is_empty()) || removed_normal.is_some()) {
            let session = crate::control()
                .session
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let mut updated = session.clone();
            updated.in_flight.retain(|item| {
                !(replace
                    && normal_claims
                        .iter()
                        .any(|claim| claim.entry_id == item.entry_id))
                    && !removed_normal
                        .as_ref()
                        .is_some_and(|removed| removed.entry_id == item.entry_id)
            });
            Some(updated)
        } else {
            None
        };
    let queue_snapshot = normal.to_vec();
    let catalog_snapshot = next.clone();
    let saved = owner.disk.update(|state| {
        if offline {
            state.session.in_flight.clear();
            updated_session = Some(state.session.clone());
        } else if let Some(session) = updated_session.clone() {
            state.session = session;
        }
        state.queue = queue_snapshot;
        state.catalog = catalog_snapshot;
        Ok(())
    });
    if let Ok(()) = saved {
        if let Some(session) = updated_session {
            *crate::control()
                .session
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = session;
        }
    }
    if let Err(failure) = saved {
        drop(_saving);
        if let Some(token) = fence {
            let playback = playback.unwrap();
            let mut render = playback.render.lock().unwrap_or_else(|e| e.into_inner());
            render.abort(token);
            playback.publish_engine_observation(&render.engine);
        }
        return Err(failure.into());
    }
    owner.catalog = next;
    owner.progress_error = false;
    if force_source && !append_action && owner.current_index.is_none() {
        owner.restored = None;
    }
    if let Some(removed) = removed {
        owner.undo.insert(request.request_id.clone(), removed);
    }
    if let Some(id) = undo_used {
        owner.undo.remove(&id);
    }
    if replace {
        if append_action
            && owner.current_index.is_none()
            && owner
                .claims
                .values()
                .any(|c| c.restoring && c.live && !c.cancelled)
        {
            owner.restored = owner.catalog.current.clone();
        }
        let current_index = owner.current_index;
        for (i, claim) in owner.claims.iter_mut() {
            if Some(*i) != current_index && claim.live {
                claim.cancelled = true;
                claim.live = false;
            }
        }
        queue::restore_all(&owner.queue, normal);
        owner.epoch = next_epoch;
        owner.exhausted = false;
        if let Some(normal_source) = normal_source_guard.as_mut() {
            normal_source.epoch = next_epoch;
        }
        drop(normal_source_guard);
        drop(_saving);
        let playback = playback.unwrap();
        retired = Some(crate::commit_future_update_on(
            playback,
            fence.unwrap(),
            prepared.unwrap(),
        ));
    } else if normal != old_normal {
        queue::replace_pending(&owner.queue, normal);
        drop(normal_source_guard);
        drop(_saving);
    } else {
        drop(normal_source_guard);
        drop(_saving);
    }
    if force_source && playback.is_none() {
        owner.ended = false;
    }
    if append_action && result.added > 0 && owner.active().is_some() {
        owner.ended = false;
    }
    owner
        .receipts
        .insert(request.request_id, (fingerprint, result.clone()));
    drop(owner);
    drop(retired);
    Ok(result)
}

fn gated_non_funkot_for_reconfigure(
    path: &Path,
    cache: &Path,
    overrides: &store::Overrides,
) -> bool {
    let Ok(hash) = funkot_core::cache::content_hash(path) else {
        return false;
    };
    let Some(analysis) = crate::analyzed_cache_entry(cache, &hash) else {
        return false;
    };
    let override_funkot = overrides.get(&hash).and_then(|entry| entry.funkot);
    !store::effective_is_funkot(analysis.is_funkot, override_funkot)
}

fn merge_normal_items(
    mut canonical: Vec<QueueItem>,
    live: impl IntoIterator<Item = QueueItem>,
) -> Vec<QueueItem> {
    let mut known = canonical
        .iter()
        .map(|item| item.entry_id.clone())
        .collect::<std::collections::HashSet<_>>();
    for item in live {
        if known.insert(item.entry_id.clone()) {
            canonical.push(item);
        }
    }
    canonical
}

fn preserve_claims(normal: &mut Vec<QueueItem>, claims: &[QueueItem]) {
    for claim in claims {
        if let Some(at) = normal.iter().position(|item| item == claim) {
            normal.remove(at);
        }
    }
    normal.splice(..0, claims.iter().cloned());
}

#[cfg(test)]
mod tests;

use crate::ports::driven::persistence::{FilePersistence, Persistence};
use std::collections::HashMap;
#[cfg(test)]
use std::fs;
use std::fs::File;
use std::io;
#[cfg(any(test, feature = "test-support"))]
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, Weak};

use crate::playback_recovery::{
    classify_legacy_normal, restore_missing_current_identity, IdentityRestoration,
    LegacyNormalImport,
};
use crate::playlists::{Catalog, LoadState, PlaylistError};
use crate::queue::QueueItem;
use crate::store::{Session, Settings, QUEUE_FILE, SESSION_FILE, SETTINGS_FILE};

pub(crate) const FILE_NAME: &str = "playback-state.json";

pub const PLAYBACK_STATE_SCHEMA_VERSION: u32 = 1;
#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static FAIL_PERSIST_STAGE: std::cell::Cell<Option<u8>> = const { std::cell::Cell::new(None) };
    static CRASH_STAGE: std::cell::Cell<Option<u8>> = const { std::cell::Cell::new(None) };
}
#[cfg(any(test, feature = "test-support"))]
pub fn set_fail_persist_stage(stage: u8) {
    FAIL_PERSIST_STAGE.with(|failure| failure.set(Some(stage)));
}
#[cfg(any(test, feature = "test-support"))]
pub fn set_crash_stage(stage: u8) {
    CRASH_STAGE.with(|cut| cut.set(Some(stage)));
}
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn fail_persist_stage(stage: u8) -> io::Result<()> {
    if FAIL_PERSIST_STAGE.with(|failure| {
        if failure.get() == Some(stage) {
            failure.set(None);
            true
        } else {
            false
        }
    }) {
        Err(io::Error::other("injected playback-state persist failure"))
    } else {
        Ok(())
    }
}
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn park_at_crash_stage(stage: u8) {
    if CRASH_STAGE.with(|cut| cut.get() == Some(stage)) {
        let mut stdout = io::stdout();
        writeln!(stdout, "playback-cut:{stage}").expect("write crash-cut handshake");
        stdout.flush().expect("flush crash-cut handshake");
        loop {
            std::thread::park();
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PlaybackState {
    pub schema_version: u32,
    pub revision: u64,
    pub queue: Vec<QueueItem>,
    pub session: Session,
    pub catalog: Catalog,
    pub settings: Settings,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PlaybackRecoveryStatus {
    Ready,
    LegacyNormalConflict {
        token: u64,
        queue_file_items: usize,
        catalog_normal_items: usize,
    },
    Blocked {
        reason: LoadState,
        /// The affected file.
        scope: &'static str,
        /// The supported generations: the unversioned files and this schema version.
        supported: (&'static str, u32),
    },
}

impl From<PlaybackLoadReport> for PlaybackRecoveryStatus {
    fn from(report: PlaybackLoadReport) -> Self {
        Self::Blocked {
            reason: report.reason,
            scope: report.scope,
            supported: report.supported,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LegacyNormalChoice {
    QueueFile,
    CatalogNormal,
}

impl Default for PlaybackState {
    fn default() -> Self {
        Self {
            schema_version: PLAYBACK_STATE_SCHEMA_VERSION,
            revision: 0,
            queue: Vec::new(),
            session: Session::new(),
            catalog: Catalog::default(),
            settings: Settings::default(),
        }
    }
}

impl PlaybackState {
    fn validate(&self) -> Result<(), PlaylistError> {
        if self.schema_version != PLAYBACK_STATE_SCHEMA_VERSION {
            return Err(PlaylistError::StoreReadOnly {
                state: LoadState::UnsupportedSchema,
            });
        }
        self.catalog.validate()?;
        if self.catalog.current.as_ref().is_some_and(|current| {
            current.origin == crate::playlists::PlaybackOrigin::Normal
                && current.queue_item.is_none()
        }) {
            return Err(PlaylistError::PersistFailed {
                message: "normal current occurrence is missing its durable queue identity".into(),
            });
        }
        validate_occurrences(&self.queue, &self.session.in_flight)
            .map_err(|message| PlaylistError::PersistFailed { message })?;
        if let Some(normal) = &self.catalog.normal {
            validate_occurrences(&normal.items, &self.queue)
                .map_err(|message| PlaylistError::PersistFailed { message })?;
            validate_occurrences(&normal.items, &self.session.in_flight)
                .map_err(|message| PlaylistError::PersistFailed { message })?;
        }
        if let Some(current) = self
            .catalog
            .current
            .as_ref()
            .filter(|current| current.origin == crate::playlists::PlaybackOrigin::Normal)
        {
            let item = current.queue_item.as_ref().unwrap();
            let conflict = item.entry_id.trim().is_empty()
                || item.path != current.track_ref.preferred_path
                || current
                    .queue_origin
                    .is_some_and(|origin| origin != item.origin)
                || self
                    .queue
                    .iter()
                    .chain(self.session.in_flight.iter())
                    .chain(
                        self.catalog
                            .normal
                            .iter()
                            .flat_map(|normal| normal.items.iter()),
                    )
                    .any(|other| {
                        other.entry_id == item.entry_id
                            && (other.path != item.path || other.origin != item.origin)
                    });
            if conflict {
                return Err(PlaylistError::PersistFailed {
                    message: "normal current occurrence conflicts with saved identity".into(),
                });
            }
        }
        Ok(())
    }
}

fn validate_occurrences(queue: &[QueueItem], in_flight: &[QueueItem]) -> Result<(), String> {
    let mut seen = HashMap::new();
    for item in queue {
        if item.entry_id.trim().is_empty() {
            return Err("blank queue occurrence id".into());
        }
        if seen.insert(item.entry_id.clone(), item).is_some() {
            return Err("duplicate queue occurrence id".into());
        }
    }
    let mut session_ids = HashMap::new();
    for item in in_flight {
        if item.entry_id.trim().is_empty() {
            return Err("blank session occurrence id".into());
        }
        if session_ids.insert(item.entry_id.clone(), item).is_some() {
            return Err("duplicate session occurrence id".into());
        }
        if let Some(queue_item) = seen.get(&item.entry_id) {
            if queue_item.path != item.path || queue_item.origin != item.origin {
                return Err("queue/session occurrence id conflicts".into());
            }
        }
    }
    Ok(())
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct PlaybackLoadReport {
    pub reason: LoadState,
    pub scope: &'static str,
    pub supported: (&'static str, u32),
}

impl PlaybackLoadReport {
    fn new(scope: &'static str, reason: LoadState) -> Self {
        Self {
            reason,
            scope,
            supported: ("legacy", PLAYBACK_STATE_SCHEMA_VERSION),
        }
    }
}

impl From<LoadState> for PlaybackLoadReport {
    fn from(reason: LoadState) -> Self {
        Self::new(FILE_NAME, reason)
    }
}

#[derive(Clone)]
pub struct PlaybackStore {
    dir: PathBuf,
    state: Arc<Mutex<StoreState>>,
    _lock: Arc<Option<File>>,
    persistence: Arc<dyn Persistence>,
}

// The mutex already owns this state on the heap. Keep snapshots inline.
#[allow(clippy::large_enum_variant)]
enum StoreState {
    Ready {
        snapshot: PlaybackState,
        bytes: Option<Vec<u8>>,
        load_state: LoadState,
    },
    LegacyNormalConflict(LegacyNormalConflict),
    ReadOnly(PlaybackLoadReport),
}

const CATALOG_FILE: &str = "playlists.json";

#[derive(PartialEq)]
struct LegacyFile {
    name: &'static str,
    bytes: Option<Vec<u8>>,
}

impl LegacyFile {
    fn parse<T>(
        &self,
        decode: fn(Option<&[u8]>) -> Result<T, LoadState>,
    ) -> Result<T, PlaybackLoadReport> {
        decode(self.bytes.as_deref()).map_err(|reason| PlaybackLoadReport::new(self.name, reason))
    }
}

#[derive(PartialEq)]
struct LegacySources {
    queue: LegacyFile,
    session: LegacyFile,
    catalog: LegacyFile,
    settings: LegacyFile,
}

impl LegacySources {
    fn read(dir: &Path, persistence: &dyn Persistence) -> Result<Self, PlaybackLoadReport> {
        let read = |name| {
            persistence
                .read_optional(dir, name)
                .map(|bytes| LegacyFile { name, bytes })
                .map_err(|_| PlaybackLoadReport::new(name, LoadState::IoError))
        };
        Ok(Self {
            queue: read(QUEUE_FILE)?,
            session: read(SESSION_FILE)?,
            catalog: read(CATALOG_FILE)?,
            settings: read(SETTINGS_FILE)?,
        })
    }
    fn matches(&self, dir: &Path, persistence: &dyn Persistence) -> Result<bool, LoadState> {
        Ok(persistence
            .load(dir)
            .map_err(|_| LoadState::IoError)?
            .is_none()
            && *self == Self::read(dir, persistence).map_err(|report| report.reason)?)
    }
}

struct LegacyNormalConflict {
    token: u64,
    queue_snapshot: PlaybackState,
    catalog_snapshot: PlaybackState,
    sources: LegacySources,
}

// Both variants move owned snapshots into StoreState without another allocation.
#[allow(clippy::large_enum_variant)]
enum ReadSnapshot {
    Snapshot {
        load_state: LoadState,
        snapshot: PlaybackState,
        bytes: Option<Vec<u8>>,
    },
    LegacyNormalConflict(LegacyNormalConflict),
}

static STORES: LazyLock<Mutex<HashMap<PathBuf, Weak<PlaybackStore>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_RECOVERY_TOKEN: AtomicU64 = AtomicU64::new(1);

/// Keep store opens excluded until a forked child confirms exec, which closes inherited flock handles.
#[cfg(any(test, feature = "test-support"))]
#[must_use]
pub fn process_spawn_guard() -> impl Drop {
    STORES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl PlaybackStore {
    pub fn open(dir: impl Into<PathBuf>) -> Arc<Self> {
        Self::open_with(dir.into(), Arc::new(FilePersistence))
    }
    pub fn open_with(dir: PathBuf, persistence: Arc<dyn Persistence>) -> Arc<Self> {
        let mut stores = STORES
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(store) = stores.get(&dir).and_then(Weak::upgrade) {
            return store;
        }
        let (lock, state) = match persistence.acquire_lock(&dir) {
            Ok(lock) => match read_snapshot_or_legacy(&dir, persistence.as_ref()) {
                Ok(ReadSnapshot::Snapshot {
                    load_state: LoadState::Missing,
                    snapshot,
                    ..
                }) => {
                    let bytes = serde_json::to_vec_pretty(&snapshot)
                        .map_err(|_| LoadState::IoError)
                        .and_then(|bytes| {
                            persistence
                                .save_if_unchanged(&dir, None, &bytes)
                                .map(|()| bytes)
                                .map_err(|e| match e {
                                    PlaylistError::Stale => LoadState::Stale,
                                    _ => LoadState::IoError,
                                })
                        });
                    match bytes {
                        Ok(bytes) => (
                            Some(lock),
                            StoreState::Ready {
                                snapshot,
                                bytes: Some(bytes),
                                load_state: LoadState::Ready,
                            },
                        ),
                        Err(reason) => (Some(lock), StoreState::ReadOnly(reason.into())),
                    }
                }
                Ok(ReadSnapshot::Snapshot {
                    load_state,
                    snapshot,
                    bytes,
                }) => (
                    Some(lock),
                    StoreState::Ready {
                        snapshot,
                        bytes,
                        load_state,
                    },
                ),
                Ok(ReadSnapshot::LegacyNormalConflict(conflict)) => {
                    (Some(lock), StoreState::LegacyNormalConflict(conflict))
                }
                Err(state) => (Some(lock), StoreState::ReadOnly(state)),
            },
            Err(error) => (
                None,
                StoreState::ReadOnly(PlaybackLoadReport::new(
                    crate::ports::driven::persistence::LOCK_NAME,
                    if error.kind() == io::ErrorKind::WouldBlock {
                        LoadState::Busy
                    } else {
                        LoadState::IoError
                    },
                )),
            ),
        };
        let store = Arc::new(Self {
            dir: dir.clone(),
            state: Arc::new(Mutex::new(state)),
            _lock: Arc::new(lock),
            persistence,
        });
        stores.insert(dir, Arc::downgrade(&store));
        store
    }

    pub fn load_state(&self) -> LoadState {
        self.load_report().reason
    }

    /// The unversioned four-file set is the only supported predecessor.
    pub fn load_report(&self) -> PlaybackLoadReport {
        let state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if snapshot_bytes_changed(&self.dir, &state, self.persistence.as_ref()) {
            return LoadState::Stale.into();
        }
        match &*state {
            StoreState::Ready { load_state, .. } => load_state.clone().into(),
            StoreState::LegacyNormalConflict(_) => LoadState::LegacyNormalConflict.into(),
            StoreState::ReadOnly(report) => report.clone(),
        }
    }

    pub fn recovery_status(&self) -> PlaybackRecoveryStatus {
        let state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if snapshot_bytes_changed(&self.dir, &state, self.persistence.as_ref()) {
            return PlaybackLoadReport::from(LoadState::Stale).into();
        }
        match &*state {
            StoreState::Ready { .. } => PlaybackRecoveryStatus::Ready,
            StoreState::LegacyNormalConflict(conflict) => {
                PlaybackRecoveryStatus::LegacyNormalConflict {
                    token: conflict.token,
                    queue_file_items: conflict.queue_snapshot.queue.len(),
                    catalog_normal_items: conflict.catalog_snapshot.queue.len(),
                }
            }
            StoreState::ReadOnly(report) => report.clone().into(),
        }
    }

    pub fn snapshot(&self) -> Result<PlaybackState, PlaylistError> {
        let state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if snapshot_bytes_changed(&self.dir, &state, self.persistence.as_ref()) {
            return Err(PlaylistError::Stale);
        }
        match &*state {
            StoreState::Ready { snapshot, .. } => Ok(snapshot.clone()),
            StoreState::LegacyNormalConflict(_) => Err(PlaylistError::StoreReadOnly {
                state: LoadState::LegacyNormalConflict,
            }),
            StoreState::ReadOnly(report) => Err(PlaylistError::StoreReadOnly {
                state: report.reason.clone(),
            }),
        }
    }

    pub fn settings_snapshot(&self) -> Result<Settings, PlaylistError> {
        let state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match &*state {
            StoreState::Ready { snapshot, .. } => {
                if snapshot_bytes_changed(&self.dir, &state, self.persistence.as_ref()) {
                    Err(PlaylistError::Stale)
                } else {
                    Ok(snapshot.settings.clone())
                }
            }
            StoreState::LegacyNormalConflict(conflict) => match conflict
                .sources
                .matches(&self.dir, self.persistence.as_ref())
            {
                Ok(true) => Ok(conflict.queue_snapshot.settings.clone()),
                Ok(false) => Err(PlaylistError::Stale),
                Err(state) => Err(PlaylistError::StoreReadOnly { state }),
            },
            StoreState::ReadOnly(report) => Err(PlaylistError::StoreReadOnly {
                state: report.reason.clone(),
            }),
        }
    }

    pub fn reload(&self) -> Result<PlaybackState, PlaylistError> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if self._lock.is_none() {
            return Err(read_only(&state));
        }
        match read_snapshot_or_legacy(&self.dir, self.persistence.as_ref()).map_err(|report| {
            PlaylistError::StoreReadOnly {
                state: report.reason,
            }
        })? {
            ReadSnapshot::Snapshot {
                load_state,
                snapshot,
                bytes,
            } => {
                *state = StoreState::Ready {
                    snapshot: snapshot.clone(),
                    bytes,
                    load_state,
                };
                Ok(snapshot)
            }
            ReadSnapshot::LegacyNormalConflict(conflict) => {
                *state = StoreState::LegacyNormalConflict(conflict);
                Err(PlaylistError::StoreReadOnly {
                    state: LoadState::LegacyNormalConflict,
                })
            }
        }
    }

    pub fn update<R>(
        &self,
        mutate: impl FnOnce(&mut PlaybackState) -> Result<R, PlaylistError>,
    ) -> Result<R, PlaylistError> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let StoreState::Ready {
            snapshot, bytes, ..
        } = &*state
        else {
            return Err(read_only(&state));
        };
        let observed =
            self.persistence
                .load(&self.dir)
                .map_err(|_| PlaylistError::StoreReadOnly {
                    state: LoadState::IoError,
                })?;
        if &observed != bytes {
            return Err(PlaylistError::Stale);
        }
        let mut candidate = snapshot.clone();
        let value = mutate(&mut candidate)?;
        candidate.revision =
            candidate
                .revision
                .checked_add(1)
                .ok_or_else(|| PlaylistError::PersistFailed {
                    message: "playback state revision exhausted".into(),
                })?;
        candidate.validate()?;
        let encoded = serde_json::to_vec_pretty(&candidate).map_err(|error| {
            PlaylistError::PersistFailed {
                message: error.to_string(),
            }
        })?;
        self.persistence
            .save_if_unchanged(&self.dir, bytes.as_deref(), &encoded)?;
        *state = StoreState::Ready {
            snapshot: candidate,
            bytes: Some(encoded),
            load_state: LoadState::Ready,
        };
        Ok(value)
    }

    pub fn resolve_legacy_normal_conflict<R>(
        &self,
        token: u64,
        choice: LegacyNormalChoice,
        prepare: impl FnOnce(&mut PlaybackState) -> Result<R, PlaylistError>,
    ) -> Result<R, PlaylistError> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if self._lock.is_none() {
            return Err(read_only(&state));
        }
        let conflict = match &*state {
            StoreState::LegacyNormalConflict(conflict) => conflict,
            StoreState::ReadOnly(_) => return Err(read_only(&state)),
            StoreState::Ready { .. } => return Err(PlaylistError::Stale),
        };
        if conflict.token != token {
            return Err(PlaylistError::Stale);
        }
        match conflict
            .sources
            .matches(&self.dir, self.persistence.as_ref())
        {
            Ok(true) => {}
            Ok(false) => return Err(PlaylistError::Stale),
            Err(state) => return Err(PlaylistError::StoreReadOnly { state }),
        }
        let mut snapshot = match choice {
            LegacyNormalChoice::QueueFile => conflict.queue_snapshot.clone(),
            LegacyNormalChoice::CatalogNormal => conflict.catalog_snapshot.clone(),
        };
        let value = prepare(&mut snapshot)?;
        snapshot.validate()?;
        let encoded =
            serde_json::to_vec_pretty(&snapshot).map_err(|error| PlaylistError::PersistFailed {
                message: error.to_string(),
            })?;
        self.persistence
            .save_if_unchanged(&self.dir, None, &encoded)?;
        *state = StoreState::Ready {
            snapshot,
            bytes: Some(encoded),
            load_state: LoadState::Ready,
        };
        Ok(value)
    }
}

fn read_snapshot_or_legacy(
    dir: &Path,
    persistence: &dyn Persistence,
) -> Result<ReadSnapshot, PlaybackLoadReport> {
    let Some(bytes) = persistence.load(dir).map_err(|_| LoadState::IoError)? else {
        let sources = LegacySources::read(dir, persistence)?;
        let saved_queue = sources
            .queue
            .parse(crate::store::load_legacy_queue_strict)?;
        let session = sources
            .session
            .parse(crate::store::load_legacy_session_strict)?;
        let settings = sources
            .settings
            .parse(crate::store::load_legacy_settings_strict)?;
        let catalog = sources
            .catalog
            .parse(crate::playlists::load_legacy_catalog_strict)?;
        let legacy_normal_import = classify_legacy_normal(
            saved_queue.as_deref(),
            catalog
                .normal
                .as_ref()
                .map(|normal| normal.items.as_slice()),
        );
        let queue = saved_queue.unwrap_or_default();
        let mut snapshot = PlaybackState {
            queue,
            session,
            catalog,
            settings,
            ..PlaybackState::default()
        };
        match legacy_normal_import {
            LegacyNormalImport::KeepQueue => {}
            LegacyNormalImport::UseCatalog => {
                snapshot.queue = snapshot
                    .catalog
                    .normal
                    .as_ref()
                    .expect("legacy import selected a catalog normal queue")
                    .items
                    .clone();
            }
            LegacyNormalImport::Conflict => {
                let queue_snapshot =
                    legacy_normal_candidate(&snapshot, snapshot.queue.clone(), QUEUE_FILE)?;
                let catalog_items = snapshot
                    .catalog
                    .normal
                    .as_ref()
                    .expect("legacy conflict has normal queue")
                    .items
                    .clone();
                let catalog_snapshot =
                    legacy_normal_candidate(&snapshot, catalog_items, CATALOG_FILE)?;
                return Ok(ReadSnapshot::LegacyNormalConflict(LegacyNormalConflict {
                    token: next_recovery_token()?,
                    queue_snapshot,
                    catalog_snapshot,
                    sources,
                }));
            }
        }
        restore_legacy_normal_current_identity(&mut snapshot);
        let queue_source = match legacy_normal_import {
            LegacyNormalImport::UseCatalog => CATALOG_FILE,
            _ => QUEUE_FILE,
        };
        validate_legacy(&snapshot, queue_source)?;
        return Ok(ReadSnapshot::Snapshot {
            load_state: LoadState::Missing,
            snapshot,
            bytes: None,
        });
    };
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|_| LoadState::Corrupt)?;
    match value
        .get("schema_version")
        .and_then(serde_json::Value::as_u64)
    {
        Some(version) if version == u64::from(PLAYBACK_STATE_SCHEMA_VERSION) => {}
        Some(_) => return Err(LoadState::UnsupportedSchema.into()),
        None => return Err(LoadState::Corrupt.into()),
    }
    require_saved_occurrence_ids(&value)?;
    let snapshot: PlaybackState = serde_json::from_value(value).map_err(|_| LoadState::Corrupt)?;
    snapshot.validate().map_err(|error| match error {
        PlaylistError::StoreReadOnly { state } => state,
        _ => LoadState::Corrupt,
    })?;
    Ok(ReadSnapshot::Snapshot {
        load_state: LoadState::Ready,
        snapshot,
        bytes: Some(bytes),
    })
}

fn next_recovery_token() -> Result<u64, LoadState> {
    NEXT_RECOVERY_TOKEN
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |token| {
            token.checked_add(1)
        })
        .map_err(|_| LoadState::IoError)
}

fn legacy_normal_candidate(
    snapshot: &PlaybackState,
    items: Vec<QueueItem>,
    queue_source: &'static str,
) -> Result<PlaybackState, PlaybackLoadReport> {
    let mut candidate = snapshot.clone();
    candidate.queue = items.clone();
    candidate
        .catalog
        .normal
        .as_mut()
        .expect("legacy conflict has normal queue")
        .items = items;
    restore_legacy_normal_current_identity(&mut candidate);
    validate_legacy(&candidate, queue_source)?;
    Ok(candidate)
}

fn validate_legacy(
    snapshot: &PlaybackState,
    queue_source: &'static str,
) -> Result<(), PlaybackLoadReport> {
    snapshot.validate().map_err(|_| {
        // Only repeat the occurrence checks on failure to identify the bad input.
        let scope = if validate_occurrences(&snapshot.queue, &[]).is_err() {
            queue_source
        } else if validate_occurrences(&snapshot.queue, &snapshot.session.in_flight).is_err() {
            SESSION_FILE
        } else {
            CATALOG_FILE
        };
        PlaybackLoadReport::new(scope, LoadState::Corrupt)
    })
}

fn require_saved_occurrence_ids(value: &serde_json::Value) -> Result<(), LoadState> {
    let valid = |item: &serde_json::Value| {
        item.get("entry_id")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|id| !id.trim().is_empty())
    };
    for location in ["/queue", "/session/in_flight", "/catalog/normal/items"] {
        if let Some(items) = value.pointer(location) {
            if !items
                .as_array()
                .is_some_and(|items| items.iter().all(&valid))
            {
                return Err(LoadState::Corrupt);
            }
        }
    }
    if let Some(item) = value
        .pointer("/catalog/current/queue_item")
        .filter(|item| !item.is_null())
    {
        if !valid(item) {
            return Err(LoadState::Corrupt);
        }
    }
    Ok(())
}

fn restore_legacy_normal_current_identity(snapshot: &mut PlaybackState) {
    let Some(current) = snapshot.catalog.current.as_ref() else {
        return;
    };
    let normal = current.origin == crate::playlists::PlaybackOrigin::Normal;
    let matching_item = snapshot
        .session
        .in_flight
        .first()
        .filter(|item| {
            item.path == current.track_ref.preferred_path
                && Some(item.origin) == current.queue_origin
        })
        .cloned();
    let path = current.track_ref.preferred_path.clone();
    let origin = current
        .queue_origin
        .unwrap_or(crate::queue::QueueOrigin::Manual);
    match restore_missing_current_identity(
        normal,
        current.queue_item.as_ref(),
        matching_item,
        || QueueItem::with_origin(path, origin),
    ) {
        IdentityRestoration::Preserve => {}
        IdentityRestoration::Reuse(item) => {
            snapshot
                .catalog
                .current
                .as_mut()
                .expect("current remains present")
                .queue_item = Some(item);
        }
        IdentityRestoration::Create(item) => {
            snapshot
                .catalog
                .current
                .as_mut()
                .expect("current remains present")
                .queue_item = Some(item.clone());
            snapshot.session.in_flight.insert(0, item);
        }
    }
}

fn snapshot_bytes_changed(dir: &Path, state: &StoreState, persistence: &dyn Persistence) -> bool {
    let StoreState::Ready { bytes, .. } = state else {
        return false;
    };
    match persistence.load(dir) {
        Ok(observed) => &observed != bytes,
        Err(_) => true,
    }
}

fn read_only(state: &StoreState) -> PlaylistError {
    match state {
        StoreState::LegacyNormalConflict(_) => PlaylistError::StoreReadOnly {
            state: LoadState::LegacyNormalConflict,
        },
        StoreState::ReadOnly(report) => PlaylistError::StoreReadOnly {
            state: report.reason.clone(),
        },
        StoreState::Ready { .. } => unreachable!(),
    }
}

#[cfg(test)]
#[path = "playback_state_fault_tests.rs"]
mod fault_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    fn item(path: &str) -> QueueItem {
        QueueItem::manual(PathBuf::from(path))
    }

    #[test]
    fn imports_one_legacy_generation_once_and_preserves_duplicate_paths() {
        let dir = tempfile::tempdir().unwrap();
        let first = item("/music/repeated.flac");
        let second = item("/music/repeated.flac");
        assert_ne!(first.entry_id, second.entry_id);
        let queue_bytes = serde_json::to_vec_pretty(&vec![first.clone(), second.clone()]).unwrap();
        fs::write(dir.path().join("queue.json"), &queue_bytes).unwrap();
        let session = Session {
            in_flight: vec![first.clone()],
            paused: true,
        };
        fs::write(
            dir.path().join("session.json"),
            serde_json::to_vec_pretty(&session).unwrap(),
        )
        .unwrap();
        let settings = Settings {
            locale: Some("ja".into()),
            ..Settings::default()
        };
        fs::write(
            dir.path().join("settings.json"),
            serde_json::to_vec_pretty(&settings).unwrap(),
        )
        .unwrap();

        let store = PlaybackStore::open(dir.path());
        let snapshot = store.snapshot().unwrap();
        assert_eq!(snapshot.queue, vec![first.clone(), second.clone()]);
        assert_eq!(snapshot.session, session);
        assert_eq!(snapshot.settings, settings);
        assert_eq!(
            fs::read(dir.path().join("queue.json")).unwrap(),
            queue_bytes
        );
        assert!(dir.path().join(FILE_NAME).is_file());
        drop(store);

        let reopened = PlaybackStore::open(dir.path());
        let restored = crate::store::restored_pending(
            &reopened.snapshot().unwrap().session.in_flight,
            &reopened.snapshot().unwrap().queue,
        );
        assert_eq!(restored, vec![first, second]);
    }

    #[test]
    fn legacy_normal_current_adopts_only_a_matching_session_occurrence() {
        let dir = tempfile::tempdir().unwrap();
        let current = QueueItem::automatic(PathBuf::from("/music/current.flac"));
        let session = Session {
            in_flight: vec![current.clone()],
            paused: false,
        };
        fs::write(
            dir.path().join("session.json"),
            serde_json::to_vec_pretty(&session).unwrap(),
        )
        .unwrap();
        let catalog = Catalog {
            current: Some(crate::playlists::CurrentOccurrence {
                playlist_id: None,
                run_id: 0,
                entry_id: None,
                track_ref: crate::playlists::TrackRef {
                    content_hash: String::new(),
                    preferred_path: current.path.clone(),
                    title: String::new(),
                    artist: String::new(),
                },
                origin: crate::playlists::PlaybackOrigin::Normal,
                queue_origin: Some(current.origin),
                queue_item: None,
            }),
            ..Default::default()
        };
        fs::write(
            dir.path().join("playlists.json"),
            serde_json::to_vec_pretty(&catalog).unwrap(),
        )
        .unwrap();

        let snapshot = PlaybackStore::open(dir.path()).snapshot().unwrap();
        assert_eq!(
            snapshot.catalog.current.unwrap().queue_item,
            Some(current.clone())
        );
        assert_eq!(snapshot.session.in_flight, vec![current]);
    }

    #[test]
    fn legacy_normal_current_without_a_session_match_gets_one_persisted_identity() {
        let dir = tempfile::tempdir().unwrap();
        let unrelated = QueueItem::manual(PathBuf::from("/music/other.flac"));
        fs::write(
            dir.path().join("session.json"),
            serde_json::to_vec_pretty(&Session {
                in_flight: vec![unrelated.clone()],
                paused: false,
            })
            .unwrap(),
        )
        .unwrap();
        let catalog = Catalog {
            current: Some(crate::playlists::CurrentOccurrence {
                playlist_id: None,
                run_id: 0,
                entry_id: None,
                track_ref: crate::playlists::TrackRef {
                    content_hash: String::new(),
                    preferred_path: PathBuf::from("/music/current.flac"),
                    title: String::new(),
                    artist: String::new(),
                },
                origin: crate::playlists::PlaybackOrigin::Normal,
                queue_origin: Some(crate::queue::QueueOrigin::Manual),
                queue_item: None,
            }),
            ..Default::default()
        };
        fs::write(
            dir.path().join("playlists.json"),
            serde_json::to_vec_pretty(&catalog).unwrap(),
        )
        .unwrap();

        let store = PlaybackStore::open(dir.path());
        let snapshot = store.snapshot().unwrap();
        let current = snapshot.catalog.current.unwrap().queue_item.unwrap();
        assert_ne!(current.entry_id, unrelated.entry_id);
        assert_eq!(snapshot.session.in_flight[0], current);
        drop(store);
        assert_eq!(
            PlaybackStore::open(dir.path())
                .snapshot()
                .unwrap()
                .catalog
                .current
                .unwrap()
                .queue_item
                .unwrap()
                .entry_id,
            current.entry_id
        );
    }

    #[test]
    fn migrated_legacy_queue_is_imported_before_snapshot_creation() {
        let old = tempfile::tempdir().unwrap();
        let new = tempfile::tempdir().unwrap();
        let queued = item("/music/rescued.flac");
        fs::write(
            old.path().join("queue.json"),
            serde_json::to_vec_pretty(&vec![queued.clone()]).unwrap(),
        )
        .unwrap();
        crate::store::migrate_from(old.path(), new.path());
        assert!(!old.path().join("queue.json").exists());
        let snapshot = PlaybackStore::open(new.path()).snapshot().unwrap();
        assert_eq!(snapshot.queue, vec![queued]);
    }

    #[test]
    fn corrupt_legacy_bytes_block_writes_without_creating_a_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let corrupt = b"[";
        fs::write(dir.path().join("queue.json"), corrupt).unwrap();
        let store = PlaybackStore::open(dir.path());
        assert_eq!(store.load_state(), LoadState::Corrupt);
        assert!(store.snapshot().is_err());
        assert!(
            crate::store::save_queue(dir.path(), &VecDeque::from([item("/music/new.flac")]),)
                .is_err()
        );
        assert_eq!(fs::read(dir.path().join("queue.json")).unwrap(), corrupt);
        assert!(!dir.path().join(FILE_NAME).exists());
    }

    #[test]
    fn failed_snapshot_write_keeps_all_components_at_the_previous_revision() {
        let dir = tempfile::tempdir().unwrap();
        let store = PlaybackStore::open(dir.path());
        let before = store.snapshot().unwrap();
        let before_bytes = fs::read(dir.path().join(FILE_NAME)).unwrap();
        set_fail_persist_stage(2);
        assert!(store
            .update(|state| {
                state.queue = vec![item("/music/new.flac")];
                state.session.paused = true;
                state.settings.locale = Some("id".into());
                Ok(())
            })
            .is_err());
        assert_eq!(store.snapshot().unwrap(), before);
        assert_eq!(fs::read(dir.path().join(FILE_NAME)).unwrap(), before_bytes);
    }
}

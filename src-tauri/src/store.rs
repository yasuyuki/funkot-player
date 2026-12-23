//! # Where these files live
//!
//! In `AppDirs::data_dir`, and deliberately *not* in the analysis cache.
//! These files are the listener's own work — the queue they built, the
//! corrections they made, the transitions they flagged, the Funkot
//! labels they assigned, and the play history they accumulated — whereas the
//! cache holds derived data that is meant to be disposable, and that the
//! README tells people to delete outright when analysis misbehaves. User
//! data under a directory whose published repair step is `rm -rf` does not
//! survive the first repair. `data_dir` is still internal storage
//! (`filesDir` on Android, the app data dir on desktop), so this asks for no
//! new permission and stays out of the MTP-visible folder. `labels.json` and
//! `history.json` have never lived in the cache, so they are not part of
//! [`migrate_from`].

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::playback_state::PlaybackStore;
use crate::playlists::LoadState;
use crate::queue::{QueueItem, QueueOrigin};

const QUEUE_FILE: &str = "queue.json";
const LIBRARY_FILE: &str = "library.json";
const FLAGS_FILE: &str = "flags.json";
const LABELS_FILE: &str = "labels.json";
const HISTORY_FILE: &str = "history.json";
const DISMISSED_FILE: &str = "dismissed.json";
const META_FILE: &str = "meta.json";
const SESSION_FILE: &str = "session.json";
const SETTINGS_FILE: &str = "settings.json";
#[cfg(desktop)]
const WINDOW_FILE: &str = "window.json";
const HASH_INDEX_FILE: &str = "hash-index.json";
const PLAY_LOG_FILE: &str = "play-log.jsonl";

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FeedbackMeta {
    pub version_name: String,
    pub version_code: u32,
    pub funkot_core_git: String,
    pub device_model: String,
    pub sent_at: String,
}

pub fn utc_rfc3339_from_unix_secs(secs: u64) -> String {
    const SECONDS_PER_DAY: u64 = 86_400;
    let days = secs / SECONDS_PER_DAY;
    let rem = secs % SECONDS_PER_DAY;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;
    let (year, month, day) = civil_from_days(days as i64);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

pub fn utc_rfc3339_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    utc_rfc3339_from_unix_secs(secs)
}

pub fn feedback_filename_stamp(sent_at: &str) -> String {
    sent_at.replace(['-', ':'], "")
}

fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year as i32, m, d)
}

pub fn migrate_from(old_dir: &Path, dir: &Path) {
    if old_dir == dir {
        return;
    }
    for name in [QUEUE_FILE, LIBRARY_FILE, FLAGS_FILE, DISMISSED_FILE] {
        let from = old_dir.join(name);
        let to = dir.join(name);
        if !from.exists() || to.exists() {
            continue;
        }
        match fs::rename(&from, &to) {
            Ok(()) => log::info!("moved {name} out of {}", old_dir.display()),
            Err(e) => log::warn!("cannot move {name} out of {}: {e}", old_dir.display()),
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum PersistedQueueItem {
    Current(QueueItem),
    Legacy(PathBuf),
}

impl PersistedQueueItem {
    fn into_item(self) -> QueueItem {
        match self {
            Self::Current(item) => item,
            Self::Legacy(path) => QueueItem::manual(path),
        }
    }
}

pub(crate) fn load_legacy_queue_strict(dir: &Path) -> Result<Option<Vec<QueueItem>>, LoadState> {
    let path = dir.join(QUEUE_FILE);
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(LoadState::IoError),
    };
    let items: Vec<PersistedQueueItem> =
        serde_json::from_slice(&bytes).map_err(|_| LoadState::Corrupt)?;
    Ok(Some(
        items
            .into_iter()
            .map(PersistedQueueItem::into_item)
            .collect(),
    ))
}

#[cfg(test)]
pub fn load_queue(dir: &Path) -> io::Result<Vec<QueueItem>> {
    PlaybackStore::open(dir.to_path_buf())
        .snapshot()
        .map(|state| state.queue)
        .map_err(persistence_io_error)
}

pub fn save_queue<T>(dir: &Path, queue: &VecDeque<T>) -> io::Result<()>
where
    T: Clone + Into<QueueItem>,
{
    let queue = queue.iter().cloned().map(Into::into).collect();
    PlaybackStore::open(dir.to_path_buf())
        .update(|state| {
            state.queue = queue;
            Ok(())
        })
        .map_err(persistence_io_error)
}

pub fn save_queue_and_session<T>(
    dir: &Path,
    queue: &VecDeque<T>,
    session: &Session,
) -> io::Result<()>
where
    T: Clone + Into<QueueItem>,
{
    let queue = queue.iter().cloned().map(Into::into).collect();
    let session = session.clone();
    PlaybackStore::open(dir.to_path_buf())
        .update(|state| {
            state.queue = queue;
            state.session = session;
            Ok(())
        })
        .map_err(persistence_io_error)
}

#[derive(Debug, Default, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Session {
    #[serde(default)]
    #[serde(deserialize_with = "deserialize_queue_items")]
    pub in_flight: Vec<QueueItem>,
    #[serde(default)]
    pub paused: bool,
}

fn deserialize_queue_items<'de, D>(deserializer: D) -> Result<Vec<QueueItem>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let items: Vec<PersistedQueueItem> = serde::Deserialize::deserialize(deserializer)?;
    Ok(items
        .into_iter()
        .map(PersistedQueueItem::into_item)
        .collect())
}

impl Session {
    pub const fn new() -> Self {
        Self {
            in_flight: Vec::new(),
            paused: false,
        }
    }
}

pub(crate) fn load_legacy_session_strict(dir: &Path) -> Result<Session, LoadState> {
    let bytes = match fs::read(dir.join(SESSION_FILE)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Session::new()),
        Err(_) => return Err(LoadState::IoError),
    };
    serde_json::from_slice(&bytes).map_err(|_| LoadState::Corrupt)
}

#[cfg(test)]
pub fn load_session(dir: &Path) -> Session {
    match PlaybackStore::open(dir.to_path_buf()).snapshot() {
        Ok(state) => state.session,
        Err(error) => {
            log::warn!("cannot load coherent playback state: {error:?}");
            Session::new()
        }
    }
}

pub fn save_session(dir: &Path, session: &Session) -> io::Result<()> {
    let session = session.clone();
    PlaybackStore::open(dir.to_path_buf())
        .update(|state| {
            state.session = session;
            Ok(())
        })
        .map_err(persistence_io_error)
}

#[cfg(desktop)]
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WindowFrame {
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub maximized: bool,
}

#[cfg(desktop)]
pub const WINDOW_FRAME_MIN: f64 = 200.0;

#[cfg(desktop)]
pub const WINDOW_FRAME_MAX: f64 = 8192.0;

#[cfg(desktop)]
impl WindowFrame {
    pub fn new(width: f64, height: f64, maximized: bool) -> Option<Self> {
        if !width.is_finite() || !height.is_finite() {
            return None;
        }
        if width < WINDOW_FRAME_MIN || height < WINDOW_FRAME_MIN {
            return None;
        }
        Some(Self {
            width: width.min(WINDOW_FRAME_MAX),
            height: height.min(WINDOW_FRAME_MAX),
            maximized,
        })
    }

    pub fn clamp_to(self, max_width: f64, max_height: f64) -> Self {
        let max_w = max_width.max(WINDOW_FRAME_MIN);
        let max_h = max_height.max(WINDOW_FRAME_MIN);
        Self {
            width: self.width.min(max_w),
            height: self.height.min(max_h),
            maximized: self.maximized,
        }
    }
}

#[cfg(desktop)]
pub fn load_window_frame(dir: &Path) -> Option<WindowFrame> {
    let bytes = match fs::read(dir.join(WINDOW_FILE)) {
        Ok(b) => b,
        Err(_) => return None,
    };
    match serde_json::from_slice::<WindowFrame>(&bytes) {
        Ok(frame) => WindowFrame::new(frame.width, frame.height, frame.maximized),
        Err(e) => {
            log::warn!("{WINDOW_FILE} is unreadable, using default size: {e}");
            None
        }
    }
}

#[cfg(desktop)]
pub fn save_window_frame(dir: &Path, frame: &WindowFrame) -> io::Result<()> {
    let json = serde_json::to_vec_pretty(frame)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    write_atomic(&dir.join(WINDOW_FILE), &json)
}

#[cfg(test)]
pub fn save_restored_queue_and_clear_session(
    dir: &Path,
    queue: &VecDeque<QueueItem>,
) -> io::Result<()> {
    let queue = queue.iter().cloned().collect();
    PlaybackStore::open(dir.to_path_buf())
        .update(|state| {
            state.queue = queue;
            state.session = Session::new();
            Ok(())
        })
        .map_err(persistence_io_error)
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub music_dir: Option<PathBuf>,
    #[serde(default = "default_allow_non_funkot")]
    pub allow_non_funkot: bool,
    #[serde(default)]
    pub labeling_mode: bool,
    #[serde(default)]
    pub arrivals_baseline_done: bool,
    #[serde(default)]
    pub locale: Option<String>,
}

fn default_allow_non_funkot() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            music_dir: None,
            allow_non_funkot: default_allow_non_funkot(),
            labeling_mode: false,
            arrivals_baseline_done: false,
            locale: None,
        }
    }
}

pub(crate) fn load_legacy_settings_strict(dir: &Path) -> Result<Settings, LoadState> {
    let bytes = match fs::read(dir.join(SETTINGS_FILE)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Settings::default()),
        Err(_) => return Err(LoadState::IoError),
    };
    serde_json::from_slice(&bytes).map_err(|_| LoadState::Corrupt)
}

pub fn load_settings(dir: &Path) -> Settings {
    match PlaybackStore::open(dir.to_path_buf()).settings_snapshot() {
        Ok(settings) => settings,
        Err(error) => {
            log::warn!("cannot load coherent playback state: {error:?}");
            Settings::default()
        }
    }
}

pub fn save_settings(dir: &Path, settings: &Settings) -> io::Result<()> {
    let settings = settings.clone();
    PlaybackStore::open(dir.to_path_buf())
        .update(|state| {
            state.settings = settings;
            Ok(())
        })
        .map_err(persistence_io_error)
}

fn persistence_io_error(error: crate::playlists::PlaylistError) -> io::Error {
    io::Error::other(format!("{error:?}"))
}

pub fn restored_pending(in_flight: &[QueueItem], saved_queue: &[QueueItem]) -> Vec<QueueItem> {
    let active = in_flight.first().cloned();
    let mut combined: Vec<QueueItem> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for item in in_flight.iter().chain(saved_queue.iter()) {
        if seen.insert(item.entry_id.as_str()) {
            combined.push(item.clone());
        }
    }
    let mut restored = Vec::new();
    if let Some(active) = active {
        if let Some(pos) = combined
            .iter()
            .position(|item| item.entry_id == active.entry_id)
        {
            combined.remove(pos);
        }
        restored.push(active);
    }
    restored.extend(
        combined
            .iter()
            .filter(|item| item.origin == QueueOrigin::Manual)
            .cloned(),
    );
    restored.extend(
        combined
            .into_iter()
            .filter(|item| item.origin == QueueOrigin::Automatic),
    );
    restored
}

pub fn retire_revoked(in_flight: &mut Vec<QueueItem>, revoked: &QueueItem) {
    if let Some(pos) = in_flight
        .iter()
        .position(|item| item.entry_id == revoked.entry_id)
    {
        in_flight.remove(pos);
    }
}

pub fn restored_folder_pos(tracks: &[PathBuf], last_reserved: Option<&Path>) -> usize {
    let Some(last_reserved) = last_reserved else {
        return 0;
    };
    match tracks.iter().position(|p| p.as_path() == last_reserved) {
        Some(idx) => (idx + 1) % tracks.len(),
        None => 0,
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BarOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intro_bars: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outro_structure_bars: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub funkot: Option<bool>,
}

pub fn effective_is_funkot(analysis_is_funkot: bool, override_funkot: Option<bool>) -> bool {
    override_funkot.unwrap_or(analysis_is_funkot)
}

pub type Overrides = BTreeMap<String, BarOverride>;

pub fn load_overrides(dir: &Path) -> Overrides {
    let bytes = match fs::read(dir.join(LIBRARY_FILE)) {
        Ok(b) => b,
        Err(_) => return Overrides::new(),
    };
    match serde_json::from_slice(&bytes) {
        Ok(map) => map,
        Err(e) => {
            log::warn!("{LIBRARY_FILE} is unreadable, starting empty: {e}");
            Overrides::new()
        }
    }
}

pub fn save_overrides(dir: &Path, overrides: &Overrides) -> io::Result<()> {
    let json = serde_json::to_vec_pretty(overrides)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    write_atomic(&dir.join(LIBRARY_FILE), &json)
}

pub const METADATA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HashIndexEntry {
    #[serde(default)]
    pub metadata_version: u32,
    #[serde(default)]
    pub embedded_metadata: Option<crate::audio_metadata::Metadata>,
    #[serde(default)]
    pub metadata_error: Option<String>,
    pub mtime_ms: u64,
    pub len: u64,
    pub hash: String,
    #[serde(default)]
    pub tags_cached: bool,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub artist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_seen: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_order: Option<u64>,
}

pub type HashIndex = BTreeMap<String, HashIndexEntry>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HashIndexProvenance {
    Loaded,
    Missing,
    Corrupt,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedHashIndex {
    pub index: HashIndex,
    pub provenance: HashIndexProvenance,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedLibraryFile {
    pub hash: String,
    pub title: Option<String>,
    pub artist: Option<String>,
}

pub fn load_hash_index(dir: &Path) -> LoadedHashIndex {
    let bytes = match fs::read(dir.join(HASH_INDEX_FILE)) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return LoadedHashIndex {
                index: HashIndex::new(),
                provenance: HashIndexProvenance::Missing,
            };
        }
        Err(e) => {
            log::warn!("{HASH_INDEX_FILE} is unreadable, starting empty: {e}");
            return LoadedHashIndex {
                index: HashIndex::new(),
                provenance: HashIndexProvenance::Corrupt,
            };
        }
    };
    match serde_json::from_slice(&bytes) {
        Ok(map) => LoadedHashIndex {
            index: map,
            provenance: HashIndexProvenance::Loaded,
        },
        Err(e) => {
            log::warn!("{HASH_INDEX_FILE} is unreadable, starting empty: {e}");
            LoadedHashIndex {
                index: HashIndex::new(),
                provenance: HashIndexProvenance::Corrupt,
            }
        }
    }
}

pub fn save_hash_index(dir: &Path, index: &HashIndex) -> io::Result<()> {
    let json = serde_json::to_vec_pretty(index)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    write_atomic(&dir.join(HASH_INDEX_FILE), &json)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrivalsKind {
    Baseline,
    Recovery,
    Normal,
}

pub fn arrivals_kind(baseline_done: bool, provenance: HashIndexProvenance) -> ArrivalsKind {
    if !baseline_done {
        ArrivalsKind::Baseline
    } else if provenance == HashIndexProvenance::Loaded {
        ArrivalsKind::Normal
    } else {
        ArrivalsKind::Recovery
    }
}

pub fn stamp_new_paths(index: &mut HashIndex, original_keys: &BTreeSet<String>, now: &str) {
    for (key, entry) in index.iter_mut() {
        if !original_keys.contains(key) && entry.first_seen.is_none() {
            entry.first_seen = Some(now.to_string());
        }
    }
}

pub fn stamp_missing_added_order(index: &mut HashIndex, order: u64) -> Option<()> {
    let mut has_legacy = false;
    let mut has_recent = false;
    for entry in index.values() {
        if entry.added_order.is_none() {
            if entry.first_seen.is_some() {
                has_recent = true;
            } else {
                has_legacy = true;
            }
        }
    }
    let recent_order = if has_legacy && has_recent {
        order.checked_add(1)?
    } else {
        order
    };
    for entry in index.values_mut() {
        if entry.added_order.is_none() {
            entry.added_order = Some(if entry.first_seen.is_some() {
                recent_order
            } else {
                order
            });
        }
    }
    Some(())
}

pub fn next_added_order(index: &HashIndex) -> Option<u64> {
    index
        .values()
        .filter_map(|entry| entry.added_order)
        .max()
        .unwrap_or(0)
        .checked_add(1)
}

pub fn apply_baseline_markers(index: &mut HashIndex, scan_keys: &BTreeSet<String>) {
    for key in scan_keys {
        if let Some(entry) = index.get_mut(key) {
            entry.first_seen = None;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NewArrival {
    pub path: String,
    pub first_seen: String,
}

pub fn extract_new_arrivals(
    index: &HashIndex,
    history: &History,
    provenance: HashIndexProvenance,
    baseline_done: bool,
) -> Vec<NewArrival> {
    if !baseline_done || provenance != HashIndexProvenance::Loaded {
        return Vec::new();
    }
    let mut out: Vec<NewArrival> = index
        .iter()
        .filter_map(|(path, entry)| {
            let first_seen = entry.first_seen.as_ref()?;
            if history.contains_key(&entry.hash) {
                return None;
            }
            Some(NewArrival {
                path: path.clone(),
                first_seen: first_seen.clone(),
            })
        })
        .collect();
    out.sort_by(|a, b| {
        a.first_seen
            .cmp(&b.first_seen)
            .then_with(|| a.path.cmp(&b.path))
    });
    out
}

pub fn fold_played_arrivals(index: &mut HashIndex, history: &History) -> bool {
    let mut changed = false;
    for entry in index.values_mut() {
        if entry.first_seen.is_some() && history.contains_key(&entry.hash) {
            entry.first_seen = None;
            changed = true;
        }
    }
    changed
}

pub fn fold_played_arrival_for_hash(index: &mut HashIndex, hash: &str) -> bool {
    let mut changed = false;
    for entry in index.values_mut() {
        if entry.first_seen.is_some() && entry.hash == hash {
            entry.first_seen = None;
            changed = true;
        }
    }
    changed
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArrivalsCommitPlan {
    pub save_index: bool,
    pub mark_baseline_done: bool,
}

pub fn arrivals_commit_plan(kind: ArrivalsKind, complete: bool) -> ArrivalsCommitPlan {
    match kind {
        ArrivalsKind::Normal => ArrivalsCommitPlan {
            save_index: true,
            mark_baseline_done: false,
        },
        ArrivalsKind::Baseline | ArrivalsKind::Recovery => {
            if complete {
                ArrivalsCommitPlan {
                    save_index: true,
                    mark_baseline_done: true,
                }
            } else {
                ArrivalsCommitPlan {
                    save_index: false,
                    mark_baseline_done: false,
                }
            }
        }
    }
}

fn unique_tmp_beside(dest: &Path) -> PathBuf {
    let parent = dest.parent().unwrap_or_else(|| Path::new("."));
    let name = dest.file_name().and_then(|s| s.to_str()).unwrap_or("file");
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    parent.join(format!(".{name}.{}.{nanos}.part", std::process::id()))
}

pub fn write_atomic_with(
    dest: &Path,
    bytes: &[u8],
    write_tmp: impl FnOnce(&Path, &[u8]) -> io::Result<()>,
    rename: impl FnOnce(&Path, &Path) -> io::Result<()>,
    remove_tmp: impl FnOnce(&Path),
) -> io::Result<()> {
    if dest.parent().is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "dest has no parent",
        ));
    }
    let tmp = unique_tmp_beside(dest);
    let result = write_tmp(&tmp, bytes).and_then(|()| rename(&tmp, dest));
    if result.is_err() {
        remove_tmp(&tmp);
    }
    result
}

fn write_atomic(dest: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomic_with(
        dest,
        bytes,
        |tmp, b| fs::write(tmp, b),
        |from, to| fs::rename(from, to),
        |tmp| {
            let _ = fs::remove_file(tmp);
        },
    )
}

fn file_mtime_ms_and_len(path: &Path) -> Option<(u64, u64)> {
    let meta = fs::metadata(path).ok()?;
    let len = meta.len();
    let mtime_ms = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_millis() as u64;
    Some((mtime_ms, len))
}

pub fn probe_audio_tags(path: &Path) -> Result<(Option<String>, Option<String>), String> {
    let metadata = crate::audio_metadata::probe(path)?;
    Ok((metadata.title, metadata.artist))
}

pub fn resolve_content_hash(path: &Path, index: &mut HashIndex) -> io::Result<String> {
    let key = path.to_string_lossy().into_owned();
    let fingerprint = file_mtime_ms_and_len(path);

    if let Some((mtime_ms, len)) = fingerprint {
        if let Some(entry) = index.get(&key) {
            if entry.mtime_ms == mtime_ms && entry.len == len {
                return Ok(entry.hash.clone());
            }
        }
    }

    let hash =
        funkot_core::cache::content_hash(path).map_err(|e| io::Error::other(e.to_string()))?;

    if let Some((mtime_ms, len)) = fingerprint {
        let prior = index.get(&key).cloned();
        let (metadata_version, embedded_metadata, metadata_error) = prior
            .as_ref()
            .filter(|old| old.hash == hash)
            .map(|old| {
                (
                    old.metadata_version,
                    old.embedded_metadata.clone(),
                    old.metadata_error.clone(),
                )
            })
            .unwrap_or_default();
        let (first_seen, added_order, tags_cached, title, artist) = match prior {
            None => (None, None, false, None, None),
            Some(old) if old.hash == hash => (
                old.first_seen,
                old.added_order,
                old.tags_cached,
                old.title,
                old.artist,
            ),
            Some(_) => {
                let now = utc_rfc3339_now();
                (Some(now), None, false, None, None)
            }
        };
        index.insert(
            key,
            HashIndexEntry {
                metadata_version,
                embedded_metadata,
                metadata_error,
                mtime_ms,
                len,
                hash: hash.clone(),
                tags_cached,
                title,
                artist,
                first_seen,
                added_order,
            },
        );
    }
    Ok(hash)
}

pub fn fingerprint_hit(path: &Path, index: &HashIndex) -> Option<String> {
    let (mtime_ms, len) = file_mtime_ms_and_len(path)?;
    let entry = index.get(&*path.to_string_lossy())?;
    (entry.mtime_ms == mtime_ms && entry.len == len).then(|| entry.hash.clone())
}

pub fn resolve_library_file(path: &Path, index: &mut HashIndex) -> io::Result<ResolvedLibraryFile> {
    resolve_library_file_with(
        path,
        index,
        |p| funkot_core::cache::content_hash(p).map_err(|e| e.to_string()),
        crate::audio_metadata::probe,
    )
}

fn resolve_library_file_with(
    path: &Path,
    index: &mut HashIndex,
    mut hash_file: impl FnMut(&Path) -> Result<String, String>,
    mut probe: impl FnMut(&Path) -> Result<crate::audio_metadata::Metadata, String>,
) -> io::Result<ResolvedLibraryFile> {
    let key = path.to_string_lossy().into_owned();
    let fingerprint = file_mtime_ms_and_len(path)
        .ok_or_else(|| io::Error::other("source fingerprint unavailable"))?;
    let prior = index.get(&key).cloned();
    let hit = prior
        .as_ref()
        .is_some_and(|e| (e.mtime_ms, e.len) == fingerprint);
    if hit {
        let entry = prior.as_ref().unwrap();
        if entry.tags_cached
            && entry.metadata_version == METADATA_VERSION
            && entry.metadata_error.is_none()
            && entry.embedded_metadata.is_some()
        {
            return Ok(ResolvedLibraryFile {
                hash: entry.hash.clone(),
                title: entry.title.clone(),
                artist: entry.artist.clone(),
            });
        }
    }
    let hash = if hit {
        prior.as_ref().unwrap().hash.clone()
    } else {
        hash_file(path).map_err(io::Error::other)?
    };
    let result = probe(path);
    if file_mtime_ms_and_len(path) != Some(fingerprint) {
        return Err(io::Error::other("source changed while reading metadata"));
    }
    let same = prior.as_ref().filter(|old| old.hash == hash);
    let first_seen = match &prior {
        None => None,
        Some(old) if old.hash == hash => old.first_seen.clone(),
        Some(_) => Some(utc_rfc3339_now()),
    };
    let added_order = same.and_then(|old| old.added_order);
    let (title, artist, embedded_metadata, metadata_error) = match result {
        Ok(metadata) => (
            metadata.title.clone(),
            metadata.artist.clone(),
            Some(metadata),
            None,
        ),
        Err(_) => (
            same.and_then(|e| e.title.clone()),
            same.and_then(|e| e.artist.clone()),
            same.and_then(|e| e.embedded_metadata.clone()),
            Some("metadata_probe_failed".to_string()),
        ),
    };
    index.insert(
        key,
        HashIndexEntry {
            mtime_ms: fingerprint.0,
            len: fingerprint.1,
            hash: hash.clone(),
            tags_cached: metadata_error.is_none(),
            title: title.clone(),
            artist: artist.clone(),
            metadata_version: METADATA_VERSION,
            embedded_metadata,
            metadata_error,
            first_seen,
            added_order,
        },
    );
    Ok(ResolvedLibraryFile {
        hash,
        title,
        artist,
    })
}

pub fn fingerprint_matches(path: &Path, entry: &HashIndexEntry) -> bool {
    file_mtime_ms_and_len(path) == Some((entry.mtime_ms, entry.len))
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TransitionFlag {
    pub count: u32,
    pub last_flagged_ms: u64,
}

pub type Flags = BTreeMap<String, TransitionFlag>;

pub fn flag_key(from_hash: &str, to_hash: &str) -> String {
    format!("{from_hash}\t{to_hash}")
}

pub fn load_flags(dir: &Path) -> Flags {
    let bytes = match fs::read(dir.join(FLAGS_FILE)) {
        Ok(b) => b,
        Err(_) => return Flags::new(),
    };
    match serde_json::from_slice(&bytes) {
        Ok(map) => map,
        Err(e) => {
            log::warn!("{FLAGS_FILE} is unreadable, starting empty: {e}");
            Flags::new()
        }
    }
}

pub fn save_flags(dir: &Path, flags: &Flags) -> io::Result<()> {
    let json = serde_json::to_vec_pretty(flags)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    write_atomic(&dir.join(FLAGS_FILE), &json)
}

/// Source of truth for the Funkot label; [`BarOverride::funkot`] mirrors this one-way.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TrackLabel {
    pub verdict: bool,
    pub labeled_at_ms: u64,
}

pub type Labels = BTreeMap<String, TrackLabel>;

pub fn load_labels(dir: &Path) -> Labels {
    let bytes = match fs::read(dir.join(LABELS_FILE)) {
        Ok(b) => b,
        Err(_) => return Labels::new(),
    };
    match serde_json::from_slice(&bytes) {
        Ok(map) => map,
        Err(e) => {
            log::warn!("{LABELS_FILE} is unreadable, starting empty: {e}");
            Labels::new()
        }
    }
}

pub fn save_labels(dir: &Path, labels: &Labels) -> io::Result<()> {
    let json = serde_json::to_vec_pretty(labels)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    write_atomic(&dir.join(LABELS_FILE), &json)
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PlayRecord {
    pub count: u32,
    pub last_played_ms: u64,
}

pub type History = BTreeMap<String, PlayRecord>;

pub fn load_history(dir: &Path) -> History {
    let bytes = match fs::read(dir.join(HISTORY_FILE)) {
        Ok(b) => b,
        Err(_) => return History::new(),
    };
    match serde_json::from_slice(&bytes) {
        Ok(map) => map,
        Err(e) => {
            log::warn!("{HISTORY_FILE} is unreadable, starting empty: {e}");
            History::new()
        }
    }
}

pub fn save_history(dir: &Path, history: &History) -> io::Result<()> {
    let json = serde_json::to_vec_pretty(history)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    write_atomic(&dir.join(HISTORY_FILE), &json)
}

pub fn record_play(history: &mut History, hash: &str, now_ms: u64) {
    let entry = history.entry(hash.to_string()).or_insert(PlayRecord {
        count: 0,
        last_played_ms: 0,
    });
    entry.count = entry.count.saturating_add(1);
    entry.last_played_ms = now_ms;
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PlayLogEntry {
    pub at_ms: u64,
    pub hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<QueueOrigin>,
}

pub const PLAY_LOG_MAX_ENTRIES: usize = 5_000;

pub const PLAY_LOG_COMPACT_BYTES: u64 = 1_000_000;

pub fn append_play_log(dir: &Path, entry: &PlayLogEntry) -> io::Result<()> {
    let mut line =
        serde_json::to_vec(entry).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    line.push(b'\n');
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(PLAY_LOG_FILE))?;
    file.write_all(&line)
}

pub fn load_play_log(dir: &Path) -> Vec<PlayLogEntry> {
    let bytes = match fs::read(dir.join(PLAY_LOG_FILE)) {
        Ok(b) => b,
        Err(_) => return Vec::new(),
    };
    parse_play_log(&bytes)
}

pub fn parse_play_log(bytes: &[u8]) -> Vec<PlayLogEntry> {
    let mut out = Vec::new();
    for (n, line) in bytes.split(|b| *b == b'\n').enumerate() {
        if line.iter().all(|b| b.is_ascii_whitespace()) {
            continue;
        }
        match serde_json::from_slice::<PlayLogEntry>(line) {
            Ok(entry) => out.push(entry),
            Err(e) => log::warn!("{PLAY_LOG_FILE} line {}: {e}", n + 1),
        }
    }
    out
}

pub fn play_log_needs_compaction(dir: &Path, max_bytes: u64) -> bool {
    fs::metadata(dir.join(PLAY_LOG_FILE))
        .map(|m| m.len() > max_bytes)
        .unwrap_or(false)
}

pub fn compact_play_log(dir: &Path, keep: usize) -> io::Result<()> {
    let entries = load_play_log(dir);
    let start = entries.len().saturating_sub(keep);
    let mut bytes = Vec::new();
    for entry in &entries[start..] {
        serde_json::to_writer(&mut bytes, entry)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        bytes.push(b'\n');
    }
    write_atomic(&dir.join(PLAY_LOG_FILE), &bytes)
}

pub fn clear_play_log(dir: &Path) -> io::Result<()> {
    match fs::remove_file(dir.join(PLAY_LOG_FILE)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

pub fn remove_play_log_entry(dir: &Path, at_ms: u64) -> io::Result<bool> {
    let entries = load_play_log(dir);
    let matches = entries.iter().filter(|entry| entry.at_ms == at_ms).count();
    if matches == 0 {
        return Ok(false);
    }
    if matches > 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("multiple {PLAY_LOG_FILE} entries have at_ms {at_ms}"),
        ));
    }
    let remaining: Vec<PlayLogEntry> = entries
        .into_iter()
        .filter(|entry| entry.at_ms != at_ms)
        .collect();
    let mut bytes = Vec::new();
    for entry in &remaining {
        serde_json::to_writer(&mut bytes, entry)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        bytes.push(b'\n');
    }
    write_atomic(&dir.join(PLAY_LOG_FILE), &bytes)?;
    Ok(true)
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PlayLogRow {
    pub at_ms: u64,
    pub track_hash: String,
    pub title: String,
    pub artist: String,
    pub path: Option<String>,
    pub missing: bool,
    pub origin: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PlayedTrackRow {
    pub track_hash: String,
    pub title: String,
    pub artist: String,
    pub path: Option<String>,
    pub missing: bool,
    pub count: u32,
    pub last_played_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PlayHistory {
    pub log: Vec<PlayLogRow>,
    pub tracks: Vec<PlayedTrackRow>,
    pub log_total: u32,
}

fn non_empty(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn file_name_of(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string())
}

struct HashName {
    path: String,
    title: String,
    artist: String,
}

fn names_by_hash(index: &HashIndex) -> BTreeMap<String, HashName> {
    let mut out: BTreeMap<String, HashName> = BTreeMap::new();
    for (path, entry) in index {
        let name = HashName {
            path: path.clone(),
            title: non_empty(entry.title.as_deref()).unwrap_or_else(|| file_name_of(path)),
            artist: non_empty(entry.artist.as_deref()).unwrap_or_default(),
        };
        match out.get(&entry.hash) {
            Some(existing) if existing.path <= name.path => {}
            _ => {
                out.insert(entry.hash.clone(), name);
            }
        }
    }
    out
}

pub fn build_play_history(
    log: &[PlayLogEntry],
    history: &History,
    index: &HashIndex,
    limit: usize,
) -> PlayHistory {
    let names = names_by_hash(index);
    let log_total = log.len() as u32;

    let rows = log
        .iter()
        .rev()
        .take(limit)
        .map(|entry| {
            let name = names.get(&entry.hash);
            PlayLogRow {
                at_ms: entry.at_ms,
                track_hash: entry.hash.clone(),
                title: name.map_or_else(|| MISSING_TITLE.to_string(), |n| n.title.clone()),
                artist: name.map(|n| n.artist.clone()).unwrap_or_default(),
                path: name.map(|n| n.path.clone()),
                missing: name.is_none(),
                origin: entry.origin.map(|o| play_origin_label(o).to_string()),
            }
        })
        .collect();

    let mut tracks: Vec<PlayedTrackRow> = history
        .iter()
        .map(|(hash, record)| {
            let name = names.get(hash);
            PlayedTrackRow {
                track_hash: hash.clone(),
                title: name.map_or_else(|| MISSING_TITLE.to_string(), |n| n.title.clone()),
                artist: name.map(|n| n.artist.clone()).unwrap_or_default(),
                path: name.map(|n| n.path.clone()),
                missing: name.is_none(),
                count: record.count,
                last_played_ms: record.last_played_ms,
            }
        })
        .collect();
    tracks.sort_by(|a, b| {
        b.last_played_ms
            .cmp(&a.last_played_ms)
            .then_with(|| a.title.cmp(&b.title))
            .then_with(|| a.track_hash.cmp(&b.track_hash))
    });

    PlayHistory {
        log: rows,
        tracks,
        log_total,
    }
}

pub fn play_origin_label(origin: QueueOrigin) -> &'static str {
    match origin {
        QueueOrigin::Manual => "manual",
        QueueOrigin::Automatic => "automatic",
    }
}

const EMPTY_JSON_OBJECT: &[u8] = b"{}";

fn read_json_or_empty_object(path: &Path) -> Vec<u8> {
    match fs::read(path) {
        Ok(bytes) => bytes,
        Err(_) => EMPTY_JSON_OBJECT.to_vec(),
    }
}

fn stored_zip_options() -> zip::write::SimpleFileOptions {
    zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored)
}

pub fn write_feedback_zip_bytes(
    library_json: &[u8],
    flags_json: &[u8],
    meta_json: &[u8],
    dest: &Path,
) -> io::Result<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let file = fs::File::create(dest)?;
    let mut zip = zip::ZipWriter::new(file);
    zip.start_file(LIBRARY_FILE, stored_zip_options())
        .map_err(io::Error::other)?;
    zip.write_all(library_json)?;
    zip.start_file(FLAGS_FILE, stored_zip_options())
        .map_err(io::Error::other)?;
    zip.write_all(flags_json)?;
    zip.start_file(META_FILE, stored_zip_options())
        .map_err(io::Error::other)?;
    zip.write_all(meta_json)?;
    zip.finish().map_err(io::Error::other)?;
    Ok(())
}

pub fn write_feedback_zip(data_dir: &Path, dest: &Path, meta: &FeedbackMeta) -> io::Result<()> {
    let library = read_json_or_empty_object(&data_dir.join(LIBRARY_FILE));
    let flags = read_json_or_empty_object(&data_dir.join(FLAGS_FILE));
    let meta_json = serde_json::to_vec_pretty(meta)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    write_feedback_zip_bytes(&library, &flags, &meta_json, dest)
}

pub type Dismissed = BTreeSet<String>;

pub fn dismiss_key(track_hash: &str, role: &str) -> String {
    format!("{track_hash}\t{role}")
}

pub fn load_dismissed(dir: &Path) -> Dismissed {
    let bytes = match fs::read(dir.join(DISMISSED_FILE)) {
        Ok(b) => b,
        Err(_) => return Dismissed::new(),
    };
    match serde_json::from_slice(&bytes) {
        Ok(set) => set,
        Err(e) => {
            log::warn!("{DISMISSED_FILE} is unreadable, starting empty: {e}");
            Dismissed::new()
        }
    }
}

pub fn save_dismissed(dir: &Path, dismissed: &Dismissed) -> io::Result<()> {
    let json = serde_json::to_vec_pretty(dismissed)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    write_atomic(&dir.join(DISMISSED_FILE), &json)
}

#[derive(Debug, Clone)]
pub struct FlagTrackMeta {
    pub title: String,
    pub artist: String,
    pub intro_low_confidence: bool,
    pub outro_low_confidence: bool,
    pub path: Option<String>,
    pub intro_bars: Option<u32>,
    pub outro_structure_bars: Option<u32>,
    pub outro_bars: Option<u32>,
    pub intro_manual: bool,
    pub outro_manual: bool,
    pub analyzed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FlagPartner {
    pub track_hash: String,
    pub title: String,
    pub count: u32,
    pub missing: bool,
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FlaggedTrackRow {
    pub track_hash: String,
    pub role: String,
    pub title: String,
    pub artist: String,
    pub count: u32,
    pub low_confidence: bool,
    pub missing: bool,
    pub partners: Vec<FlagPartner>,
    pub path: Option<String>,
    pub intro_bars: Option<u32>,
    pub outro_structure_bars: Option<u32>,
    pub outro_bars: Option<u32>,
    pub intro_manual: bool,
    pub outro_manual: bool,
    pub analyzed: bool,
}

const MISSING_TITLE: &str = "";
const ROLE_OUTGOING: &str = "outgoing";
const ROLE_INCOMING: &str = "incoming";

pub fn aggregate_flags(
    flags: &Flags,
    meta_by_hash: &BTreeMap<String, FlagTrackMeta>,
    dismissed: &Dismissed,
) -> Vec<FlaggedTrackRow> {
    use std::collections::HashMap;

    type CountsByPartner = HashMap<String, u32>;
    let mut acc: HashMap<(String, &'static str), (u32, CountsByPartner)> = HashMap::new();

    for (key, flag) in flags {
        let Some((from, to)) = key.split_once('\t') else {
            continue;
        };
        if from.is_empty() || to.is_empty() {
            continue;
        }
        let count = flag.count;
        if count == 0 {
            continue;
        }

        for (track, role, partner) in [(from, ROLE_OUTGOING, to), (to, ROLE_INCOMING, from)] {
            let entry = acc
                .entry((track.to_string(), role))
                .or_insert_with(|| (0, HashMap::new()));
            entry.0 = entry.0.saturating_add(count);
            let partner_count = entry.1.entry(partner.to_string()).or_insert(0);
            *partner_count = partner_count.saturating_add(count);
        }
    }

    type ResolvedTrack = (
        String,
        String,
        bool,
        bool,
        bool,
        Option<String>,
        Option<u32>,
        Option<u32>,
        Option<u32>,
        bool,
        bool,
        bool,
    );
    let resolve = |hash: &str| -> ResolvedTrack {
        match meta_by_hash.get(hash) {
            Some(m) => (
                m.title.clone(),
                m.artist.clone(),
                m.intro_low_confidence,
                m.outro_low_confidence,
                false,
                m.path.clone(),
                m.intro_bars,
                m.outro_structure_bars,
                m.outro_bars,
                m.intro_manual,
                m.outro_manual,
                m.analyzed,
            ),
            None => (
                MISSING_TITLE.to_string(),
                String::new(),
                false,
                false,
                true,
                None,
                None,
                None,
                None,
                false,
                false,
                false,
            ),
        }
    };

    let mut rows: Vec<FlaggedTrackRow> = acc
        .into_iter()
        .filter(|((track_hash, role), _)| !dismissed.contains(&dismiss_key(track_hash, role)))
        .map(|((track_hash, role), (count, partners_map))| {
            let (
                title,
                artist,
                intro_low,
                outro_low,
                missing,
                path,
                intro_bars,
                outro_structure_bars,
                outro_bars,
                intro_manual,
                outro_manual,
                analyzed,
            ) = resolve(&track_hash);
            let low_confidence = if missing {
                false
            } else if role == ROLE_OUTGOING {
                outro_low
            } else {
                intro_low
            };

            let mut partners: Vec<FlagPartner> = partners_map
                .into_iter()
                .map(|(partner_hash, pcount)| {
                    let (ptitle, _, _, _, pmissing, ppath, _, _, _, _, _, _) =
                        resolve(&partner_hash);
                    FlagPartner {
                        track_hash: partner_hash,
                        title: ptitle,
                        count: pcount,
                        missing: pmissing,
                        path: ppath,
                    }
                })
                .collect();
            partners.sort_by(|a, b| {
                b.count
                    .cmp(&a.count)
                    .then_with(|| a.title.cmp(&b.title))
                    .then_with(|| a.track_hash.cmp(&b.track_hash))
            });

            FlaggedTrackRow {
                track_hash,
                role: role.to_string(),
                title,
                artist,
                count,
                low_confidence,
                missing,
                partners,
                path,
                intro_bars,
                outro_structure_bars,
                outro_bars,
                intro_manual,
                outro_manual,
                analyzed,
            }
        })
        .collect();

    rows.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| {
                let ra = if a.role == ROLE_OUTGOING { 0 } else { 1 };
                let rb = if b.role == ROLE_OUTGOING { 0 } else { 1 };
                ra.cmp(&rb)
            })
            .then_with(|| a.title.cmp(&b.title))
            .then_with(|| a.track_hash.cmp(&b.track_hash))
    });

    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    fn qi(path: &str) -> QueueItem {
        QueueItem::manual(PathBuf::from(path))
    }

    fn ai(path: &str) -> QueueItem {
        QueueItem::automatic(PathBuf::from(path))
    }

    #[test]
    fn queue_round_trip_preserves_origins() {
        let dir = TempDir::new("queue-origin-roundtrip");
        let queue = VecDeque::from([qi("/music/manual.flac"), ai("/music/auto.flac")]);
        save_queue(&dir.0, &queue).unwrap();
        assert_eq!(load_queue(&dir.0).unwrap(), Vec::from(queue));
    }

    #[test]
    fn legacy_string_queue_entries_migrate_to_manual() {
        let dir = TempDir::new("queue-legacy-manual");
        fs::write(
            dir.0.join(QUEUE_FILE),
            br#"["/music/a.flac","/music/b.flac"]"#,
        )
        .unwrap();
        let loaded = load_queue(&dir.0).unwrap();
        assert_eq!(
            loaded,
            vec![
                PathBuf::from("/music/a.flac"),
                PathBuf::from("/music/b.flac")
            ]
        );
        assert!(loaded
            .iter()
            .all(|item| item.origin == QueueOrigin::Manual && !item.entry_id.is_empty()));
        assert_ne!(loaded[0].entry_id, loaded[1].entry_id);
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "funkot-player-store-test-{name}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn load_queue_missing_file_is_empty_not_an_error() {
        let dir = TempDir::new("missing");
        let loaded = load_queue(&dir.0).unwrap();
        assert!(loaded.is_empty());
    }

    #[test]
    fn save_then_load_round_trips_order() {
        let dir = TempDir::new("roundtrip");
        let mut queue: VecDeque<PathBuf> = VecDeque::new();
        queue.push_back(PathBuf::from("/music/a.flac"));
        queue.push_back(PathBuf::from("/music/b.mp3"));
        queue.push_back(PathBuf::from("/music/c.wav"));

        save_queue(&dir.0, &queue).unwrap();
        let loaded = load_queue(&dir.0).unwrap();

        assert_eq!(
            loaded,
            vec![
                PathBuf::from("/music/a.flac"),
                PathBuf::from("/music/b.mp3"),
                PathBuf::from("/music/c.wav"),
            ]
        );
    }

    #[test]
    fn save_overwrites_previous_contents() {
        let dir = TempDir::new("overwrite");
        let mut queue: VecDeque<PathBuf> = VecDeque::new();
        queue.push_back(PathBuf::from("/music/a.flac"));
        save_queue(&dir.0, &queue).unwrap();

        let mut queue2: VecDeque<PathBuf> = VecDeque::new();
        queue2.push_back(PathBuf::from("/music/b.flac"));
        save_queue(&dir.0, &queue2).unwrap();

        let loaded = load_queue(&dir.0).unwrap();
        assert_eq!(loaded, vec![PathBuf::from("/music/b.flac")]);
    }

    #[test]
    fn overrides_round_trip_one_side_at_a_time() {
        let dir = TempDir::new("overrides");
        let mut o = Overrides::new();
        o.insert(
            "aaa".into(),
            BarOverride {
                intro_bars: Some(32),
                ..Default::default()
            },
        );
        o.insert(
            "bbb".into(),
            BarOverride {
                outro_structure_bars: Some(16),
                ..Default::default()
            },
        );

        save_overrides(&dir.0, &o).unwrap();
        let loaded = load_overrides(&dir.0);

        assert_eq!(loaded, o);
        assert_eq!(loaded["aaa"].outro_structure_bars, None);
        assert_eq!(loaded["bbb"].intro_bars, None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn save_non_regenerable_json_write_failure_preserves_existing_files() {
        const CHILD_DIR: &str = "FUNKOT_OVERRIDE_WRITE_LIMIT_DIR";

        if let Some(dir) = std::env::var_os(CHILD_DIR) {
            let dir = PathBuf::from(dir);
            let mut oversized = Overrides::new();
            let mut flags = Flags::new();
            let mut labels = Labels::new();
            let mut history = History::new();
            let mut dismissed = Dismissed::new();
            for index in 0..16 {
                let key = format!("track-{index}-{}", "x".repeat(128));
                oversized.insert(
                    key.clone(),
                    BarOverride {
                        intro_bars: Some(32),
                        outro_structure_bars: Some(16),
                        funkot: Some(true),
                    },
                );
                flags.insert(
                    key.clone(),
                    TransitionFlag {
                        count: index,
                        last_flagged_ms: u64::from(index),
                    },
                );
                labels.insert(
                    key.clone(),
                    TrackLabel {
                        verdict: index % 2 == 0,
                        labeled_at_ms: u64::from(index),
                    },
                );
                history.insert(
                    key.clone(),
                    PlayRecord {
                        count: index,
                        last_played_ms: u64::from(index),
                    },
                );
                dismissed.insert(key);
            }
            assert!(save_overrides(&dir, &oversized).is_err());
            assert!(save_flags(&dir, &flags).is_err());
            assert!(save_labels(&dir, &labels).is_err());
            assert!(save_history(&dir, &history).is_err());
            assert!(save_dismissed(&dir, &dismissed).is_err());
            return;
        }

        let dir = TempDir::new("non-regenerable-write-limit");
        let mut original_overrides = Overrides::new();
        original_overrides.insert(
            "saved-track".into(),
            BarOverride {
                intro_bars: Some(8),
                ..Default::default()
            },
        );
        let mut original_flags = Flags::new();
        original_flags.insert(
            "saved-track".into(),
            TransitionFlag {
                count: 1,
                last_flagged_ms: 1,
            },
        );
        let mut original_labels = Labels::new();
        original_labels.insert(
            "saved-track".into(),
            TrackLabel {
                verdict: true,
                labeled_at_ms: 1,
            },
        );
        let mut original_history = History::new();
        original_history.insert(
            "saved-track".into(),
            PlayRecord {
                count: 1,
                last_played_ms: 1,
            },
        );
        let original_dismissed = Dismissed::from(["saved-track".to_string()]);
        save_overrides(&dir.0, &original_overrides).unwrap();
        save_flags(&dir.0, &original_flags).unwrap();
        save_labels(&dir.0, &original_labels).unwrap();
        save_history(&dir.0, &original_history).unwrap();
        save_dismissed(&dir.0, &original_dismissed).unwrap();
        let before = [
            (LIBRARY_FILE, fs::read(dir.0.join(LIBRARY_FILE)).unwrap()),
            (FLAGS_FILE, fs::read(dir.0.join(FLAGS_FILE)).unwrap()),
            (LABELS_FILE, fs::read(dir.0.join(LABELS_FILE)).unwrap()),
            (HISTORY_FILE, fs::read(dir.0.join(HISTORY_FILE)).unwrap()),
            (
                DISMISSED_FILE,
                fs::read(dir.0.join(DISMISSED_FILE)).unwrap(),
            ),
        ];
        assert!(before.iter().all(|(_, bytes)| bytes.len() < 512));

        let _stores = crate::playback_state::process_spawn_guard();
        let status = std::process::Command::new("/bin/sh")
            .args([
                "-c",
                "trap '' XFSZ; ulimit -f 1; exec \"$@\"",
                "overrides-write-limit",
            ])
            .arg(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "store::tests::save_non_regenerable_json_write_failure_preserves_existing_files",
                "--nocapture",
            ])
            .env(CHILD_DIR, &dir.0)
            // The file-size limit also applies to inherited output; a parent
            // writing to a regular file would fail the child's own report.
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .output()
            .unwrap();
        assert!(
            status.status.success(),
            "child did not observe a write error: {}\n{}{}",
            status.status,
            String::from_utf8_lossy(&status.stdout),
            String::from_utf8_lossy(&status.stderr),
        );

        let changed: Vec<_> = before
            .iter()
            .filter_map(|(file, expected)| {
                (fs::read(dir.0.join(file)).unwrap() != *expected).then_some(*file)
            })
            .collect();
        assert!(
            changed.is_empty(),
            "files changed after a failed save: {changed:?}"
        );
        assert_eq!(load_overrides(&dir.0), original_overrides);
        assert_eq!(load_flags(&dir.0), original_flags);
        assert_eq!(load_labels(&dir.0), original_labels);
        assert_eq!(load_history(&dir.0), original_history);
        assert_eq!(load_dismissed(&dir.0), original_dismissed);
        let leftovers: Vec<_> = fs::read_dir(&dir.0)
            .unwrap()
            .map(|entry| entry.unwrap())
            .filter(|entry| entry.file_name().to_string_lossy().contains(".part"))
            .collect();
        assert!(leftovers.is_empty(), "tmp left behind: {leftovers:?}");
    }

    #[test]
    fn missing_overrides_file_is_empty() {
        let dir = TempDir::new("overrides-missing");
        assert!(load_overrides(&dir.0).is_empty());
    }

    #[test]
    fn corrupt_overrides_file_is_empty_not_a_panic() {
        let dir = TempDir::new("overrides-corrupt");
        fs::write(dir.0.join(LIBRARY_FILE), b"{not json").unwrap();
        assert!(load_overrides(&dir.0).is_empty());
    }

    #[test]
    fn hash_index_round_trip() {
        let dir = TempDir::new("hash-index-roundtrip");
        let mut index = HashIndex::new();
        index.insert(
            "/music/a.flac".into(),
            HashIndexEntry {
                metadata_version: 0,
                embedded_metadata: None,
                metadata_error: None,
                mtime_ms: 1_700_000_000_000,
                len: 4096,
                hash: "abc".into(),
                tags_cached: true,
                title: Some("A".into()),
                artist: Some("Artist".into()),
                first_seen: None,
                added_order: Some(7),
            },
        );
        save_hash_index(&dir.0, &index).unwrap();
        assert_eq!(load_hash_index(&dir.0).index, index);
    }

    #[test]
    fn hash_index_old_entry_deserializes_without_tags() {
        let dir = TempDir::new("hash-index-old-format");
        fs::write(
            dir.0.join(HASH_INDEX_FILE),
            br#"{"/music/a.flac":{"mtime_ms":1,"len":10,"hash":"abc"}}"#,
        )
        .unwrap();
        let loaded = load_hash_index(&dir.0);
        assert_eq!(loaded.provenance, HashIndexProvenance::Loaded);
        let entry = &loaded.index["/music/a.flac"];
        assert_eq!(entry.hash, "abc");
        assert!(!entry.tags_cached);
        assert!(entry.title.is_none());
        assert!(entry.artist.is_none());
        assert!(entry.first_seen.is_none());
        assert!(entry.added_order.is_none());
    }

    #[test]
    fn missing_hash_index_file_is_empty() {
        let dir = TempDir::new("hash-index-missing");
        let loaded = load_hash_index(&dir.0);
        assert!(loaded.index.is_empty());
        assert_eq!(loaded.provenance, HashIndexProvenance::Missing);
    }

    #[test]
    fn corrupt_hash_index_file_is_empty_not_a_panic() {
        let dir = TempDir::new("hash-index-corrupt");
        fs::write(dir.0.join(HASH_INDEX_FILE), b"{not json").unwrap();
        let loaded = load_hash_index(&dir.0);
        assert!(loaded.index.is_empty());
        assert_eq!(loaded.provenance, HashIndexProvenance::Corrupt);
    }

    #[test]
    fn empty_object_hash_index_is_loaded_not_missing() {
        let dir = TempDir::new("hash-index-empty-object");
        fs::write(dir.0.join(HASH_INDEX_FILE), b"{}").unwrap();
        let loaded = load_hash_index(&dir.0);
        assert!(loaded.index.is_empty());
        assert_eq!(loaded.provenance, HashIndexProvenance::Loaded);
    }

    #[test]
    fn resolve_reuses_cached_hash_when_mtime_and_len_match() {
        let dir = TempDir::new("hash-index-hit");
        let path = dir.0.join("track.wav");
        fs::write(&path, vec![1u8; 256]).unwrap();

        let mut index = HashIndex::new();
        let first = resolve_content_hash(&path, &mut index).unwrap();
        assert_eq!(index.len(), 1);

        let mtime = fs::metadata(&path).unwrap().modified().unwrap();
        fs::write(&path, vec![9u8; 256]).unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(mtime)
            .unwrap();

        let second = resolve_content_hash(&path, &mut index).unwrap();
        assert_eq!(first, second);
        let fresh = funkot_core::cache::content_hash(&path).unwrap();
        assert_ne!(first, fresh);
    }

    #[test]
    fn resolve_rehashes_when_len_changes() {
        let dir = TempDir::new("hash-index-len");
        let path = dir.0.join("track.wav");
        fs::write(&path, vec![1u8; 128]).unwrap();

        let mut index = HashIndex::new();
        let first = resolve_content_hash(&path, &mut index).unwrap();

        fs::write(&path, vec![1u8; 256]).unwrap();
        let second = resolve_content_hash(&path, &mut index).unwrap();
        assert_ne!(first, second);
        let key = path.to_string_lossy().into_owned();
        assert_eq!(index[&key].len, 256);
        assert_eq!(index[&key].hash, second);
    }

    #[test]
    fn resolve_rehashes_when_mtime_changes() {
        let dir = TempDir::new("hash-index-mtime");
        let path = dir.0.join("track.wav");
        fs::write(&path, vec![1u8; 128]).unwrap();

        let mut index = HashIndex::new();
        let first = resolve_content_hash(&path, &mut index).unwrap();

        let old_mtime_ms = index[&path.to_string_lossy().into_owned()].mtime_ms;
        let later = std::time::SystemTime::UNIX_EPOCH
            + std::time::Duration::from_millis(old_mtime_ms + 5_000);
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(later)
            .unwrap();

        let second = resolve_content_hash(&path, &mut index).unwrap();
        assert_eq!(first, second);
        let entry = &index[&path.to_string_lossy().into_owned()];
        assert_eq!(entry.hash, second);
        assert_eq!(entry.mtime_ms, old_mtime_ms + 5_000);
    }

    #[test]
    fn save_hash_index_after_prune_drops_unseen_paths() {
        let dir = TempDir::new("hash-index-prune");
        let mut index = HashIndex::new();
        index.insert(
            "/music/kept.flac".into(),
            HashIndexEntry {
                metadata_version: 0,
                embedded_metadata: None,
                metadata_error: None,
                mtime_ms: 1,
                len: 10,
                hash: "kept".into(),
                tags_cached: false,
                title: None,
                artist: None,
                first_seen: None,
                added_order: None,
            },
        );
        index.insert(
            "/music/gone.flac".into(),
            HashIndexEntry {
                metadata_version: 0,
                embedded_metadata: None,
                metadata_error: None,
                mtime_ms: 2,
                len: 20,
                hash: "gone".into(),
                tags_cached: false,
                title: None,
                artist: None,
                first_seen: None,
                added_order: None,
            },
        );
        index.retain(|path, _| path == "/music/kept.flac");
        save_hash_index(&dir.0, &index).unwrap();
        let loaded = load_hash_index(&dir.0).index;
        assert_eq!(loaded.len(), 1);
        assert!(loaded.contains_key("/music/kept.flac"));
        assert!(!loaded.contains_key("/music/gone.flac"));
    }

    #[test]
    fn resolve_library_reuses_tags_when_fingerprint_and_tags_cached() {
        let dir = TempDir::new("hash-index-tags-hit");
        let path = dir.0.join("track.wav");
        fs::write(&path, vec![1u8; 256]).unwrap();
        let (mtime_ms, len) = file_mtime_ms_and_len(&path).unwrap();
        let key = path.to_string_lossy().into_owned();

        let mut index = HashIndex::new();
        index.insert(
            key.clone(),
            HashIndexEntry {
                metadata_version: 0,
                embedded_metadata: None,
                metadata_error: None,
                mtime_ms,
                len,
                hash: "stale-hash".into(),
                tags_cached: true,
                title: Some("Cached Title".into()),
                artist: Some("Cached Artist".into()),
                first_seen: None,
                added_order: None,
            },
        );

        let mtime = fs::metadata(&path).unwrap().modified().unwrap();
        fs::write(&path, vec![9u8; 256]).unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(mtime)
            .unwrap();

        let resolved = resolve_library_file(&path, &mut index).unwrap();
        assert_eq!(resolved.hash, "stale-hash");
        assert_eq!(resolved.title.as_deref(), Some("Cached Title"));
        assert_eq!(resolved.artist.as_deref(), Some("Cached Artist"));
        let fresh = funkot_core::cache::content_hash(&path).unwrap();
        assert_ne!(resolved.hash, fresh);
        assert_eq!(index[&key].title.as_deref(), Some("Cached Title"));
    }

    fn write_silent_wav(path: &Path, fill: u8) {
        let sample_rate = 8_000u32;
        let channels = 1u16;
        let bits = 16u16;
        let n_samples = 64u32;
        let data_size = n_samples * (bits as u32 / 8) * u32::from(channels);
        let mut buf = Vec::with_capacity(44 + data_size as usize);
        buf.extend_from_slice(b"RIFF");
        buf.extend_from_slice(&(36 + data_size).to_le_bytes());
        buf.extend_from_slice(b"WAVE");
        buf.extend_from_slice(b"fmt ");
        buf.extend_from_slice(&16u32.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&channels.to_le_bytes());
        buf.extend_from_slice(&sample_rate.to_le_bytes());
        let byte_rate = sample_rate * u32::from(channels) * (u32::from(bits) / 8);
        buf.extend_from_slice(&byte_rate.to_le_bytes());
        let block_align = channels * bits / 8;
        buf.extend_from_slice(&block_align.to_le_bytes());
        buf.extend_from_slice(&bits.to_le_bytes());
        buf.extend_from_slice(b"data");
        buf.extend_from_slice(&data_size.to_le_bytes());
        buf.extend(std::iter::repeat_n(fill, data_size as usize));
        fs::write(path, buf).unwrap();
    }

    #[test]
    fn resolve_library_upgrades_old_entry_tags_without_rehash() {
        let dir = TempDir::new("hash-index-tags-upgrade");
        let path = dir.0.join("track.wav");
        write_silent_wav(&path, 1);
        let (mtime_ms, len) = file_mtime_ms_and_len(&path).unwrap();
        let key = path.to_string_lossy().into_owned();

        let mut index = HashIndex::new();
        index.insert(
            key.clone(),
            HashIndexEntry {
                metadata_version: 0,
                embedded_metadata: None,
                metadata_error: None,
                mtime_ms,
                len,
                hash: "kept-hash".into(),
                tags_cached: false,
                title: None,
                artist: None,
                first_seen: None,
                added_order: None,
            },
        );

        let mtime = fs::metadata(&path).unwrap().modified().unwrap();
        write_silent_wav(&path, 9);
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(mtime)
            .unwrap();

        let resolved = resolve_library_file(&path, &mut index).unwrap();
        assert_eq!(resolved.hash, "kept-hash");
        let fresh = funkot_core::cache::content_hash(&path).unwrap();
        assert_ne!(resolved.hash, fresh);

        let entry = &index[&key];
        assert!(entry.tags_cached);
        assert_eq!(entry.hash, "kept-hash");
        assert!(entry.title.is_none());
        assert!(entry.artist.is_none());
    }

    #[test]
    fn resolve_content_hash_miss_inserts_without_tags() {
        let dir = TempDir::new("hash-index-hash-only-miss");
        let path = dir.0.join("track.wav");
        fs::write(&path, vec![1u8; 128]).unwrap();

        let mut index = HashIndex::new();
        let hash = resolve_content_hash(&path, &mut index).unwrap();
        let key = path.to_string_lossy().into_owned();
        let entry = &index[&key];
        assert_eq!(entry.hash, hash);
        assert!(!entry.tags_cached);
        assert!(entry.title.is_none());
        assert!(entry.artist.is_none());
    }

    #[test]
    fn resolve_content_hash_hit_preserves_tags() {
        let dir = TempDir::new("hash-index-hash-preserves-tags");
        let path = dir.0.join("track.wav");
        fs::write(&path, vec![1u8; 128]).unwrap();
        let (mtime_ms, len) = file_mtime_ms_and_len(&path).unwrap();
        let key = path.to_string_lossy().into_owned();

        let mut index = HashIndex::new();
        index.insert(
            key.clone(),
            HashIndexEntry {
                metadata_version: 0,
                embedded_metadata: None,
                metadata_error: None,
                mtime_ms,
                len,
                hash: "h".into(),
                tags_cached: true,
                title: Some("T".into()),
                artist: Some("A".into()),
                first_seen: None,
                added_order: None,
            },
        );

        assert_eq!(resolve_content_hash(&path, &mut index).unwrap(), "h");
        let entry = &index[&key];
        assert!(entry.tags_cached);
        assert_eq!(entry.title.as_deref(), Some("T"));
        assert_eq!(entry.artist.as_deref(), Some("A"));
    }

    #[test]
    fn migrate_moves_all_files_and_leaves_nothing_behind() {
        let old = TempDir::new("migrate-old");
        let new = TempDir::new("migrate-new");

        let mut queue: VecDeque<PathBuf> = VecDeque::new();
        queue.push_back(PathBuf::from("/music/a.flac"));
        fs::write(
            old.0.join(QUEUE_FILE),
            serde_json::to_vec_pretty(&queue).unwrap(),
        )
        .unwrap();
        let mut o = Overrides::new();
        o.insert(
            "aaa".into(),
            BarOverride {
                intro_bars: Some(32),
                ..Default::default()
            },
        );
        save_overrides(&old.0, &o).unwrap();
        let mut flags = Flags::new();
        flags.insert(
            flag_key("from", "to"),
            TransitionFlag {
                count: 1,
                last_flagged_ms: 1,
            },
        );
        save_flags(&old.0, &flags).unwrap();

        migrate_from(&old.0, &new.0);

        assert_eq!(
            load_queue(&new.0).unwrap(),
            vec![PathBuf::from("/music/a.flac")]
        );
        assert_eq!(load_overrides(&new.0), o);
        assert_eq!(load_flags(&new.0), flags);
        assert!(!old.0.join(QUEUE_FILE).exists());
        assert!(!old.0.join(LIBRARY_FILE).exists());
        assert!(!old.0.join(FLAGS_FILE).exists());
    }

    #[test]
    fn migrate_with_nothing_to_move_is_a_no_op() {
        let old = TempDir::new("migrate-empty-old");
        let new = TempDir::new("migrate-empty-new");
        migrate_from(&old.0, &new.0);
        assert!(load_queue(&new.0).unwrap().is_empty());
        assert!(load_overrides(&new.0).is_empty());
        assert!(load_flags(&new.0).is_empty());
    }

    #[test]
    fn migrate_keeps_the_destination_when_both_exist() {
        let old = TempDir::new("migrate-both-old");
        let new = TempDir::new("migrate-both-new");

        let mut stale: VecDeque<PathBuf> = VecDeque::new();
        stale.push_back(PathBuf::from("/music/stale.flac"));
        save_queue(&old.0, &stale).unwrap();
        let mut live: VecDeque<PathBuf> = VecDeque::new();
        live.push_back(PathBuf::from("/music/live.flac"));
        save_queue(&new.0, &live).unwrap();

        migrate_from(&old.0, &new.0);

        assert_eq!(
            load_queue(&new.0).unwrap(),
            vec![PathBuf::from("/music/live.flac")]
        );
    }

    #[test]
    fn migrate_from_the_same_directory_leaves_the_file_alone() {
        let dir = TempDir::new("migrate-same");
        let mut queue: VecDeque<PathBuf> = VecDeque::new();
        queue.push_back(PathBuf::from("/music/a.flac"));
        save_queue(&dir.0, &queue).unwrap();

        migrate_from(&dir.0, &dir.0);

        assert_eq!(
            load_queue(&dir.0).unwrap(),
            vec![PathBuf::from("/music/a.flac")]
        );
    }

    #[test]
    fn save_empty_queue_round_trips_to_empty() {
        let dir = TempDir::new("empty");
        let queue: VecDeque<PathBuf> = VecDeque::new();
        save_queue(&dir.0, &queue).unwrap();
        let loaded = load_queue(&dir.0).unwrap();
        assert!(loaded.is_empty());
    }

    #[test]
    fn flags_round_trip() {
        let dir = TempDir::new("flags-roundtrip");
        let mut flags = Flags::new();
        flags.insert(
            flag_key("aaa", "bbb"),
            TransitionFlag {
                count: 3,
                last_flagged_ms: 1_700_000_000_000,
            },
        );
        save_flags(&dir.0, &flags).unwrap();
        assert_eq!(load_flags(&dir.0), flags);
    }

    #[test]
    fn missing_flags_file_is_empty() {
        let dir = TempDir::new("flags-missing");
        assert!(load_flags(&dir.0).is_empty());
    }

    #[test]
    fn corrupt_flags_file_is_empty_not_a_panic() {
        let dir = TempDir::new("flags-corrupt");
        fs::write(dir.0.join(FLAGS_FILE), b"{not json").unwrap();
        assert!(load_flags(&dir.0).is_empty());
    }

    #[test]
    fn missing_labels_file_is_empty() {
        let dir = TempDir::new("labels-missing");
        assert!(load_labels(&dir.0).is_empty());
    }

    #[test]
    fn corrupt_labels_file_is_empty_not_a_panic() {
        let dir = TempDir::new("labels-corrupt");
        fs::write(dir.0.join(LABELS_FILE), b"{not json").unwrap();
        assert!(load_labels(&dir.0).is_empty());
    }

    #[test]
    fn labels_round_trip_verdict_and_timestamp() {
        let dir = TempDir::new("labels-roundtrip");
        let mut labels = Labels::new();
        labels.insert(
            "hash-true".into(),
            TrackLabel {
                verdict: true,
                labeled_at_ms: 1_700_000_000_000,
            },
        );
        labels.insert(
            "hash-false".into(),
            TrackLabel {
                verdict: false,
                labeled_at_ms: 1_700_000_000_100,
            },
        );
        save_labels(&dir.0, &labels).unwrap();
        assert_eq!(load_labels(&dir.0), labels);
    }

    #[test]
    fn labels_false_verdict_distinct_from_unlabeled() {
        let dir = TempDir::new("labels-false-vs-absent");
        let mut labels = Labels::new();
        labels.insert(
            "labeled-false".into(),
            TrackLabel {
                verdict: false,
                labeled_at_ms: 42,
            },
        );
        save_labels(&dir.0, &labels).unwrap();
        let loaded = load_labels(&dir.0);
        assert_eq!(loaded.get("labeled-false").map(|l| l.verdict), Some(false));
        assert!(!loaded.contains_key("never-labeled"));
    }

    #[test]
    fn flagging_same_key_twice_increments_count() {
        let dir = TempDir::new("flags-merge");
        let key = flag_key("from_hash", "to_hash");

        let mut flags = Flags::new();
        flags.insert(
            key.clone(),
            TransitionFlag {
                count: 1,
                last_flagged_ms: 100,
            },
        );
        save_flags(&dir.0, &flags).unwrap();

        let mut flags = load_flags(&dir.0);
        let entry = flags.entry(key.clone()).or_insert(TransitionFlag {
            count: 0,
            last_flagged_ms: 0,
        });
        entry.count += 1;
        entry.last_flagged_ms = 200;
        save_flags(&dir.0, &flags).unwrap();

        let loaded = load_flags(&dir.0);
        assert_eq!(loaded[&key].count, 2);
        assert_eq!(loaded[&key].last_flagged_ms, 200);
    }

    #[test]
    fn missing_history_file_is_empty() {
        let dir = TempDir::new("history-missing");
        assert!(load_history(&dir.0).is_empty());
    }

    #[test]
    fn corrupt_history_file_is_empty_not_a_panic() {
        let dir = TempDir::new("history-corrupt");
        fs::write(dir.0.join(HISTORY_FILE), b"{not json").unwrap();
        assert!(load_history(&dir.0).is_empty());
    }

    #[test]
    fn history_round_trip_count_and_timestamp() {
        let dir = TempDir::new("history-roundtrip");
        let mut history = History::new();
        history.insert(
            "hash-a".into(),
            PlayRecord {
                count: 3,
                last_played_ms: 1_700_000_000_000,
            },
        );
        save_history(&dir.0, &history).unwrap();
        assert_eq!(load_history(&dir.0), history);
    }

    #[test]
    fn record_play_same_hash_twice_increments_count() {
        let mut history = History::new();
        record_play(&mut history, "same-hash", 100);
        record_play(&mut history, "same-hash", 200);
        let entry = &history["same-hash"];
        assert_eq!(entry.count, 2);
        assert_eq!(entry.last_played_ms, 200);
    }

    fn play(at_ms: u64, hash: &str, origin: Option<QueueOrigin>) -> PlayLogEntry {
        PlayLogEntry {
            at_ms,
            hash: hash.into(),
            origin,
        }
    }

    fn indexed(path: &str, hash: &str, title: Option<&str>) -> (String, HashIndexEntry) {
        (
            path.into(),
            HashIndexEntry {
                metadata_version: 0,
                embedded_metadata: None,
                metadata_error: None,
                mtime_ms: 1,
                len: 1,
                hash: hash.into(),
                tags_cached: true,
                title: title.map(str::to_string),
                artist: Some("Artist".into()),
                first_seen: None,
                added_order: None,
            },
        )
    }

    #[test]
    fn missing_play_log_is_empty() {
        let dir = TempDir::new("play-log-missing");
        assert!(load_play_log(&dir.0).is_empty());
    }

    #[test]
    fn append_play_log_keeps_earlier_lines() {
        let dir = TempDir::new("play-log-append");
        append_play_log(&dir.0, &play(100, "a", Some(QueueOrigin::Manual))).unwrap();
        append_play_log(&dir.0, &play(200, "b", None)).unwrap();
        append_play_log(&dir.0, &play(300, "a", Some(QueueOrigin::Automatic))).unwrap();

        let log = load_play_log(&dir.0);
        assert_eq!(
            log.iter().map(|e| e.at_ms).collect::<Vec<_>>(),
            vec![100, 200, 300],
        );
        assert_eq!(log[0].hash, "a");
        assert_eq!(log[2].hash, "a");
        assert_eq!(log[0].origin, Some(QueueOrigin::Manual));
        assert_eq!(log[1].origin, None);
    }

    #[test]
    fn play_log_skips_a_bad_line_and_keeps_the_rest() {
        let log = parse_play_log(
            b"{\"at_ms\":1,\"hash\":\"a\"}\n{not json}\n{\"at_ms\":3,\"hash\":\"c\"}\n",
        );
        assert_eq!(log.iter().map(|e| e.at_ms).collect::<Vec<_>>(), vec![1, 3],);
    }

    #[test]
    fn play_log_survives_a_truncated_final_line() {
        let log = parse_play_log(b"{\"at_ms\":1,\"hash\":\"a\"}\n{\"at_ms\":2,\"ha");
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].at_ms, 1);
    }

    #[test]
    fn compact_play_log_keeps_the_newest() {
        let dir = TempDir::new("play-log-compact");
        for at_ms in 1..=10 {
            append_play_log(&dir.0, &play(at_ms, "a", None)).unwrap();
        }
        compact_play_log(&dir.0, 3).unwrap();
        assert_eq!(
            load_play_log(&dir.0)
                .iter()
                .map(|e| e.at_ms)
                .collect::<Vec<_>>(),
            vec![8, 9, 10],
        );
    }

    #[test]
    fn compaction_triggers_only_past_the_size() {
        let dir = TempDir::new("play-log-trigger");
        assert!(!play_log_needs_compaction(&dir.0, 10));
        append_play_log(&dir.0, &play(1, "a", None)).unwrap();
        assert!(play_log_needs_compaction(&dir.0, 10));
        assert!(!play_log_needs_compaction(&dir.0, 1_000_000));
    }

    #[test]
    fn clear_play_log_is_ok_when_there_is_no_file() {
        let dir = TempDir::new("play-log-clear-missing");
        clear_play_log(&dir.0).unwrap();
        append_play_log(&dir.0, &play(1, "a", None)).unwrap();
        clear_play_log(&dir.0).unwrap();
        assert!(load_play_log(&dir.0).is_empty());
    }

    #[test]
    fn build_play_history_names_rows_newest_first() {
        let log = vec![
            play(100, "h-a", Some(QueueOrigin::Manual)),
            play(200, "h-b", None),
            play(300, "h-a", Some(QueueOrigin::Automatic)),
        ];
        let mut history = History::new();
        history.insert(
            "h-a".into(),
            PlayRecord {
                count: 2,
                last_played_ms: 300,
            },
        );
        history.insert(
            "h-b".into(),
            PlayRecord {
                count: 1,
                last_played_ms: 200,
            },
        );
        let mut index = HashIndex::new();
        let (path, entry) = indexed("/music/a.m4a", "h-a", Some("A"));
        index.insert(path, entry);
        let (path, entry) = indexed("/music/b.m4a", "h-b", Some("B"));
        index.insert(path, entry);

        let view = build_play_history(&log, &history, &index, 10);

        assert_eq!(view.log_total, 3);
        assert_eq!(
            view.log.iter().map(|r| r.at_ms).collect::<Vec<_>>(),
            vec![300, 200, 100],
        );
        assert_eq!(view.log[0].title, "A");
        assert_eq!(view.log[0].origin.as_deref(), Some("automatic"));
        assert_eq!(view.log[1].origin, None);
        assert!(!view.log[0].missing);
        assert_eq!(
            view.tracks
                .iter()
                .map(|r| (r.track_hash.as_str(), r.count))
                .collect::<Vec<_>>(),
            vec![("h-a", 2), ("h-b", 1)],
        );
    }

    #[test]
    fn build_play_history_limits_only_the_log() {
        let log = vec![
            play(1, "h-a", None),
            play(2, "h-a", None),
            play(3, "h-a", None),
        ];
        let mut history = History::new();
        for (n, hash) in ["h-a", "h-b"].iter().enumerate() {
            history.insert(
                (*hash).into(),
                PlayRecord {
                    count: 1,
                    last_played_ms: n as u64 + 1,
                },
            );
        }
        let view = build_play_history(&log, &history, &HashIndex::new(), 2);
        assert_eq!(view.log.len(), 2);
        assert_eq!(view.log_total, 3);
        assert_eq!(view.tracks.len(), 2);
    }

    #[test]
    fn build_play_history_marks_a_track_that_left_the_library() {
        let log = vec![play(100, "gone", None)];
        let mut history = History::new();
        history.insert(
            "gone".into(),
            PlayRecord {
                count: 1,
                last_played_ms: 100,
            },
        );
        let view = build_play_history(&log, &history, &HashIndex::new(), 10);
        assert!(view.log[0].missing);
        assert_eq!(view.log[0].path, None);
        assert_eq!(view.log[0].title, MISSING_TITLE);
        assert!(view.tracks[0].missing);
    }

    #[test]
    fn build_play_history_falls_back_to_the_file_name() {
        let log = vec![play(1, "h", None)];
        let mut index = HashIndex::new();
        let (path, entry) = indexed("/music/sub/Untagged.m4a", "h", None);
        index.insert(path, entry);
        let view = build_play_history(&log, &History::new(), &index, 10);
        assert_eq!(view.log[0].title, "Untagged.m4a");
    }

    #[test]
    fn build_play_history_picks_the_lowest_path_for_a_shared_hash() {
        let log = vec![play(1, "same", None)];
        let mut index = HashIndex::new();
        let (path, entry) = indexed("/music/z.m4a", "same", Some("Z"));
        index.insert(path, entry);
        let (path, entry) = indexed("/music/a.m4a", "same", Some("A"));
        index.insert(path, entry);
        let view = build_play_history(&log, &History::new(), &index, 10);
        assert_eq!(view.log[0].path.as_deref(), Some("/music/a.m4a"));
        assert_eq!(view.log[0].title, "A");
    }

    fn meta(title: &str, artist: &str, intro_low: bool, outro_low: bool) -> FlagTrackMeta {
        FlagTrackMeta {
            title: title.into(),
            artist: artist.into(),
            intro_low_confidence: intro_low,
            outro_low_confidence: outro_low,
            path: Some(format!("/music/{title}.flac")),
            intro_bars: Some(16),
            outro_structure_bars: Some(32),
            outro_bars: Some(48),
            intro_manual: false,
            outro_manual: false,
            analyzed: true,
        }
    }

    fn flag(count: u32) -> TransitionFlag {
        TransitionFlag {
            count,
            last_flagged_ms: 0,
        }
    }

    #[test]
    fn aggregate_splits_outgoing_and_incoming() {
        let mut flags = Flags::new();
        flags.insert(flag_key("aaa", "bbb"), flag(1));
        let mut meta_map = BTreeMap::new();
        meta_map.insert("aaa".into(), meta("Alpha", "ArtA", false, true));
        meta_map.insert("bbb".into(), meta("Beta", "ArtB", true, false));

        let rows = aggregate_flags(&flags, &meta_map, &Dismissed::new());
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].role, ROLE_OUTGOING);
        assert_eq!(rows[0].track_hash, "aaa");
        assert_eq!(rows[0].title, "Alpha");
        assert!(rows[0].low_confidence);
        assert_eq!(rows[0].partners.len(), 1);
        assert_eq!(rows[0].partners[0].track_hash, "bbb");
        assert_eq!(
            rows[0].partners[0].path.as_deref(),
            Some("/music/Beta.flac")
        );
        assert_eq!(rows[0].path.as_deref(), Some("/music/Alpha.flac"));
        assert!(rows[0].analyzed);
        assert_eq!(rows[0].intro_bars, Some(16));
        assert_eq!(rows[0].outro_structure_bars, Some(32));
        assert_eq!(rows[0].outro_bars, Some(48));

        assert_eq!(rows[1].role, ROLE_INCOMING);
        assert_eq!(rows[1].track_hash, "bbb");
        assert_eq!(rows[1].title, "Beta");
        assert!(rows[1].low_confidence);
        assert_eq!(rows[1].partners[0].track_hash, "aaa");
        assert!(rows[1].analyzed);
    }

    #[test]
    fn aggregate_sums_counts_across_partners() {
        let mut flags = Flags::new();
        flags.insert(flag_key("aaa", "bbb"), flag(2));
        flags.insert(flag_key("aaa", "ccc"), flag(3));
        let mut meta_map = BTreeMap::new();
        meta_map.insert("aaa".into(), meta("Alpha", "", false, false));
        meta_map.insert("bbb".into(), meta("Beta", "", false, false));
        meta_map.insert("ccc".into(), meta("Gamma", "", false, false));

        let rows = aggregate_flags(&flags, &meta_map, &Dismissed::new());
        let out = rows
            .iter()
            .find(|r| r.track_hash == "aaa" && r.role == ROLE_OUTGOING)
            .expect("outgoing aaa");
        assert_eq!(out.count, 5);
        assert_eq!(out.partners.len(), 2);
        assert_eq!(out.partners[0].track_hash, "ccc");
        assert_eq!(out.partners[0].count, 3);
        assert_eq!(out.partners[1].track_hash, "bbb");
        assert_eq!(out.partners[1].count, 2);
    }

    #[test]
    fn aggregate_sorts_by_count_role_title() {
        let mut flags = Flags::new();
        flags.insert(
            flag_key("aaa", "bbb"),
            TransitionFlag {
                count: 1,
                last_flagged_ms: 9_999,
            },
        );
        flags.insert(
            flag_key("ccc", "ddd"),
            TransitionFlag {
                count: 3,
                last_flagged_ms: 1,
            },
        );
        flags.insert(flag_key("bbb", "eee"), flag(1));
        let mut meta_map = BTreeMap::new();
        meta_map.insert("aaa".into(), meta("Alpha", "", false, false));
        meta_map.insert("bbb".into(), meta("Beta", "", false, false));
        meta_map.insert("ccc".into(), meta("Gamma", "", false, false));
        meta_map.insert("ddd".into(), meta("Delta", "", false, false));
        meta_map.insert("eee".into(), meta("Epsilon", "", false, false));

        let rows = aggregate_flags(&flags, &meta_map, &Dismissed::new());
        assert_eq!(rows[0].track_hash, "ccc");
        assert_eq!(rows[0].role, ROLE_OUTGOING);
        assert_eq!(rows[0].count, 3);
        assert_eq!(rows[1].track_hash, "ddd");
        assert_eq!(rows[1].role, ROLE_INCOMING);
        assert_eq!(rows[1].count, 3);

        let count1: Vec<_> = rows.iter().filter(|r| r.count == 1).collect();
        let outgoings: Vec<_> = count1
            .iter()
            .filter(|r| r.role == ROLE_OUTGOING)
            .map(|r| r.title.as_str())
            .collect();
        assert_eq!(outgoings, vec!["Alpha", "Beta"]);
        assert!(
            count1.iter().position(|r| r.role == ROLE_OUTGOING).unwrap()
                < count1.iter().position(|r| r.role == ROLE_INCOMING).unwrap()
        );
    }

    #[test]
    fn aggregate_marks_missing_hashes() {
        let mut flags = Flags::new();
        flags.insert(flag_key("aaa", "zzz"), flag(2));
        let mut meta_map = BTreeMap::new();
        meta_map.insert("aaa".into(), meta("Alpha", "Art", false, true));

        let rows = aggregate_flags(&flags, &meta_map, &Dismissed::new());
        let missing = rows
            .iter()
            .find(|r| r.track_hash == "zzz")
            .expect("missing incoming");
        assert!(missing.missing);
        assert_eq!(missing.title, "");
        assert!(!missing.low_confidence);
        assert_eq!(missing.role, ROLE_INCOMING);
        assert!(!missing.analyzed);
        assert_eq!(missing.path, None);
        assert_eq!(missing.intro_bars, None);
        assert_eq!(missing.outro_structure_bars, None);
        assert_eq!(missing.outro_bars, None);
        assert!(!missing.intro_manual);
        assert!(!missing.outro_manual);

        let out = rows
            .iter()
            .find(|r| r.track_hash == "aaa")
            .expect("outgoing aaa");
        assert!(!out.missing);
        assert!(out.low_confidence);
        assert!(out.analyzed);
        assert_eq!(out.partners[0].track_hash, "zzz");
        assert!(out.partners[0].missing);
        assert_eq!(out.partners[0].title, "");
        assert_eq!(out.partners[0].path, None);
    }

    #[test]
    fn aggregate_hides_dismissed_row_only() {
        let mut flags = Flags::new();
        flags.insert(flag_key("aaa", "bbb"), flag(1));
        let mut meta_map = BTreeMap::new();
        meta_map.insert("aaa".into(), meta("Alpha", "", false, false));
        meta_map.insert("bbb".into(), meta("Beta", "", false, false));

        let rows = aggregate_flags(&flags, &meta_map, &Dismissed::new());
        assert_eq!(rows.len(), 2);

        let mut dismissed = Dismissed::new();
        dismissed.insert(dismiss_key("aaa", ROLE_OUTGOING));
        let rows = aggregate_flags(&flags, &meta_map, &dismissed);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].track_hash, "bbb");
        assert_eq!(rows[0].role, ROLE_INCOMING);
        assert!(flags.contains_key(&flag_key("aaa", "bbb")));
        assert_eq!(flags[&flag_key("aaa", "bbb")].count, 1);
    }

    #[test]
    fn aggregate_hides_both_dismissed_rows() {
        let mut flags = Flags::new();
        flags.insert(flag_key("aaa", "bbb"), flag(1));
        let mut meta_map = BTreeMap::new();
        meta_map.insert("aaa".into(), meta("Alpha", "", false, false));
        meta_map.insert("bbb".into(), meta("Beta", "", false, false));

        let mut dismissed = Dismissed::new();
        dismissed.insert(dismiss_key("aaa", ROLE_OUTGOING));
        dismissed.insert(dismiss_key("bbb", ROLE_INCOMING));
        assert!(aggregate_flags(&flags, &meta_map, &dismissed).is_empty());
        assert!(flags.contains_key(&flag_key("aaa", "bbb")));
    }

    #[test]
    fn dismissed_round_trip() {
        let dir = TempDir::new("dismissed-roundtrip");
        let mut dismissed = Dismissed::new();
        dismissed.insert(dismiss_key("aaa", ROLE_OUTGOING));
        dismissed.insert(dismiss_key("bbb", ROLE_INCOMING));
        save_dismissed(&dir.0, &dismissed).unwrap();
        assert_eq!(load_dismissed(&dir.0), dismissed);
    }

    #[test]
    fn missing_dismissed_file_is_empty() {
        let dir = TempDir::new("dismissed-missing");
        assert!(load_dismissed(&dir.0).is_empty());
    }

    #[test]
    fn corrupt_dismissed_file_is_empty_not_a_panic() {
        let dir = TempDir::new("dismissed-corrupt");
        fs::write(dir.0.join(DISMISSED_FILE), b"{not json").unwrap();
        assert!(load_dismissed(&dir.0).is_empty());
    }

    #[test]
    fn aggregate_sorts_partners_by_count_then_title() {
        let mut flags = Flags::new();
        flags.insert(flag_key("aaa", "bbb"), flag(2));
        flags.insert(flag_key("aaa", "ccc"), flag(2));
        flags.insert(flag_key("aaa", "ddd"), flag(5));
        let mut meta_map = BTreeMap::new();
        meta_map.insert("aaa".into(), meta("Alpha", "", false, false));
        meta_map.insert("bbb".into(), meta("Zulu", "", false, false));
        meta_map.insert("ccc".into(), meta("Mike", "", false, false));
        meta_map.insert("ddd".into(), meta("Delta", "", false, false));

        let rows = aggregate_flags(&flags, &meta_map, &Dismissed::new());
        let out = rows
            .iter()
            .find(|r| r.role == ROLE_OUTGOING && r.track_hash == "aaa")
            .expect("outgoing");
        assert_eq!(
            out.partners
                .iter()
                .map(|p| (p.title.as_str(), p.count))
                .collect::<Vec<_>>(),
            vec![("Delta", 5), ("Mike", 2), ("Zulu", 2)]
        );
    }

    #[test]
    fn aggregate_empty_flags_is_empty() {
        let flags = Flags::new();
        let meta_map = BTreeMap::new();
        assert!(aggregate_flags(&flags, &meta_map, &Dismissed::new()).is_empty());
    }

    fn read_zip_entry(path: &Path, name: &str) -> Vec<u8> {
        let file = fs::File::open(path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let mut entry = archive.by_name(name).unwrap();
        assert_eq!(
            entry.compression(),
            zip::CompressionMethod::Stored,
            "{name}"
        );
        let mut buf = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut buf).unwrap();
        buf
    }

    #[test]
    fn feedback_zip_stores_files_and_empty_object_fallback() {
        let dir = TempDir::new("feedback-zip");
        let library = br#"{"aaa":{"intro_bars":16}}"#;
        fs::write(dir.0.join(LIBRARY_FILE), library).unwrap();
        fs::write(
            dir.0.join("playlists.json"),
            br#"{"name":"private set","path":"private/music.wav"}"#,
        )
        .unwrap();

        let meta = FeedbackMeta {
            version_name: "0.1.0".into(),
            version_code: 1000,
            funkot_core_git: "abc123def456".into(),
            device_model: "test-device".into(),
            sent_at: "2026-08-05T13:37:00Z".into(),
        };

        let dest = dir.0.join("out").join("funkot-feedback.zip");
        write_feedback_zip(&dir.0, &dest, &meta).unwrap();

        {
            let file = fs::File::open(&dest).unwrap();
            let mut archive = zip::ZipArchive::new(file).unwrap();
            assert_eq!(archive.len(), 3);
            assert!(archive.by_name("playlists.json").is_err());
        }
        assert_eq!(read_zip_entry(&dest, LIBRARY_FILE), library);
        assert_eq!(read_zip_entry(&dest, FLAGS_FILE), b"{}");
        let parsed_meta: FeedbackMeta =
            serde_json::from_slice(&read_zip_entry(&dest, META_FILE)).unwrap();
        assert_eq!(parsed_meta, meta);
        assert!(!read_zip_entry(&dest, META_FILE)
            .windows(b"nickname".len())
            .any(|w| w == b"nickname"));
        assert_eq!(fs::read(dir.0.join(LIBRARY_FILE)).unwrap(), library);
        assert!(!dir.0.join(FLAGS_FILE).exists());
        assert!(!dir.0.join(QUEUE_FILE).exists());
        assert!(!dir.0.join(DISMISSED_FILE).exists());
    }

    #[test]
    fn utc_rfc3339_from_unix_secs_formats_epoch() {
        assert_eq!(utc_rfc3339_from_unix_secs(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_rfc3339_from_unix_secs(86_400), "1970-01-02T00:00:00Z");
        assert_eq!(
            utc_rfc3339_from_unix_secs(1_785_937_020),
            "2026-08-05T13:37:00Z"
        );
    }

    #[test]
    fn feedback_filename_stamp_strips_separators() {
        assert_eq!(
            feedback_filename_stamp("2026-08-05T13:37:00Z"),
            "20260805T133700Z"
        );
    }

    #[test]
    fn session_round_trips() {
        let dir = TempDir::new("session-roundtrip");
        let session = Session {
            in_flight: vec![qi("/music/active.flac"), qi("/music/reserved.flac")],
            paused: true,
        };
        save_session(&dir.0, &session).unwrap();
        assert_eq!(load_session(&dir.0), session);
    }

    #[test]
    fn legacy_session_in_flight_entries_migrate_to_manual() {
        let dir = TempDir::new("session-legacy-manual");
        fs::write(
            dir.0.join(SESSION_FILE),
            br#"{"in_flight":["/music/active.flac"],"paused":false}"#,
        )
        .unwrap();
        let loaded = load_session(&dir.0).in_flight;
        assert_eq!(loaded, vec![PathBuf::from("/music/active.flac")]);
        assert_eq!(loaded[0].origin, QueueOrigin::Manual);
        assert!(!loaded[0].entry_id.is_empty());
    }

    #[test]
    fn consumed_preload_does_not_resurrect_rows_deleted_before_start() {
        let dir = TempDir::new("preload-consumes-session");
        let session = Session {
            in_flight: vec![qi("/music/old-active.flac")],
            paused: false,
        };
        save_session(&dir.0, &session).unwrap();
        let restored = restored_pending(&session.in_flight, &[]);
        save_restored_queue_and_clear_session(&dir.0, &VecDeque::from(restored)).unwrap();

        save_queue(&dir.0, &VecDeque::<QueueItem>::new()).unwrap();

        let at_start = restored_pending(
            &load_session(&dir.0).in_flight,
            &load_queue(&dir.0).unwrap(),
        );
        assert!(at_start.is_empty());
    }

    #[test]
    fn missing_session_file_is_default() {
        let dir = TempDir::new("session-missing");
        assert_eq!(load_session(&dir.0), Session::new());
    }

    #[test]
    fn corrupt_session_file_is_default_not_a_panic() {
        let dir = TempDir::new("session-corrupt");
        fs::write(dir.0.join(SESSION_FILE), b"{not json").unwrap();
        assert_eq!(load_session(&dir.0), Session::new());
    }

    #[test]
    fn settings_missing_file_is_default() {
        let dir = TempDir::new("settings-missing");
        assert_eq!(load_settings(&dir.0), Settings::default());
    }

    #[test]
    fn settings_round_trip_music_dir() {
        let dir = TempDir::new("settings-roundtrip");
        let settings = Settings {
            music_dir: Some(PathBuf::from("/somewhere/Music")),
            ..Default::default()
        };
        save_settings(&dir.0, &settings).unwrap();
        assert_eq!(load_settings(&dir.0), settings);
    }

    #[test]
    fn settings_round_trip_allow_non_funkot() {
        let dir = TempDir::new("settings-allow-non-funkot");
        let settings = Settings {
            allow_non_funkot: true,
            ..Default::default()
        };
        save_settings(&dir.0, &settings).unwrap();
        assert_eq!(load_settings(&dir.0), settings);
        assert!(Settings::default().allow_non_funkot);
    }

    #[test]
    fn settings_round_trip_allow_non_funkot_explicit_false() {
        let dir = TempDir::new("settings-allow-non-funkot-false");
        let settings = Settings {
            allow_non_funkot: false,
            ..Default::default()
        };
        save_settings(&dir.0, &settings).unwrap();
        let loaded = load_settings(&dir.0);
        assert_eq!(loaded, settings);
        assert!(!loaded.allow_non_funkot);
    }

    #[test]
    fn settings_round_trip_locale() {
        let dir = TempDir::new("settings-locale");
        let settings = Settings {
            locale: Some("id".into()),
            ..Default::default()
        };
        save_settings(&dir.0, &settings).unwrap();
        assert_eq!(load_settings(&dir.0).locale.as_deref(), Some("id"));
    }

    #[test]
    fn settings_old_json_without_locale_stays_unset() {
        let dir = TempDir::new("settings-legacy-locale");
        fs::write(
            dir.0.join(SETTINGS_FILE),
            br#"{"music_dir":"/somewhere/Music","allow_non_funkot":true}"#,
        )
        .unwrap();
        assert_eq!(load_settings(&dir.0).locale, None);
    }

    #[test]
    fn settings_old_json_without_allow_non_funkot_defaults_true() {
        let dir = TempDir::new("settings-legacy");
        fs::write(
            dir.0.join(SETTINGS_FILE),
            br#"{"music_dir":"/somewhere/Music"}"#,
        )
        .unwrap();
        let loaded = load_settings(&dir.0);
        assert_eq!(
            loaded.music_dir.as_deref(),
            Some(Path::new("/somewhere/Music"))
        );
        assert!(loaded.allow_non_funkot);
    }

    #[test]
    fn settings_round_trip_labeling_mode() {
        let dir = TempDir::new("settings-labeling-mode");
        let settings = Settings {
            labeling_mode: true,
            ..Default::default()
        };
        save_settings(&dir.0, &settings).unwrap();
        assert_eq!(load_settings(&dir.0), settings);
        assert!(!Settings::default().labeling_mode);
    }

    #[test]
    fn settings_old_json_without_labeling_mode_defaults_false() {
        let dir = TempDir::new("settings-legacy-labeling-mode");
        fs::write(
            dir.0.join(SETTINGS_FILE),
            br#"{"music_dir":"/somewhere/Music"}"#,
        )
        .unwrap();
        let loaded = load_settings(&dir.0);
        assert_eq!(
            loaded.music_dir.as_deref(),
            Some(Path::new("/somewhere/Music"))
        );
        assert!(!loaded.labeling_mode);
    }

    #[test]
    fn settings_corrupt_file_is_default() {
        let dir = TempDir::new("settings-corrupt");
        fs::write(dir.0.join(SETTINGS_FILE), b"{not json").unwrap();
        assert_eq!(load_settings(&dir.0), Settings::default());
    }

    #[cfg(desktop)]
    #[test]
    fn window_frame_round_trip() {
        let dir = TempDir::new("window-roundtrip");
        let frame = WindowFrame::new(1100.0, 760.0, false).unwrap();
        save_window_frame(&dir.0, &frame).unwrap();
        assert_eq!(load_window_frame(&dir.0), Some(frame));
    }

    #[cfg(desktop)]
    #[test]
    fn window_frame_round_trip_maximized() {
        let dir = TempDir::new("window-maximized");
        let frame = WindowFrame::new(1024.0, 760.0, true).unwrap();
        save_window_frame(&dir.0, &frame).unwrap();
        assert_eq!(load_window_frame(&dir.0), Some(frame));
    }

    #[cfg(desktop)]
    #[test]
    fn missing_window_file_is_none() {
        let dir = TempDir::new("window-missing");
        assert_eq!(load_window_frame(&dir.0), None);
    }

    #[cfg(desktop)]
    #[test]
    fn corrupt_window_file_is_none_not_a_panic() {
        let dir = TempDir::new("window-corrupt");
        fs::write(dir.0.join(WINDOW_FILE), b"{not json").unwrap();
        assert_eq!(load_window_frame(&dir.0), None);
    }

    #[cfg(desktop)]
    #[test]
    fn window_json_without_maximized_defaults_false() {
        let dir = TempDir::new("window-legacy");
        fs::write(
            dir.0.join(WINDOW_FILE),
            br#"{"width":900.0,"height":700.0}"#,
        )
        .unwrap();
        let loaded = load_window_frame(&dir.0).unwrap();
        assert_eq!(loaded.width, 900.0);
        assert_eq!(loaded.height, 700.0);
        assert!(!loaded.maximized);
    }

    #[cfg(desktop)]
    #[test]
    fn window_frame_rejects_too_small() {
        assert!(WindowFrame::new(199.0, 760.0, false).is_none());
        assert!(WindowFrame::new(1024.0, 199.0, false).is_none());
        assert!(WindowFrame::new(0.0, 760.0, false).is_none());
    }

    #[cfg(desktop)]
    #[test]
    fn window_frame_rejects_non_finite() {
        assert!(WindowFrame::new(f64::NAN, 760.0, false).is_none());
        assert!(WindowFrame::new(1024.0, f64::INFINITY, false).is_none());
    }

    #[cfg(desktop)]
    #[test]
    fn window_frame_clamps_oversized_on_new() {
        let frame = WindowFrame::new(20_000.0, 760.0, false).unwrap();
        assert_eq!(frame.width, WINDOW_FRAME_MAX);
        assert_eq!(frame.height, 760.0);
    }

    #[cfg(desktop)]
    #[test]
    fn window_frame_clamp_to_monitor() {
        let frame = WindowFrame::new(2000.0, 1200.0, true).unwrap();
        let clamped = frame.clamp_to(1280.0, 720.0);
        assert_eq!(clamped.width, 1280.0);
        assert_eq!(clamped.height, 720.0);
        assert!(clamped.maximized);
    }

    #[test]
    fn bar_override_funkot_round_trip() {
        let dir = TempDir::new("override-funkot");
        let mut o = Overrides::new();
        o.insert(
            "hash".into(),
            BarOverride {
                funkot: Some(false),
                ..Default::default()
            },
        );
        save_overrides(&dir.0, &o).unwrap();
        let loaded = load_overrides(&dir.0);
        assert_eq!(loaded["hash"].funkot, Some(false));
        assert!(!effective_is_funkot(true, loaded["hash"].funkot));
        assert!(effective_is_funkot(true, None));
    }

    #[test]
    fn restored_pending_puts_in_flight_before_saved_queue() {
        let in_flight = vec![qi("/music/active.flac")];
        let saved = vec![qi("/music/next.flac")];
        let restored = restored_pending(&in_flight, &saved);
        assert_eq!(
            restored,
            vec![
                PathBuf::from("/music/active.flac"),
                PathBuf::from("/music/next.flac"),
            ]
        );
    }

    #[test]
    fn restored_pending_dedupes_keeping_first_occurrence() {
        let in_flight = vec![qi("/music/a.flac")];
        let saved = vec![in_flight[0].clone(), qi("/music/b.flac")];
        let restored = restored_pending(&in_flight, &saved);
        assert_eq!(
            restored,
            vec![
                PathBuf::from("/music/a.flac"),
                PathBuf::from("/music/b.flac"),
            ]
        );
    }

    #[test]
    fn restored_pending_keeps_missing_paths_until_user_deletes_them() {
        let in_flight = vec![qi("/music/gone.flac"), qi("/music/still-here.flac")];
        let saved = vec![qi("/music/also-gone.flac")];
        assert_eq!(
            restored_pending(&in_flight, &saved),
            vec![in_flight[0].clone(), in_flight[1].clone(), saved[0].clone()]
        );
    }

    #[test]
    fn restored_pending_both_empty_is_empty() {
        assert!(restored_pending(&[], &[]).is_empty());
    }

    #[test]
    fn restored_pending_keeps_active_first_then_manual_then_automatic() {
        let in_flight = vec![ai("active"), ai("reserved-auto")];
        let saved = vec![qi("manual-1"), ai("auto-2"), qi("manual-2")];
        assert_eq!(
            restored_pending(&in_flight, &saved),
            vec![
                in_flight[0].clone(),
                saved[0].clone(),
                saved[2].clone(),
                in_flight[1].clone(),
                saved[1].clone(),
            ]
        );
    }

    #[test]
    fn restored_pending_without_active_partitions_all_saved_items() {
        let saved = vec![ai("auto-1"), qi("manual"), ai("auto-2")];
        assert_eq!(
            restored_pending(&[], &saved),
            vec![saved[1].clone(), saved[0].clone(), saved[2].clone()]
        );
    }

    #[test]
    fn restored_pending_preserves_same_path_with_different_origins() {
        let path = "/music/same.flac";
        let automatic = ai(path);
        let manual = qi(path);
        assert_eq!(
            restored_pending(
                std::slice::from_ref(&automatic),
                std::slice::from_ref(&manual)
            ),
            vec![automatic, manual]
        );
    }

    #[test]
    fn restart_preserves_duplicate_occurrences_and_merges_same_id_overlap_once() {
        let dir = TempDir::new("restart-occurrence-ids");
        let first = qi("/music/same.flac");
        let second = qi("/music/same.flac");
        assert_ne!(first.entry_id, second.entry_id);
        let session = Session {
            in_flight: vec![first.clone(), second.clone()],
            paused: false,
        };
        let pending = VecDeque::from([first.clone(), second.clone()]);
        save_session(&dir.0, &session).unwrap();
        save_queue(&dir.0, &pending).unwrap();
        let restored = restored_pending(
            &load_session(&dir.0).in_flight,
            &load_queue(&dir.0).unwrap(),
        );
        assert_eq!(restored, vec![first.clone(), second.clone()]);
        save_restored_queue_and_clear_session(&dir.0, &VecDeque::from(restored)).unwrap();
        assert!(load_session(&dir.0).in_flight.is_empty());
        assert_eq!(load_queue(&dir.0).unwrap(), vec![first, second]);
    }

    #[test]
    fn legacy_overlap_preserves_ambiguous_same_path_occurrences() {
        let dir = TempDir::new("legacy-overlap");
        fs::write(
            dir.0.join(QUEUE_FILE),
            br#"[{"path":"same","origin":"manual"},"same"]"#,
        )
        .unwrap();
        fs::write(
            dir.0.join(SESSION_FILE),
            br#"{"in_flight":["same"],"paused":false}"#,
        )
        .unwrap();
        let restored = restored_pending(
            &load_session(&dir.0).in_flight,
            &load_queue(&dir.0).unwrap(),
        );
        assert_eq!(restored.len(), 3);
        assert!(restored
            .iter()
            .all(|item| item.path == Path::new("same") && item.origin == QueueOrigin::Manual));
        assert_eq!(
            restored
                .iter()
                .map(|item| &item.entry_id)
                .collect::<std::collections::HashSet<_>>()
                .len(),
            3
        );
    }

    #[test]
    fn restore_and_revoke_use_id_even_if_occurrence_metadata_changed() {
        let active = qi("old-path");
        let mut saved = active.clone();
        saved.path = PathBuf::from("new-path");
        saved.origin = QueueOrigin::Automatic;
        assert_eq!(
            restored_pending(std::slice::from_ref(&active), std::slice::from_ref(&saved)),
            vec![active.clone()]
        );
        let mut in_flight = vec![active];
        retire_revoked(&mut in_flight, &saved);
        assert!(in_flight.is_empty());
    }

    #[test]
    fn restored_folder_pos_finds_the_next_track() {
        let tracks = vec![
            PathBuf::from("/music/a.flac"),
            PathBuf::from("/music/b.flac"),
            PathBuf::from("/music/c.flac"),
        ];
        assert_eq!(
            restored_folder_pos(&tracks, Some(Path::new("/music/a.flac"))),
            1
        );
    }

    #[test]
    fn restored_folder_pos_wraps_after_the_last_track() {
        let tracks = vec![
            PathBuf::from("/music/a.flac"),
            PathBuf::from("/music/b.flac"),
            PathBuf::from("/music/c.flac"),
        ];
        assert_eq!(
            restored_folder_pos(&tracks, Some(Path::new("/music/c.flac"))),
            0
        );
    }

    #[test]
    fn restored_folder_pos_falls_back_to_zero_when_not_found() {
        let tracks = vec![
            PathBuf::from("/music/a.flac"),
            PathBuf::from("/music/b.flac"),
        ];
        assert_eq!(
            restored_folder_pos(&tracks, Some(Path::new("/music/removed.flac"))),
            0
        );
    }

    #[test]
    fn restored_folder_pos_falls_back_to_zero_when_none() {
        let tracks = vec![PathBuf::from("/music/a.flac")];
        assert_eq!(restored_folder_pos(&tracks, None), 0);
    }

    #[test]
    fn retire_revoked_removes_exact_id_among_duplicate_paths() {
        let mut in_flight = vec![qi("/music/x.flac"), qi("/music/x.flac")];
        let active = in_flight[0].clone();
        let revoked = in_flight[1].clone();
        retire_revoked(&mut in_flight, &revoked);
        assert_eq!(in_flight, vec![active]);
    }

    #[test]
    fn retire_revoked_with_no_match_leaves_in_flight_unchanged() {
        let mut in_flight = vec![qi("/music/a.flac"), qi("/music/b.flac")];
        retire_revoked(&mut in_flight, &qi("/music/c.flac"));
        assert_eq!(
            in_flight,
            vec![
                PathBuf::from("/music/a.flac"),
                PathBuf::from("/music/b.flac")
            ]
        );
    }

    #[test]
    fn retire_revoked_on_empty_in_flight_is_a_noop() {
        let mut in_flight: Vec<QueueItem> = Vec::new();
        let revoked = qi("/music/a.flac");
        retire_revoked(&mut in_flight, &revoked);
        assert!(in_flight.is_empty());
    }

    #[test]
    fn retire_revoked_with_one_matching_element_empties_it() {
        let mut in_flight = vec![qi("/music/a.flac")];
        let revoked = in_flight[0].clone();
        retire_revoked(&mut in_flight, &revoked);
        assert!(in_flight.is_empty());
    }

    #[test]
    fn played_duplicate_paths_do_not_return_from_session_after_restart() {
        let dir = TempDir::new("session-played-duplicate-paths");
        let first = qi("/music/a.flac");
        let second = qi("/music/a.flac");
        let later = qi("/music/b.flac");
        let queue = crate::queue::new_shared_queue();
        crate::queue::replace_pending(&queue, vec![first.clone(), second.clone(), later.clone()]);
        let mut session = Session {
            in_flight: vec![first.clone(), second.clone(), later.clone()],
            paused: false,
        };
        for played in [&first, &second] {
            assert!(crate::queue::mark_started(&queue, played));
            retire_revoked(&mut session.in_flight, played);
            save_queue(
                &dir.0,
                &VecDeque::from(crate::queue::pending_snapshot(&queue)),
            )
            .unwrap();
            save_session(&dir.0, &session).unwrap();
        }
        let restored = restored_pending(
            &load_session(&dir.0).in_flight,
            &load_queue(&dir.0).unwrap(),
        );
        assert_eq!(restored, vec![later]);
    }

    #[test]
    fn settings_old_json_without_arrivals_baseline_done_defaults_false() {
        let dir = TempDir::new("settings-legacy-arrivals");
        fs::write(
            dir.0.join(SETTINGS_FILE),
            br#"{"music_dir":"/somewhere/Music"}"#,
        )
        .unwrap();
        let loaded = load_settings(&dir.0);
        assert!(!loaded.arrivals_baseline_done);
        assert!(!Settings::default().arrivals_baseline_done);
    }

    #[test]
    fn arrivals_kind_covers_all_decision_2_branches() {
        assert_eq!(
            arrivals_kind(false, HashIndexProvenance::Loaded),
            ArrivalsKind::Baseline
        );
        assert_eq!(
            arrivals_kind(false, HashIndexProvenance::Missing),
            ArrivalsKind::Baseline
        );
        assert_eq!(
            arrivals_kind(true, HashIndexProvenance::Loaded),
            ArrivalsKind::Normal
        );
        assert_eq!(
            arrivals_kind(true, HashIndexProvenance::Missing),
            ArrivalsKind::Recovery
        );
        assert_eq!(
            arrivals_kind(true, HashIndexProvenance::Corrupt),
            ArrivalsKind::Recovery
        );
    }

    #[test]
    fn arrivals_commit_plan_branches() {
        assert_eq!(
            arrivals_commit_plan(ArrivalsKind::Normal, true),
            ArrivalsCommitPlan {
                save_index: true,
                mark_baseline_done: false,
            }
        );
        assert_eq!(
            arrivals_commit_plan(ArrivalsKind::Normal, false),
            ArrivalsCommitPlan {
                save_index: true,
                mark_baseline_done: false,
            }
        );
        assert_eq!(
            arrivals_commit_plan(ArrivalsKind::Baseline, true),
            ArrivalsCommitPlan {
                save_index: true,
                mark_baseline_done: true,
            }
        );
        assert_eq!(
            arrivals_commit_plan(ArrivalsKind::Baseline, false),
            ArrivalsCommitPlan {
                save_index: false,
                mark_baseline_done: false,
            }
        );
        assert_eq!(
            arrivals_commit_plan(ArrivalsKind::Recovery, true),
            ArrivalsCommitPlan {
                save_index: true,
                mark_baseline_done: true,
            }
        );
        assert_eq!(
            arrivals_commit_plan(ArrivalsKind::Recovery, false),
            ArrivalsCommitPlan {
                save_index: false,
                mark_baseline_done: false,
            }
        );
    }

    #[test]
    fn empty_baseline_then_new_path_is_stamped() {
        let dir = TempDir::new("arrivals-empty-baseline");
        save_hash_index(&dir.0, &HashIndex::new()).unwrap();
        let loaded = load_hash_index(&dir.0);
        assert_eq!(loaded.provenance, HashIndexProvenance::Loaded);
        assert!(loaded.index.is_empty());
        assert_eq!(arrivals_kind(true, loaded.provenance), ArrivalsKind::Normal);

        let mut index = HashIndex::new();
        index.insert(
            "/music/old.flac".into(),
            HashIndexEntry {
                metadata_version: 0,
                embedded_metadata: None,
                metadata_error: None,
                mtime_ms: 1,
                len: 1,
                hash: "old".into(),
                tags_cached: false,
                title: None,
                artist: None,
                first_seen: None,
                added_order: None,
            },
        );
        let original_keys: BTreeSet<String> = index.keys().cloned().collect();
        index.insert(
            "/music/new.flac".into(),
            HashIndexEntry {
                metadata_version: 0,
                embedded_metadata: None,
                metadata_error: None,
                mtime_ms: 2,
                len: 2,
                hash: "new".into(),
                tags_cached: false,
                title: None,
                artist: None,
                first_seen: None,
                added_order: None,
            },
        );
        stamp_new_paths(&mut index, &original_keys, "2026-08-30T00:00:00Z");
        assert!(index["/music/old.flac"].first_seen.is_none());
        assert_eq!(
            index["/music/new.flac"].first_seen.as_deref(),
            Some("2026-08-30T00:00:00Z")
        );
    }

    #[test]
    fn incomplete_recovery_skips_save_and_complete_does_not_false_stamp() {
        let plan = arrivals_commit_plan(ArrivalsKind::Recovery, false);
        assert!(!plan.save_index);
        assert!(!plan.mark_baseline_done);

        let mut index = HashIndex::new();
        index.insert(
            "/music/existing.flac".into(),
            HashIndexEntry {
                metadata_version: 0,
                embedded_metadata: None,
                metadata_error: None,
                mtime_ms: 1,
                len: 1,
                hash: "e".into(),
                tags_cached: false,
                title: None,
                artist: None,
                first_seen: None,
                added_order: None,
            },
        );
        let scan_keys: BTreeSet<String> = ["/music/existing.flac".into()].into_iter().collect();
        apply_baseline_markers(&mut index, &scan_keys);
        let original_keys = scan_keys.clone();
        stamp_new_paths(&mut index, &original_keys, "2026-08-30T00:00:00Z");
        assert!(index["/music/existing.flac"].first_seen.is_none());
    }

    #[test]
    fn stamp_new_paths_never_touches_original_none() {
        let mut index = HashIndex::new();
        index.insert(
            "/music/a.flac".into(),
            HashIndexEntry {
                metadata_version: 0,
                embedded_metadata: None,
                metadata_error: None,
                mtime_ms: 1,
                len: 1,
                hash: "a".into(),
                tags_cached: false,
                title: None,
                artist: None,
                first_seen: None,
                added_order: None,
            },
        );
        let original: BTreeSet<String> = ["/music/a.flac".into()].into_iter().collect();
        stamp_new_paths(&mut index, &original, "NOW");
        assert!(index["/music/a.flac"].first_seen.is_none());
    }

    #[test]
    fn stamp_missing_added_order_migrates_the_whole_index_as_one_batch() {
        let mut index = HashIndex::new();
        index.insert("/a".into(), entry("ha", None));
        index.insert("/b".into(), entry("hb", None));
        index.insert("/missed".into(), entry("hm", None));
        index.get_mut("/b").unwrap().added_order = Some(4);
        assert_eq!(stamp_missing_added_order(&mut index, 5), Some(()));

        assert_eq!(index["/a"].added_order, Some(5));
        assert_eq!(index["/b"].added_order, Some(4));
        assert_eq!(index["/missed"].added_order, Some(5));
    }

    #[test]
    fn stamp_missing_added_order_puts_first_seen_arrivals_in_a_newer_batch() {
        let mut index = HashIndex::new();
        index.insert("/old".into(), entry("ho", None));
        index.insert("/kept".into(), entry("hk", None));
        index.insert("/new-a".into(), entry("hn1", Some("2026-08-30T11:21:00Z")));
        index.insert("/new-b".into(), entry("hn2", Some("2026-08-30T11:22:00Z")));
        index.get_mut("/kept").unwrap().added_order = Some(4);
        assert_eq!(stamp_missing_added_order(&mut index, 5), Some(()));

        assert_eq!(index["/old"].added_order, Some(5));
        assert_eq!(index["/kept"].added_order, Some(4));
        assert_eq!(index["/new-a"].added_order, Some(6));
        assert_eq!(index["/new-b"].added_order, Some(6));
    }

    #[test]
    fn stamp_missing_added_order_keeps_a_recent_only_scan_as_one_batch() {
        let mut index = HashIndex::new();
        index.insert("/old".into(), entry("ho", None));
        index.insert("/new".into(), entry("hn", Some("2026-08-30T11:21:00Z")));
        index.get_mut("/old").unwrap().added_order = Some(7);
        assert_eq!(stamp_missing_added_order(&mut index, 8), Some(()));

        assert_eq!(index["/old"].added_order, Some(7));
        assert_eq!(index["/new"].added_order, Some(8));
    }

    #[test]
    fn next_added_order_is_strictly_monotonic_across_scans() {
        let mut index = HashIndex::new();
        assert_eq!(next_added_order(&index), Some(1));
        index.insert("/a".into(), entry("ha", None));
        index.get_mut("/a").unwrap().added_order = Some(7);
        assert_eq!(next_added_order(&index), Some(8));
        index.get_mut("/a").unwrap().added_order = Some(u64::MAX);
        assert_eq!(next_added_order(&index), None);
    }

    #[test]
    fn resolve_content_hash_same_hash_keeps_legacy_none_first_seen() {
        let dir = TempDir::new("resolve-same-hash-none");
        let path = dir.0.join("track.wav");
        fs::write(&path, vec![1u8; 128]).unwrap();
        let (mtime_ms, len) = file_mtime_ms_and_len(&path).unwrap();
        let key = path.to_string_lossy().into_owned();
        let hash = funkot_core::cache::content_hash(&path).unwrap();

        let mut index = HashIndex::new();
        index.insert(
            key.clone(),
            HashIndexEntry {
                metadata_version: 0,
                embedded_metadata: None,
                metadata_error: None,
                mtime_ms: mtime_ms.saturating_sub(1),
                len,
                hash: hash.clone(),
                tags_cached: true,
                title: Some("T".into()),
                artist: Some("A".into()),
                first_seen: None,
                added_order: Some(3),
            },
        );
        let later =
            std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_millis(mtime_ms + 5_000);
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(later)
            .unwrap();

        assert_eq!(resolve_content_hash(&path, &mut index).unwrap(), hash);
        let entry = &index[&key];
        assert!(entry.first_seen.is_none());
        assert_eq!(entry.added_order, Some(3));
        assert!(entry.tags_cached);
        assert_eq!(entry.title.as_deref(), Some("T"));
    }

    #[test]
    fn resolve_content_hash_hash_change_stamps_first_seen() {
        let dir = TempDir::new("resolve-hash-change");
        let path = dir.0.join("track.wav");
        fs::write(&path, vec![1u8; 128]).unwrap();
        let (mtime_ms, len) = file_mtime_ms_and_len(&path).unwrap();
        let key = path.to_string_lossy().into_owned();

        let mut index = HashIndex::new();
        index.insert(
            key.clone(),
            HashIndexEntry {
                metadata_version: 0,
                embedded_metadata: None,
                metadata_error: None,
                mtime_ms,
                len,
                hash: "old-hash".into(),
                tags_cached: true,
                title: Some("T".into()),
                artist: Some("A".into()),
                first_seen: None,
                added_order: None,
            },
        );
        fs::write(&path, vec![2u8; 256]).unwrap();

        let new_hash = resolve_content_hash(&path, &mut index).unwrap();
        assert_ne!(new_hash, "old-hash");
        let entry = &index[&key];
        assert!(entry.first_seen.is_some());
        assert!(entry.added_order.is_none());
        assert!(!entry.tags_cached);
        assert!(entry.title.is_none());
    }

    #[test]
    fn resolve_library_tags_upgrade_preserves_first_seen() {
        let dir = TempDir::new("resolve-lib-keep-first-seen");
        let path = dir.0.join("track.wav");
        write_silent_wav(&path, 1);
        let (mtime_ms, len) = file_mtime_ms_and_len(&path).unwrap();
        let key = path.to_string_lossy().into_owned();

        let mut index = HashIndex::new();
        index.insert(
            key.clone(),
            HashIndexEntry {
                metadata_version: 0,
                embedded_metadata: None,
                metadata_error: None,
                mtime_ms,
                len,
                hash: "kept-hash".into(),
                tags_cached: false,
                title: None,
                artist: None,
                first_seen: Some("2020-01-01T00:00:00Z".into()),
                added_order: None,
            },
        );

        resolve_library_file(&path, &mut index).unwrap();
        assert_eq!(
            index[&key].first_seen.as_deref(),
            Some("2020-01-01T00:00:00Z")
        );
        assert!(index[&key].tags_cached);
    }

    #[test]
    fn write_atomic_with_removes_tmp_on_write_failure() {
        let dir = TempDir::new("atomic-write-fail");
        let dest = dir.0.join("settings.json");
        let result = write_atomic_with(
            &dest,
            b"{}",
            |_tmp, _b| Err(io::Error::other("write fail")),
            |_from, _to| Ok(()),
            |tmp| {
                let _ = fs::remove_file(tmp);
            },
        );
        assert!(result.is_err());
        let leftovers: Vec<_> = fs::read_dir(&dir.0)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".part"))
            .collect();
        assert!(leftovers.is_empty(), "tmp left behind: {leftovers:?}");
        assert!(!dest.exists());
    }

    #[test]
    fn write_atomic_with_removes_tmp_on_rename_failure() {
        let dir = TempDir::new("atomic-rename-fail");
        let dest = dir.0.join("settings.json");
        let result = write_atomic_with(
            &dest,
            b"{}",
            |tmp, b| fs::write(tmp, b),
            |_from, _to| Err(io::Error::other("rename fail")),
            |tmp| {
                let _ = fs::remove_file(tmp);
            },
        );
        assert!(result.is_err());
        let leftovers: Vec<_> = fs::read_dir(&dir.0)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".part"))
            .collect();
        assert!(leftovers.is_empty(), "tmp left behind: {leftovers:?}");
    }

    #[test]
    fn settings_atomic_save_reader_sees_only_complete_json() {
        let dir = TempDir::new("settings-atomic-reader");
        let old = Settings {
            allow_non_funkot: true,
            arrivals_baseline_done: false,
            ..Default::default()
        };
        save_settings(&dir.0, &old).unwrap();
        let new = Settings {
            allow_non_funkot: false,
            arrivals_baseline_done: true,
            labeling_mode: true,
            ..Default::default()
        };
        let dir_path = dir.0.clone();
        let old_r = old.clone();
        let new_r = new.clone();
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let b2 = barrier.clone();
        let reader = std::thread::spawn(move || {
            b2.wait();
            let mut saw_old = false;
            let mut saw_new = false;
            for _ in 0..200 {
                let s = load_settings(&dir_path);
                if s == old_r {
                    saw_old = true;
                } else if s == new_r {
                    saw_new = true;
                } else {
                    panic!("corrupt/default mid-write: {s:?}");
                }
            }
            (saw_old, saw_new)
        });
        barrier.wait();
        save_settings(&dir.0, &new).unwrap();
        let (_saw_old, _saw_new) = reader.join().unwrap();
        assert_eq!(load_settings(&dir.0), new);
    }

    #[test]
    fn new_path_insert_leaves_first_seen_none_for_refresh_stamp() {
        let dir = TempDir::new("resolve-new-path-none");
        let path = dir.0.join("track.wav");
        fs::write(&path, vec![1u8; 64]).unwrap();
        let mut index = HashIndex::new();
        resolve_content_hash(&path, &mut index).unwrap();
        let key = path.to_string_lossy().into_owned();
        assert!(index[&key].first_seen.is_none());
    }

    fn entry(hash: &str, first_seen: Option<&str>) -> HashIndexEntry {
        HashIndexEntry {
            metadata_version: 0,
            embedded_metadata: None,
            metadata_error: None,
            mtime_ms: 0,
            len: 0,
            hash: hash.into(),
            tags_cached: false,
            title: None,
            artist: None,
            first_seen: first_seen.map(str::to_string),
            added_order: None,
        }
    }

    #[test]
    fn extract_new_arrivals_empty_when_baseline_not_done_or_not_loaded() {
        let mut index = HashIndex::new();
        index.insert("/a".into(), entry("h1", Some("2026-01-01T00:00:00Z")));
        let history = History::new();
        assert!(
            extract_new_arrivals(&index, &history, HashIndexProvenance::Loaded, false).is_empty()
        );
        assert!(
            extract_new_arrivals(&index, &history, HashIndexProvenance::Missing, true).is_empty()
        );
        assert!(
            extract_new_arrivals(&index, &history, HashIndexProvenance::Corrupt, true).is_empty()
        );
    }

    #[test]
    fn extract_new_arrivals_orders_by_first_seen_then_path() {
        let mut index = HashIndex::new();
        index.insert("/z".into(), entry("hz", Some("2026-01-01T00:00:00Z")));
        index.insert("/a".into(), entry("ha", Some("2026-01-01T00:00:00Z")));
        index.insert("/m".into(), entry("hm", Some("2026-01-02T00:00:00Z")));
        index.insert("/old".into(), entry("ho", None));
        let history = History::new();
        let got = extract_new_arrivals(&index, &history, HashIndexProvenance::Loaded, true);
        assert_eq!(
            got.iter().map(|a| a.path.as_str()).collect::<Vec<_>>(),
            vec!["/a", "/z", "/m"]
        );
    }

    #[test]
    fn extract_new_arrivals_excludes_history_hash_for_both_paths() {
        let mut index = HashIndex::new();
        index.insert("/a".into(), entry("same", Some("2026-01-01T00:00:00Z")));
        index.insert("/b".into(), entry("same", Some("2026-01-02T00:00:00Z")));
        index.insert("/c".into(), entry("other", Some("2026-01-03T00:00:00Z")));
        let mut history = History::new();
        history.insert(
            "same".into(),
            PlayRecord {
                count: 1,
                last_played_ms: 1,
            },
        );
        let got = extract_new_arrivals(&index, &history, HashIndexProvenance::Loaded, true);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].path, "/c");
    }

    #[test]
    fn fold_played_arrivals_clears_only_history_hashes() {
        let mut index = HashIndex::new();
        index.insert("/a".into(), entry("ha", Some("2026-01-01T00:00:00Z")));
        index.insert("/b".into(), entry("hb", Some("2026-01-02T00:00:00Z")));
        index.insert("/c".into(), entry("hc", None));
        let mut history = History::new();
        history.insert(
            "ha".into(),
            PlayRecord {
                count: 1,
                last_played_ms: 1,
            },
        );
        assert!(fold_played_arrivals(&mut index, &history));
        assert!(index["/a"].first_seen.is_none());
        assert_eq!(
            index["/b"].first_seen.as_deref(),
            Some("2026-01-02T00:00:00Z")
        );
        assert!(index["/c"].first_seen.is_none());
        assert!(!fold_played_arrivals(&mut index, &history));
    }

    #[test]
    fn fold_played_arrival_for_hash_clears_only_matching_hash() {
        let mut index = HashIndex::new();
        index.insert("/a".into(), entry("ha", Some("2026-01-01T00:00:00Z")));
        index.insert("/b".into(), entry("hb", Some("2026-01-02T00:00:00Z")));

        assert!(fold_played_arrival_for_hash(&mut index, "ha"));
        assert!(index["/a"].first_seen.is_none());
        assert_eq!(
            index["/b"].first_seen.as_deref(),
            Some("2026-01-02T00:00:00Z")
        );
        assert!(!fold_played_arrival_for_hash(&mut index, "ha"));
    }

    #[test]
    fn remove_play_log_entry_removes_only_matching_timestamp() {
        let dir = TempDir::new("play-log-remove-entry");
        append_play_log(&dir.0, &play(100, "a", None)).unwrap();
        append_play_log(&dir.0, &play(200, "b", None)).unwrap();
        append_play_log(&dir.0, &play(300, "a", None)).unwrap();

        assert!(remove_play_log_entry(&dir.0, 200).unwrap());
        let entries = load_play_log(&dir.0);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].at_ms, 100);
        assert_eq!(entries[1].at_ms, 300);

        assert!(!remove_play_log_entry(&dir.0, 999).unwrap());
    }

    #[test]
    fn remove_play_log_entry_rejects_duplicate_timestamp_for_different_tracks_without_rewrite() {
        let dir = TempDir::new("play-log-remove-duplicate-different-tracks");
        append_play_log(&dir.0, &play(200, "a", None)).unwrap();
        append_play_log(&dir.0, &play(200, "b", None)).unwrap();
        let path = dir.0.join(PLAY_LOG_FILE);
        let before = fs::read(&path).unwrap();

        let error = remove_play_log_entry(&dir.0, 200).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(fs::read(path).unwrap(), before);
    }

    #[test]
    fn remove_play_log_entry_rejects_identical_duplicate_timestamp_without_rewrite() {
        let dir = TempDir::new("play-log-remove-identical-duplicate");
        let entry = play(200, "a", None);
        append_play_log(&dir.0, &entry).unwrap();
        append_play_log(&dir.0, &entry).unwrap();
        let path = dir.0.join(PLAY_LOG_FILE);
        let before = fs::read(&path).unwrap();

        let error = remove_play_log_entry(&dir.0, 200).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(fs::read(path).unwrap(), before);
    }
}

#[cfg(test)]
mod metadata_migration_tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn current_cached_release_metadata_resolves_without_reading_source() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("synthetic.wav");
        fs::write(
            &path,
            b"cached release metadata must not reopen this source",
        )
        .unwrap();
        let mut index = HashIndex::new();
        let hash = resolve_content_hash(&path, &mut index).unwrap();
        let key = path.to_string_lossy().into_owned();
        let entry = index.get_mut(&key).unwrap();
        entry.metadata_version = METADATA_VERSION;
        entry.tags_cached = true;
        entry.title = Some("Cached title".into());
        entry.artist = Some("Cached artist".into());
        entry.first_seen = Some("2024-01-01T00:00:00Z".into());
        entry.added_order = Some(7);
        entry.embedded_metadata = Some(crate::audio_metadata::Metadata {
            year_candidates: vec![crate::audio_metadata::YearCandidate {
                raw_key: "TDRL".into(),
                raw_value: "2024".into(),
                semantic: crate::audio_metadata::YearSemantic::Release,
                rank: 0,
            }],
            ..Default::default()
        });
        let identity = (
            entry.hash.clone(),
            entry.first_seen.clone(),
            entry.added_order,
        );

        let resolved = resolve_library_file_with(
            &path,
            &mut index,
            |_| -> Result<String, String> { panic!("cached source was rehashed") },
            |_| -> Result<crate::audio_metadata::Metadata, String> {
                panic!("cached source was reprobed")
            },
        )
        .unwrap();

        assert_eq!(resolved.hash, hash);
        assert_eq!(resolved.title.as_deref(), Some("Cached title"));
        assert_eq!(
            (
                index[&key].hash.clone(),
                index[&key].first_seen.clone(),
                index[&key].added_order
            ),
            identity
        );
        let candidates = &index[&key]
            .embedded_metadata
            .as_ref()
            .unwrap()
            .year_candidates;
        assert!(matches!(
            crate::audio_metadata::resolve_year(candidates, 2026),
            crate::audio_metadata::YearResolution::Ready { year: 2024, .. }
        ));
    }

    #[test]
    fn legacy_cached_tags_probe_once_without_rehash_or_new_arrival() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("synthetic.wav");
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/metadata/tagless.wav"),
            &path,
        )
        .unwrap();
        let original = fs::read(&path).unwrap();
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        let mut index = HashIndex::new();
        let hash = resolve_content_hash(&path, &mut index).unwrap();
        let key = path.to_string_lossy().into_owned();
        let entry = index.get_mut(&key).unwrap();
        entry.tags_cached = true;
        entry.first_seen = Some("2024-01-01T00:00:00Z".into());
        entry.added_order = Some(7);
        let hashes = Cell::new(0);
        let probes = Cell::new(0);
        let hash_file = |_: &Path| {
            hashes.set(hashes.get() + 1);
            Ok(hash.clone())
        };
        let probe = |p: &Path| {
            probes.set(probes.get() + 1);
            crate::audio_metadata::probe(p)
        };
        let first = resolve_library_file_with(&path, &mut index, hash_file, probe).unwrap();
        assert_eq!(first.hash, hash);
        assert_eq!((hashes.get(), probes.get()), (0, 1));
        let entry = &index[&key];
        assert_eq!(entry.first_seen.as_deref(), Some("2024-01-01T00:00:00Z"));
        assert_eq!(entry.added_order, Some(7));
        assert_eq!(entry.metadata_version, METADATA_VERSION);
        let second = resolve_library_file_with(&path, &mut index, hash_file, probe).unwrap();
        assert_eq!(second, first);
        assert_eq!((hashes.get(), probes.get()), (0, 1));
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
    }

    #[test]
    fn probe_error_retries_next_scan_without_pretending_success() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("synthetic.wav");
        fs::write(&path, b"readable test source").unwrap();
        let mut index = HashIndex::new();
        let hash = resolve_content_hash(&path, &mut index).unwrap();
        let hash_file =
            |_: &Path| -> Result<String, String> { panic!("unchanged source was rehashed") };
        let first =
            resolve_library_file_with(&path, &mut index, hash_file, |_| Err("probe failed".into()))
                .unwrap();
        assert_eq!(first.hash, hash);
        let key = path.to_string_lossy().into_owned();
        assert!(!index[&key].tags_cached);
        assert_eq!(
            index[&key].metadata_error.as_deref(),
            Some("metadata_probe_failed")
        );
        resolve_library_file_with(&path, &mut index, hash_file, |_| Ok(Default::default()))
            .unwrap();
        assert!(index[&key].tags_cached);
        assert_eq!(index[&key].metadata_error, None);
    }

    #[test]
    fn source_change_during_probe_is_not_published_under_prior_hash() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("synthetic.wav");
        fs::write(&path, b"original bytes").unwrap();
        let mut index = HashIndex::new();
        resolve_content_hash(&path, &mut index).unwrap();
        let before = index.clone();
        let result = resolve_library_file_with(
            &path,
            &mut index,
            |_| panic!("unchanged source was rehashed"),
            |path| {
                fs::write(path, b"changed file while metadata probe was in progress").unwrap();
                Ok(Default::default())
            },
        );
        assert!(result.is_err());
        assert_eq!(index, before);
        assert!(!fingerprint_matches(&path, index.values().next().unwrap()));
    }
}

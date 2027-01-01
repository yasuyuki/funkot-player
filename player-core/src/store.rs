use crate::playback_state::PlaybackStore;
use crate::playlists::LoadState;
use crate::ports::driven::persistence::{FilePersistence, Persistence};
use crate::queue::{QueueItem, QueueOrigin};
use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io::{self, Cursor, Write};
use std::path::{Path, PathBuf};

pub const QUEUE_FILE: &str = "queue.json";
pub const LIBRARY_FILE: &str = "library.json";
pub const FLAGS_FILE: &str = "flags.json";
pub const LABELS_FILE: &str = "labels.json";
pub const DISMISSED_FILE: &str = "dismissed.json";
pub const META_FILE: &str = "meta.json";
pub const SESSION_FILE: &str = "session.json";
pub const SETTINGS_FILE: &str = "settings.json";
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FeedbackMeta {
    pub version_name: String,
    pub version_code: u32,
    pub funkot_core_git: String,
    pub device_model: String,
    pub sent_at: String,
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

pub(crate) fn load_legacy_queue_strict(
    bytes: Option<&[u8]>,
) -> Result<Option<Vec<QueueItem>>, LoadState> {
    let Some(bytes) = bytes else {
        return Ok(None);
    };
    let items: Vec<PersistedQueueItem> =
        serde_json::from_slice(bytes).map_err(|_| LoadState::Corrupt)?;
    Ok(Some(
        items
            .into_iter()
            .map(PersistedQueueItem::into_item)
            .collect(),
    ))
}

#[cfg(any(test, feature = "test-support"))]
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

pub(crate) fn load_legacy_session_strict(bytes: Option<&[u8]>) -> Result<Session, LoadState> {
    let Some(bytes) = bytes else {
        return Ok(Session::new());
    };
    serde_json::from_slice(bytes).map_err(|_| LoadState::Corrupt)
}

#[cfg(any(test, feature = "test-support"))]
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

#[cfg(any(test, feature = "test-support"))]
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

pub(crate) fn load_legacy_settings_strict(bytes: Option<&[u8]>) -> Result<Settings, LoadState> {
    let Some(bytes) = bytes else {
        return Ok(Settings::default());
    };
    serde_json::from_slice(bytes).map_err(|_| LoadState::Corrupt)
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
#[serde(deny_unknown_fields)]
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

/// Only an absent file means a new map. Retain the exact input for export
/// and for restoring a user edit if its second write fails.
pub fn read_map<T: serde::de::DeserializeOwned + Default>(
    dir: &Path,
    name: &str,
) -> io::Result<(T, Option<Vec<u8>>)> {
    let error =
        |e: io::Error| io::Error::new(e.kind(), format!("{name} (supported generation 0): {e}"));
    let Some(bytes) = FilePersistence.read_optional(dir, name).map_err(error)? else {
        return Ok((T::default(), None));
    };
    let map = serde_json::from_slice(&bytes)
        .map_err(|e| error(io::Error::new(io::ErrorKind::InvalidData, e)))?;
    Ok((map, Some(bytes)))
}

/// For views that stay usable without the store. Never save what this returns.
pub fn browse<T: Default>(result: io::Result<T>) -> T {
    result.unwrap_or_else(|error| {
        log::warn!("read-only store: {error}");
        T::default()
    })
}

pub fn try_load_overrides(dir: &Path) -> io::Result<Overrides> {
    read_map(dir, LIBRARY_FILE).map(|(map, _)| map)
}

pub fn load_overrides(dir: &Path) -> Overrides {
    browse(try_load_overrides(dir))
}

/// The host serializes edits under SAVE_LOCK. Validate even direct saves
/// (including clears), independently of any degraded browsing snapshot.
pub fn save_map_then<T: serde::Serialize + serde::de::DeserializeOwned + Default>(
    dir: &Path,
    name: &str,
    map: &T,
    finish: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let (_, original) = read_map::<T>(dir, name)?;
    let bytes = serde_json::to_vec_pretty(map)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    FilePersistence
        .save_data(dir, name, &bytes)
        .map_err(|e| io::Error::new(e.kind(), format!("{name}: {e}")))?;
    if let Err(error) = finish() {
        let restored = match original {
            Some(old) => FilePersistence.save_data(dir, name, &old),
            None => fs::remove_file(dir.join(name)),
        };
        restored.map_err(|e| io::Error::other(format!("{error}; cannot restore {name}: {e}")))?;
        return Err(error);
    }
    Ok(())
}

pub fn save_overrides_then(
    dir: &Path,
    overrides: &Overrides,
    finish: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    save_map_then(dir, LIBRARY_FILE, overrides, finish)
}

pub fn save_overrides(dir: &Path, overrides: &Overrides) -> io::Result<()> {
    save_overrides_then(dir, overrides, || Ok(()))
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

pub fn write_atomic(dest: &Path, bytes: &[u8]) -> io::Result<()> {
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

/// Source of truth for the Funkot label; [`BarOverride::funkot`] mirrors this one-way.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrackLabel {
    pub verdict: bool,
    pub labeled_at_ms: u64,
}

pub type Labels = BTreeMap<String, TrackLabel>;

pub fn try_load_labels(dir: &Path) -> io::Result<Labels> {
    read_map(dir, LABELS_FILE).map(|(map, _)| map)
}

pub fn load_labels(dir: &Path) -> Labels {
    browse(try_load_labels(dir))
}

pub fn save_labels(dir: &Path, labels: &Labels) -> io::Result<()> {
    save_map_then(dir, LABELS_FILE, labels, || Ok(()))
}

pub fn save_labels_and_overrides(
    dir: &Path,
    labels: &Labels,
    overrides: &Overrides,
) -> io::Result<()> {
    save_map_then(dir, LABELS_FILE, labels, || save_overrides(dir, overrides))
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransitionFlag {
    pub count: u32,
    pub last_flagged_ms: u64,
}

pub type Flags = BTreeMap<String, TransitionFlag>;

fn stored_zip_options() -> zip::write::SimpleFileOptions {
    zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored)
}

/// The three archive entries, in the order they are written. Labels stay private.
pub fn feedback_zip_bytes(
    library_json: &[u8],
    flags_json: &[u8],
    meta_json: &[u8],
) -> io::Result<Vec<u8>> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file(LIBRARY_FILE, stored_zip_options())
        .map_err(io::Error::other)?;
    zip.write_all(library_json)?;
    zip.start_file(FLAGS_FILE, stored_zip_options())
        .map_err(io::Error::other)?;
    zip.write_all(flags_json)?;
    zip.start_file(META_FILE, stored_zip_options())
        .map_err(io::Error::other)?;
    zip.write_all(meta_json)?;
    zip.finish()
        .map(|cursor| cursor.into_inner())
        .map_err(io::Error::other)
}

pub fn write_feedback_zip_bytes(
    library_json: &[u8],
    flags_json: &[u8],
    meta_json: &[u8],
    dest: &Path,
) -> io::Result<()> {
    write_feedback_zip_bytes_with(library_json, flags_json, meta_json, dest, |path, bytes| {
        write_atomic(path, bytes)
    })
}

pub fn write_feedback_zip_bytes_with(
    library_json: &[u8],
    flags_json: &[u8],
    meta_json: &[u8],
    dest: &Path,
    save: impl FnOnce(&Path, &[u8]) -> io::Result<()>,
) -> io::Result<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let bytes = feedback_zip_bytes(library_json, flags_json, meta_json)?;
    save(dest, &bytes)
}

/// Validate library.json, labels.json and flags.json, then write the archive.
/// Only an absent map counts as empty. A failed write leaves no file at `dest`.
pub fn write_feedback_zip(data_dir: &Path, dest: &Path, meta: &FeedbackMeta) -> io::Result<()> {
    write_feedback_zip_with(data_dir, dest, meta, |path, bytes| {
        write_atomic(path, bytes)
    })
}

pub fn write_feedback_zip_with(
    data_dir: &Path,
    dest: &Path,
    meta: &FeedbackMeta,
    save: impl FnOnce(&Path, &[u8]) -> io::Result<()>,
) -> io::Result<()> {
    // Validate the label source as well as its playback mirror. Labels
    // themselves remain private and are not an archive entry.
    try_load_labels(data_dir)?;
    let (_, library) = read_map::<Overrides>(data_dir, LIBRARY_FILE)?;
    let (_, flags) = read_map::<Flags>(data_dir, FLAGS_FILE)?;
    let meta_json = serde_json::to_vec_pretty(meta)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    write_feedback_zip_bytes_with(
        library.as_deref().unwrap_or(b"{}"),
        flags.as_deref().unwrap_or(b"{}"),
        &meta_json,
        dest,
        save,
    )
}

/// A failed save leaves the live session authoritative until the next save.
#[must_use]
#[derive(Clone, Default)]
pub struct ProgressSave {
    pub failure: Option<String>,
    pub retry_pending: bool,
}
pub fn persist_session(dir: &Path, session: &Session) -> ProgressSave {
    let failure = save_session(dir, session).err().map(|error| {
        log::warn!("save_session({}): {error}", dir.display());
        error.to_string()
    });
    ProgressSave {
        retry_pending: failure.is_some(),
        failure,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn meta() -> FeedbackMeta {
        FeedbackMeta {
            version_name: "0.1.0".into(),
            version_code: 1000,
            funkot_core_git: "abc123def456".into(),
            device_model: "test-device".into(),
            sent_at: "2026-08-05T13:37:00Z".into(),
        }
    }

    fn zip_names(path: &Path) -> Vec<String> {
        let file = fs::File::open(path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        (0..archive.len())
            .map(|i| archive.by_index(i).unwrap().name().unwrap().to_string())
            .collect()
    }

    fn zip_entry(path: &Path, name: &str) -> Vec<u8> {
        let file = fs::File::open(path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let mut entry = archive.by_name(name).unwrap();
        assert_eq!(
            entry.compression(),
            zip::CompressionMethod::Stored,
            "{name}"
        );
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf).unwrap();
        buf
    }

    #[test]
    fn feedback_zip_defaults_only_missing_files_and_rejects_invalid_sources() {
        let dir = tempfile::tempdir().unwrap();
        let library = br#"{"aaa":{"intro_bars":16,"funkot":true}}"#;
        fs::write(dir.path().join(LIBRARY_FILE), library).unwrap();
        fs::write(
            dir.path().join("playlists.json"),
            br#"{"name":"private set","path":"private/music.wav"}"#,
        )
        .unwrap();
        fs::write(
            dir.path().join(LABELS_FILE),
            br#"{"aaa":{"verdict":true,"labeled_at_ms":1}}"#,
        )
        .unwrap();

        let dest = dir.path().join("out").join("funkot-feedback.zip");
        write_feedback_zip(dir.path(), &dest, &meta()).unwrap();

        assert_eq!(zip_names(&dest), [LIBRARY_FILE, FLAGS_FILE, META_FILE]);
        assert_eq!(zip_entry(&dest, LIBRARY_FILE), library);
        assert_eq!(zip_entry(&dest, FLAGS_FILE), b"{}");
        let parsed: FeedbackMeta = serde_json::from_slice(&zip_entry(&dest, META_FILE)).unwrap();
        assert_eq!(parsed, meta());
        assert_eq!(fs::read(dir.path().join(LIBRARY_FILE)).unwrap(), library);
        assert!(!dir.path().join(FLAGS_FILE).exists());

        let original = fs::read(&dest).unwrap();
        for name in [FLAGS_FILE, LABELS_FILE, LIBRARY_FILE] {
            let path = dir.path().join(name);
            fs::write(&path, br#"{"bad":false}"#).unwrap();
            let error = write_feedback_zip(dir.path(), &dest, &meta()).unwrap_err();
            assert!(error.to_string().contains(name), "{error}");
            assert_eq!(fs::read(&path).unwrap(), br#"{"bad":false}"#);
            assert_eq!(fs::read(&dest).unwrap(), original);
            fs::remove_file(path).unwrap();
        }

        fs::write(
            dir.path().join(FLAGS_FILE),
            br#"{"a\tb":{"count":1,"last_flagged_ms":1,"extra":true}}"#,
        )
        .unwrap();
        let error = write_feedback_zip(dir.path(), &dest, &meta()).unwrap_err();
        assert!(error.to_string().contains(FLAGS_FILE), "{error}");
        assert_eq!(fs::read(&dest).unwrap(), original);
    }

    #[test]
    fn feedback_zip_write_failure_leaves_no_final_name() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("funkot-feedback.zip");
        let error = write_feedback_zip_with(dir.path(), &dest, &meta(), |_, _| {
            Err(io::Error::other("disk full"))
        })
        .unwrap_err();
        assert!(error.to_string().contains("disk full"));
        assert!(!dest.exists());
    }

    #[test]
    fn unknown_flag_fields_are_rejected() {
        let parsed: Result<Flags, _> =
            serde_json::from_str(r#"{"a":{"count":1,"last_flagged_ms":2,"extra":true}}"#);
        assert!(parsed.is_err());
        let parsed: Flags =
            serde_json::from_str(r#"{"a":{"count":1,"last_flagged_ms":2}}"#).unwrap();
        assert_eq!(parsed["a"].count, 1);
    }
}

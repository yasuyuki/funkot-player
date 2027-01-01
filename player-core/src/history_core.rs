//! Play history: heard aggregation, independent clears, log retention and display order.
use crate::library_core::arrivals::HashIndex;
use crate::ports::driven::history::{readable, with_lock, HistoryRead, HistorySave, HistoryStore};
use crate::queue::QueueOrigin;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

pub const HISTORY_FILE: &str = "history.json";
pub const PLAY_LOG_FILE: &str = "play-log.jsonl";
pub const HISTORY_LOCK: &str = "history.lock";
pub const PLAY_LOG_MAX_ENTRIES: usize = 5_000;
pub const PLAY_LOG_COMPACT_BYTES: u64 = 1_000_000;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PlayRecord {
    pub count: u32,
    pub last_played_ms: u64,
}

pub type History = BTreeMap<String, PlayRecord>;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PlayLogEntry {
    pub at_ms: u64,
    pub hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<QueueOrigin>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideOutcome {
    pub saved: bool,
    pub error: Option<String>,
}

impl SideOutcome {
    pub fn ok() -> Self {
        Self {
            saved: true,
            error: None,
        }
    }
    pub fn fail(error: impl Into<String>) -> Self {
        Self {
            saved: false,
            error: Some(error.into()),
        }
    }
    fn from_save(save: HistorySave) -> Self {
        match save {
            HistorySave::Saved => Self::ok(),
            other => Self::fail(other.error().unwrap_or_else(|| "save failed".into())),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordOutcome {
    pub log: SideOutcome,
    pub counts: SideOutcome,
}

impl RecordOutcome {
    pub fn changed(&self) -> bool {
        self.log.saved || self.counts.saved
    }
}

pub fn record_play(history: &mut History, hash: &str, now_ms: u64) {
    let entry = history.entry(hash.to_string()).or_insert(PlayRecord {
        count: 0,
        last_played_ms: 0,
    });
    entry.count = entry.count.saturating_add(1);
    entry.last_played_ms = now_ms;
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

pub fn log_has_partial_tail(bytes: &[u8]) -> bool {
    !bytes.is_empty() && bytes.last() != Some(&b'\n')
}

pub fn needs_compaction(len: u64, max_bytes: u64) -> bool {
    len > max_bytes
}

/// Keep the newest `keep` valid lines and every unreadable line among them.
/// Returns `None` when the file already fits.
fn compact_keep_bytes(bytes: &[u8], keep: usize) -> Option<Vec<u8>> {
    let mut start = bytes.len();
    let mut kept = 0;
    for line in bytes.split_inclusive(|b| *b == b'\n').rev() {
        if kept == keep {
            break;
        }
        start -= line.len();
        if serde_json::from_slice::<PlayLogEntry>(line).is_ok() {
            kept += 1;
        }
    }
    if start == 0 {
        None
    } else {
        Some(bytes[start..].to_vec())
    }
}

/// The bytes to append. `existing` needs only the last byte of the log.
pub fn append_line(existing: &[u8], entry: &PlayLogEntry) -> Result<Vec<u8>, serde_json::Error> {
    let mut line = Vec::new();
    if log_has_partial_tail(existing) {
        line.push(b'\n');
    }
    serde_json::to_writer(&mut line, entry)?;
    line.push(b'\n');
    Ok(line)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RemoveLog {
    Missing,
    Removed(Vec<u8>),
    Duplicate,
}

fn remove_log_entry(bytes: &[u8], at_ms: u64) -> RemoveLog {
    let (matching, remaining): (Vec<&[u8]>, Vec<&[u8]>) =
        bytes.split_inclusive(|b| *b == b'\n').partition(|line| {
            serde_json::from_slice::<PlayLogEntry>(line).is_ok_and(|entry| entry.at_ms == at_ms)
        });
    if matching.is_empty() {
        RemoveLog::Missing
    } else if matching.len() > 1 {
        RemoveLog::Duplicate
    } else {
        RemoveLog::Removed(remaining.concat())
    }
}

pub fn display_limit(limit: usize) -> usize {
    limit.min(PLAY_LOG_MAX_ENTRIES)
}

pub fn log_newest_first(log: &[PlayLogEntry], limit: usize) -> Vec<PlayLogEntry> {
    log.iter()
        .rev()
        .take(display_limit(limit))
        .cloned()
        .collect()
}

/// What the track list is ordered by: the latest play first, then title, then hash.
pub struct TrackOrder<'a> {
    pub last_played_ms: u64,
    pub title: &'a str,
    pub hash: &'a str,
}

pub fn compare_tracks(a: TrackOrder, b: TrackOrder) -> Ordering {
    b.last_played_ms
        .cmp(&a.last_played_ms)
        .then_with(|| a.title.cmp(b.title))
        .then_with(|| a.hash.cmp(b.hash))
}

pub fn fold_played_arrivals<M>(index: &mut HashIndex<M>, history: &History) -> bool {
    crate::library_core::arrivals::fold_played_arrivals(index, |hash| history.contains_key(hash))
}

/// Record one heard play. Playback continues when either store fails.
/// A lock conflict refuses both writes and leaves the originals unchanged.
pub fn record_heard(
    store: &impl HistoryStore,
    dir: &Path,
    hash: &str,
    at_ms: u64,
    origin: Option<QueueOrigin>,
) -> RecordOutcome {
    with_lock(store, dir, || {
        Ok(record_heard_locked(store, dir, hash, at_ms, origin))
    })
    .unwrap_or_else(|error| RecordOutcome {
        log: SideOutcome::fail(error.to_string()),
        counts: SideOutcome::fail(error.to_string()),
    })
}

fn record_heard_locked(
    store: &impl HistoryStore,
    dir: &Path,
    hash: &str,
    at_ms: u64,
    origin: Option<QueueOrigin>,
) -> RecordOutcome {
    let entry = PlayLogEntry {
        at_ms,
        hash: hash.to_string(),
        origin,
    };
    let mut log = SideOutcome::from_save(store.append_log(dir, &entry));
    if log.saved {
        if let HistoryRead::Complete(len) = store.log_len(dir) {
            if needs_compaction(len, PLAY_LOG_COMPACT_BYTES) {
                log.error = compact_locked(store, dir, PLAY_LOG_MAX_ENTRIES)
                    .err()
                    .map(|e| e.to_string());
            }
        }
    }
    let counts = match readable(store.read_history(dir)) {
        Err(error) => SideOutcome::fail(error.to_string()),
        Ok(mut history) => {
            record_play(&mut history, hash, at_ms);
            SideOutcome::from_save(store.replace_history(dir, &history))
        }
    };
    RecordOutcome { log, counts }
}

fn compact_locked(store: &impl HistoryStore, dir: &Path, keep: usize) -> io::Result<()> {
    match compact_keep_bytes(&readable(store.read_log(dir))?, keep) {
        None => Ok(()),
        Some(kept) => store.replace_log(dir, &kept).into_result(),
    }
}

/// Drop everything older than the newest `keep` readable entries.
pub fn compact_log(store: &impl HistoryStore, dir: &Path, keep: usize) -> io::Result<()> {
    with_lock(store, dir, || compact_locked(store, dir, keep))
}

pub fn clear_log(store: &impl HistoryStore, dir: &Path) -> io::Result<()> {
    with_lock(store, dir, || store.clear_log(dir).into_result())
}

/// Remove the one entry with this time. Returns whether it existed.
pub fn remove_entry(store: &impl HistoryStore, dir: &Path, at_ms: u64) -> io::Result<bool> {
    with_lock(store, dir, || {
        match remove_log_entry(&readable(store.read_log(dir))?, at_ms) {
            RemoveLog::Missing => Ok(false),
            RemoveLog::Duplicate => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("multiple {PLAY_LOG_FILE} entries have at_ms {at_ms}"),
            )),
            RemoveLog::Removed(remaining) => {
                store.replace_log(dir, &remaining).into_result()?;
                Ok(true)
            }
        }
    })
}

/// Clear every count, or only the count of `hash`. Returns whether the history was saved.
///
/// One lock covers the read, the index save and the history save, so a play of another
/// process is either read here or refused as busy. The index is saved first: when it fails,
/// the counts stay, and a played track cannot become a new arrival again.
pub fn clear_counts<M>(
    store: &impl HistoryStore,
    dir: &Path,
    hash: Option<&str>,
    load_index: impl FnOnce() -> HashIndex<M>,
    save_index: impl FnOnce(&HashIndex<M>) -> io::Result<()>,
) -> io::Result<bool> {
    let context = |what: &str, e: io::Error| io::Error::new(e.kind(), format!("{what}: {e}"));
    with_lock(store, dir, || {
        let mut kept =
            readable(store.read_history(dir)).map_err(|e| context("cannot read history", e))?;
        let cleared = match hash {
            None => std::mem::take(&mut kept),
            Some(hash) => match kept.remove_entry(hash) {
                Some(entry) => History::from([entry]),
                None => return Ok(false),
            },
        };
        let mut index = load_index();
        if fold_played_arrivals(&mut index, &cleared) {
            save_index(&index).map_err(|e| context("cannot save hash-index", e))?;
        }
        store
            .replace_history(dir, &kept)
            .into_result()
            .map_err(|e| context("cannot persist history", e))?;
        Ok(true)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::driven::history::FileHistoryStore;
    use std::fs;

    fn play(at_ms: u64, hash: &str) -> PlayLogEntry {
        PlayLogEntry {
            at_ms,
            hash: hash.into(),
            origin: None,
        }
    }

    #[test]
    fn record_play_saturates_and_replaces_the_timestamp() {
        let mut history = History::new();
        record_play(&mut history, "h", 1);
        record_play(&mut history, "h", 2);
        assert_eq!(history["h"].count, 2);
        assert_eq!(history["h"].last_played_ms, 2);
        history.get_mut("h").unwrap().count = u32::MAX;
        record_play(&mut history, "h", 3);
        assert_eq!(history["h"].count, u32::MAX);
        assert_eq!(history["h"].last_played_ms, 3);
    }

    #[test]
    fn compact_keeps_raw_unreadable_lines_among_the_newest() {
        let bytes = b"broken 1\n{\"at_ms\":1,\"hash\":\"a\"}\nbroken\n{\"at_ms\":2,\"hash\":\"a\"}\nbroken 2\n";
        let kept = compact_keep_bytes(bytes, 1).unwrap();
        assert_eq!(kept, b"{\"at_ms\":2,\"hash\":\"a\"}\nbroken 2\n");
        assert!(compact_keep_bytes(b"broken 1\nbroken 2\n", 1).is_none());
    }

    #[test]
    fn append_completes_a_truncated_tail() {
        let line = append_line(b"{\"at_ms\":1,\"ha", &play(2, "b")).unwrap();
        assert_eq!(line[0], b'\n');
        let line = append_line(b"{\"at_ms\":1,\"hash\":\"a\"}\n", &play(2, "b")).unwrap();
        assert_eq!(line[0], b'{');
    }

    #[test]
    fn duplicate_timestamp_refuses_removal() {
        let bytes = b"{\"at_ms\":2,\"hash\":\"a\"}\n{\"at_ms\":2,\"hash\":\"b\"}\n";
        assert_eq!(remove_log_entry(bytes, 2), RemoveLog::Duplicate);
        assert_eq!(
            remove_log_entry(b"{\"at_ms\":1,\"hash\":\"a\"}\n", 1),
            RemoveLog::Removed(Vec::new())
        );
    }

    #[test]
    fn display_order_reverses_the_log_and_sorts_tracks() {
        let log = vec![play(1, "a"), play(2, "b"), play(3, "a")];
        assert_eq!(
            log_newest_first(&log, 2)
                .iter()
                .map(|e| e.at_ms)
                .collect::<Vec<_>>(),
            vec![3, 2]
        );
        let mut tracks = [
            (5, "B", "h-b"),
            (5, "A", "h-z"),
            (5, "A", "h-a"),
            (9, "C", "h-c"),
        ];
        let order = |t: &(u64, &'static str, &'static str)| TrackOrder {
            last_played_ms: t.0,
            title: t.1,
            hash: t.2,
        };
        tracks.sort_by(|a, b| compare_tracks(order(a), order(b)));
        assert_eq!(
            tracks.iter().map(|t| t.2).collect::<Vec<_>>(),
            vec!["h-c", "h-a", "h-z", "h-b"]
        );
        assert_eq!(display_limit(9_000), PLAY_LOG_MAX_ENTRIES);
    }

    #[test]
    fn one_sided_history_failure_keeps_the_log_and_reports_both() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(HISTORY_FILE), b"{broken").unwrap();
        let outcome = record_heard(&FileHistoryStore, dir.path(), "h", 10, None);
        assert!(outcome.log.saved);
        assert!(!outcome.counts.saved);
        assert!(outcome.changed());
        assert_eq!(
            parse_play_log(&fs::read(dir.path().join(PLAY_LOG_FILE)).unwrap()).len(),
            1
        );
        assert_eq!(fs::read(dir.path().join(HISTORY_FILE)).unwrap(), b"{broken");
    }

    #[test]
    fn a_held_lock_refuses_the_write_and_keeps_originals() {
        let dir = tempfile::tempdir().unwrap();
        let store = FileHistoryStore;
        let held = store.acquire_lock(dir.path()).unwrap();
        fs::write(
            dir.path().join(PLAY_LOG_FILE),
            b"{\"at_ms\":1,\"hash\":\"a\"}\n",
        )
        .unwrap();
        let outcome = record_heard(&store, dir.path(), "h", 10, None);
        assert!(!outcome.log.saved);
        assert!(!outcome.counts.saved);
        assert_eq!(
            fs::read(dir.path().join(PLAY_LOG_FILE)).unwrap(),
            b"{\"at_ms\":1,\"hash\":\"a\"}\n"
        );
        drop(held);
    }

    const PLAYED: &str = "{\"at_ms\":1,\"hash\":\"a\"}\n";

    /// Track `a` was played once and is still marked as a new arrival.
    fn played_arrival(dir: &Path) -> HashIndex<()> {
        let outcome = record_heard(&FileHistoryStore, dir, "a", 1, None);
        assert!(outcome.log.saved && outcome.counts.saved);
        let entry = |hash: &str| crate::library_core::arrivals::HashIndexEntry {
            hash: hash.into(),
            first_seen: Some("2026-01-01T00:00:00Z".into()),
            ..Default::default()
        };
        HashIndex::from([("/a".into(), entry("a")), ("/b".into(), entry("b"))])
    }

    #[test]
    fn a_play_of_another_process_cannot_slip_into_a_clear() {
        for hash in [None, Some("a")] {
            let dir = tempfile::tempdir().unwrap();
            let index = played_arrival(dir.path());
            let compete = |at_ms| {
                // A second handle conflicts with the lock as a second process does.
                let refused = record_heard(&FileHistoryStore, dir.path(), "b", at_ms, None);
                assert!(!refused.changed());
                assert_eq!(refused.counts.error.as_deref(), Some("busy"));
            };
            let mut saved = None;
            let cleared = clear_counts(
                &FileHistoryStore,
                dir.path(),
                hash,
                || {
                    compete(2);
                    index
                },
                |index| {
                    compete(3);
                    saved = Some(index.clone());
                    Ok(())
                },
            );
            assert!(cleared.unwrap());
            let saved = saved.unwrap();
            assert!(saved["/a"].first_seen.is_none());
            assert!(saved["/b"].first_seen.is_some());
            let history = || readable(FileHistoryStore.read_history(dir.path())).unwrap();
            assert!(history().is_empty());
            assert_eq!(
                fs::read_to_string(dir.path().join(PLAY_LOG_FILE)).unwrap(),
                PLAYED
            );
            // The same play counts once the clear has released the lock.
            assert!(
                record_heard(&FileHistoryStore, dir.path(), "b", 4, None)
                    .counts
                    .saved
            );
            assert_eq!(history()["b"].count, 1);
        }
    }

    #[test]
    fn a_held_lock_refuses_every_change() {
        let dir = tempfile::tempdir().unwrap();
        let store = FileHistoryStore;
        played_arrival(dir.path());
        let files = || [HISTORY_FILE, PLAY_LOG_FILE].map(|f| fs::read(dir.path().join(f)).unwrap());
        let before = files();
        let held = store.acquire_lock(dir.path()).unwrap();
        let clear = |hash| {
            clear_counts::<()>(
                &store,
                dir.path(),
                hash,
                || panic!("the index was read without the lock"),
                |_| panic!("the index was saved without the lock"),
            )
            .map(drop)
        };
        for result in [
            clear(None),
            clear(Some("a")),
            clear_log(&store, dir.path()),
            compact_log(&store, dir.path(), 0),
            remove_entry(&store, dir.path(), 1).map(drop),
        ] {
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::WouldBlock);
        }
        assert_eq!(files(), before);
        drop(held);
        assert!(remove_entry(&store, dir.path(), 1).unwrap());
    }

    #[test]
    fn a_failed_index_save_keeps_the_counts() {
        let dir = tempfile::tempdir().unwrap();
        let index = played_arrival(dir.path());
        let before = fs::read(dir.path().join(HISTORY_FILE)).unwrap();
        let result = clear_counts(
            &FileHistoryStore,
            dir.path(),
            None,
            || index,
            |_| Err(io::Error::other("injected")),
        );
        assert!(result.unwrap_err().to_string().contains("hash-index"));
        assert_eq!(fs::read(dir.path().join(HISTORY_FILE)).unwrap(), before);
    }

    #[test]
    fn compaction_triggers_only_past_the_size() {
        assert!(!needs_compaction(10, 10));
        assert!(needs_compaction(11, 10));
    }
}

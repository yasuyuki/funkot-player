//! Heard-driven play history for the TCK worker. File I/O stays off the callback.
use super::Clock;
use funkot_player_core::{
    history_core::{
        clear_counts, clear_log, compact_log, compare_tracks, log_newest_first, needs_compaction,
        parse_play_log, record_heard, remove_entry, History, PlayLogEntry, PlayRecord, TrackOrder,
        HISTORY_FILE, PLAY_LOG_COMPACT_BYTES, PLAY_LOG_FILE, PLAY_LOG_MAX_ENTRIES,
    },
    library_core::arrivals::{HashIndex, HashIndexEntry},
    ports::driven::history::{readable, FileHistoryStore, HistoryRead, HistorySave, HistoryStore},
    ports::driven::time::Time,
    wire::{HistoryAction, HistoryCommand, HistoryFault},
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};

const INDEX_FILE: &str = "hash-index.json";

#[derive(Default)]
pub struct Fixture {
    pub revision: u64,
    faults: BTreeMap<&'static str, bool>,
    last_log: Option<String>,
    last_counts: Option<String>,
    holder: Option<Child>,
}

fn load_index(dir: &Path) -> HashIndex<()> {
    fs::read(dir.join(INDEX_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save_index(dir: &Path, index: &HashIndex<()>) -> io::Result<()> {
    fs::write(dir.join(INDEX_FILE), serde_json::to_vec(index)?)
}

fn track_order<'a>((hash, record): &(&'a String, &PlayRecord)) -> TrackOrder<'a> {
    TrackOrder {
        last_played_ms: record.last_played_ms,
        title: hash,
        hash,
    }
}

impl Fixture {
    pub fn record_heard(&mut self, dir: &Path, clock: &Clock, path: &Path) {
        let hash = path.to_string_lossy();
        let store = FaultStore {
            faults: &self.faults,
        };
        let outcome = record_heard(&store, dir, &hash, clock.wall_ms(), None);
        self.revision += u64::from(outcome.changed());
        self.last_log = outcome.log.error;
        self.last_counts = outcome.counts.error;
    }

    pub fn step(
        &mut self,
        command: HistoryCommand,
        dir: &Path,
        clock: &Clock,
    ) -> Result<&'static str, String> {
        let HistoryCommand {
            action,
            hash,
            at_ms,
            port,
            enabled,
            bytes,
        } = command;
        // The application's own locked operations, over a store that can inject a failure.
        let store = FaultStore {
            faults: &self.faults,
        };
        let changed = match action {
            HistoryAction::ClearLog => clear_log(&store, dir).map(|()| true),
            HistoryAction::Compact => compact_log(&store, dir, PLAY_LOG_MAX_ENTRIES).map(|()| true),
            HistoryAction::Remove => {
                remove_entry(&store, dir, at_ms.ok_or("missing at_ms")?).map(|_| true)
            }
            HistoryAction::ClearCounts | HistoryAction::ClearTrack => {
                let hash = match action {
                    HistoryAction::ClearTrack => Some(hash.as_deref().ok_or("missing hash")?),
                    _ => None,
                };
                clear_counts(
                    &store,
                    dir,
                    hash,
                    || load_index(dir),
                    |index| save_index(dir, index),
                )
            }
            HistoryAction::Observe => return Ok("snapshot"),
            HistoryAction::Fault => {
                let port = port.ok_or("missing port")?;
                let enabled = enabled.unwrap_or(true);
                self.faults.insert(fault_name(port), enabled);
                if port == HistoryFault::Lock {
                    if enabled {
                        self.hold_lock(dir)?;
                    } else {
                        self.release_lock();
                    }
                }
                Ok(false)
            }
            HistoryAction::SeedLog => {
                fs::write(dir.join(PLAY_LOG_FILE), bytes.unwrap_or_default()).map(|()| false)
            }
            HistoryAction::SeedHistory => {
                fs::write(dir.join(HISTORY_FILE), bytes.unwrap_or_default()).map(|()| false)
            }
            HistoryAction::MarkArrival => {
                let hash = hash.ok_or("missing hash")?;
                let mut index = load_index(dir);
                index.insert(
                    format!("/{hash}"),
                    HashIndexEntry {
                        hash,
                        first_seen: Some("2026-01-01T00:00:00Z".into()),
                        ..Default::default()
                    },
                );
                save_index(dir, &index).map(|()| false)
            }
            HistoryAction::Saturate => {
                let record = PlayRecord {
                    count: u32::MAX,
                    last_played_ms: clock.wall_ms(),
                };
                readable(FileHistoryStore.read_history(dir)).and_then(|mut history| {
                    history.insert(hash.unwrap_or_else(|| "sat".into()), record);
                    FileHistoryStore
                        .replace_history(dir, &history)
                        .into_result()
                        .map(|()| true)
                })
            }
            HistoryAction::Contend => {
                let held = self.holder.is_some();
                self.hold_lock(dir)?;
                let outcome =
                    record_heard(&FileHistoryStore, dir, "contend", clock.wall_ms(), None);
                if !held {
                    self.release_lock();
                }
                // An accepted play changes the log, which the caller compares.
                if outcome.changed() {
                    Ok(true)
                } else {
                    return Err(outcome.log.error.unwrap_or_default());
                }
            }
        };
        self.revision += u64::from(changed.map_err(|e: io::Error| e.to_string())?);
        Ok("accepted")
    }

    fn hold_lock(&mut self, dir: &Path) -> Result<(), String> {
        if self.holder.is_some() {
            return Ok(());
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let ready = dir.join("history.lock.held");
        let _ = fs::remove_file(&ready);
        let child = Command::new(exe)
            .arg("--hold-history-lock")
            .arg(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        self.holder = Some(child);
        for _ in 0..1000 {
            if ready.exists() {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self.release_lock();
        Err("the lock holder did not start".into())
    }

    fn release_lock(&mut self) {
        if let Some(mut child) = self.holder.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    pub fn snapshot(&self, dir: &Path) -> Value {
        let log_read = FileHistoryStore.read_log(dir);
        let partial = matches!(log_read, HistoryRead::Partial(_));
        let (log_ok, log) = match readable(log_read) {
            Ok(bytes) => (true, parse_play_log(&bytes)),
            Err(_) => (false, Vec::new()),
        };
        let (counts_ok, history) = match readable(FileHistoryStore.read_history(dir)) {
            Ok(history) => (true, history),
            Err(_) => (false, History::new()),
        };
        let shown = log_newest_first(&log, PLAY_LOG_MAX_ENTRIES);
        let mut played: Vec<_> = history.iter().collect();
        played.sort_by(|a, b| compare_tracks(track_order(a), track_order(b)));
        let tracks: Vec<_> = played
            .iter()
            .map(|(hash, record)| {
                json!({
                    "hash": hash,
                    "count": record.count,
                    "last_played_ms": record.last_played_ms,
                    "title": hash,
                })
            })
            .collect();
        let arrivals: Vec<_> = load_index(dir)
            .into_iter()
            .filter(|(_, entry)| entry.first_seen.is_some() && !history.contains_key(&entry.hash))
            .map(|(path, _)| path)
            .collect();
        let originals = json!({
            "log": fs::read(dir.join(PLAY_LOG_FILE)).ok(),
            "history": fs::read(dir.join(HISTORY_FILE)).ok(),
        });
        json!({
            "revision": self.revision,
            "log_ok": log_ok,
            "counts_ok": counts_ok,
            "partial": partial,
            "log_error": self.last_log,
            "counts_error": self.last_counts,
            "log": shown.iter().map(|e| json!({"at_ms": e.at_ms, "hash": e.hash})).collect::<Vec<_>>(),
            "log_total": log.len(),
            "tracks": tracks,
            "arrivals": arrivals,
            "needs_compaction": matches!(FileHistoryStore.log_len(dir), HistoryRead::Complete(len) if needs_compaction(len, PLAY_LOG_COMPACT_BYTES)),
            "originals": originals,
        })
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.release_lock();
    }
}

struct FaultStore<'a> {
    faults: &'a BTreeMap<&'static str, bool>,
}

impl HistoryStore for FaultStore<'_> {
    fn acquire_lock(&self, dir: &Path) -> std::io::Result<std::fs::File> {
        FileHistoryStore.acquire_lock(dir)
    }
    fn read_history(&self, dir: &Path) -> HistoryRead<History> {
        if self.faults.get("history_read").copied().unwrap_or(false) {
            HistoryRead::Unreadable {
                reason: "injected history read failure".into(),
            }
        } else {
            FileHistoryStore.read_history(dir)
        }
    }
    fn read_log(&self, dir: &Path) -> HistoryRead<Vec<u8>> {
        if self.faults.get("log_read").copied().unwrap_or(false) {
            HistoryRead::Unreadable {
                reason: "injected log read failure".into(),
            }
        } else {
            FileHistoryStore.read_log(dir)
        }
    }
    fn append_log(&self, dir: &Path, entry: &PlayLogEntry) -> HistorySave {
        if self.faults.get("log_append").copied().unwrap_or(false) {
            HistorySave::Failed {
                reason: "injected log append failure".into(),
            }
        } else {
            FileHistoryStore.append_log(dir, entry)
        }
    }
    fn replace_log(&self, dir: &Path, bytes: &[u8]) -> HistorySave {
        FileHistoryStore.replace_log(dir, bytes)
    }
    fn replace_history(&self, dir: &Path, history: &History) -> HistorySave {
        if self.faults.get("history_save").copied().unwrap_or(false) {
            HistorySave::Failed {
                reason: "injected history save failure".into(),
            }
        } else {
            FileHistoryStore.replace_history(dir, history)
        }
    }
    fn clear_log(&self, dir: &Path) -> HistorySave {
        FileHistoryStore.clear_log(dir)
    }
    fn log_len(&self, dir: &Path) -> HistoryRead<u64> {
        FileHistoryStore.log_len(dir)
    }
}

fn fault_name(port: HistoryFault) -> &'static str {
    match port {
        HistoryFault::LogAppend => "log_append",
        HistoryFault::HistorySave => "history_save",
        HistoryFault::LogRead => "log_read",
        HistoryFault::HistoryRead => "history_read",
        HistoryFault::Lock => "lock",
    }
}

pub fn hold_history_lock(dir: PathBuf) {
    let _lock = FileHistoryStore.acquire_lock(&dir).expect("history lock");
    let _ = fs::write(dir.join("history.lock.held"), b"1");
    let mut stdin = std::io::stdin();
    let mut buf = [0; 1];
    let _ = std::io::Read::read(&mut stdin, &mut buf);
    let _ = fs::remove_file(dir.join("history.lock.held"));
}

//! History persistence distinguishes append from replace and reports every read and save.
use crate::history_core::{
    append_line, log_has_partial_tail, History, PlayLogEntry, HISTORY_FILE, HISTORY_LOCK,
    PLAY_LOG_FILE,
};
use crate::store::{read_map, save_map_then, write_atomic};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

#[derive(Debug)]
pub enum HistoryRead<T> {
    Missing,
    Complete(T),
    /// The last line lacks its newline.
    Partial(T),
    Unreadable {
        reason: String,
    },
}

#[derive(Debug)]
pub enum HistorySave {
    Saved,
    Failed { reason: String },
    Busy,
}

impl HistorySave {
    pub fn error(&self) -> Option<String> {
        match self {
            Self::Saved => None,
            Self::Failed { reason } => Some(reason.clone()),
            Self::Busy => Some("busy".into()),
        }
    }
    pub fn into_result(self) -> io::Result<()> {
        match self {
            Self::Saved => Ok(()),
            Self::Failed { reason } => Err(io::Error::other(reason)),
            Self::Busy => Err(busy()),
        }
    }
}

pub trait HistoryStore: Send + Sync {
    fn acquire_lock(&self, dir: &Path) -> io::Result<File>;
    fn read_history(&self, dir: &Path) -> HistoryRead<History>;
    /// The bytes as they are. `parse_play_log` turns them into entries.
    fn read_log(&self, dir: &Path) -> HistoryRead<Vec<u8>>;
    fn append_log(&self, dir: &Path, entry: &PlayLogEntry) -> HistorySave;
    fn replace_log(&self, dir: &Path, bytes: &[u8]) -> HistorySave;
    fn replace_history(&self, dir: &Path, history: &History) -> HistorySave;
    fn clear_log(&self, dir: &Path) -> HistorySave;
    fn log_len(&self, dir: &Path) -> HistoryRead<u64>;
}

pub struct FileHistoryStore;

impl HistoryStore for FileHistoryStore {
    fn acquire_lock(&self, dir: &Path) -> io::Result<File> {
        fs::create_dir_all(dir)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join(HISTORY_LOCK))?;
        #[cfg(target_os = "android")]
        {
            // SAFETY: `file` owns an open descriptor for the whole call; flock takes no pointers.
            let result = unsafe {
                libc::flock(
                    std::os::fd::AsRawFd::as_raw_fd(&file),
                    libc::LOCK_EX | libc::LOCK_NB,
                )
            };
            if result != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        #[cfg(not(target_os = "android"))]
        file.try_lock()?;
        Ok(file)
    }

    fn read_history(&self, dir: &Path) -> HistoryRead<History> {
        match read_map::<History>(dir, HISTORY_FILE) {
            Ok((_, None)) => HistoryRead::Missing,
            Ok((map, Some(_))) => HistoryRead::Complete(map),
            Err(e) if e.kind() == io::ErrorKind::NotFound => HistoryRead::Missing,
            Err(e) => HistoryRead::Unreadable {
                reason: e.to_string(),
            },
        }
    }

    fn read_log(&self, dir: &Path) -> HistoryRead<Vec<u8>> {
        match fs::read(dir.join(PLAY_LOG_FILE)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => HistoryRead::Missing,
            Err(e) => HistoryRead::Unreadable {
                reason: e.to_string(),
            },
            Ok(bytes) if log_has_partial_tail(&bytes) => HistoryRead::Partial(bytes),
            Ok(bytes) => HistoryRead::Complete(bytes),
        }
    }

    fn append_log(&self, dir: &Path, entry: &PlayLogEntry) -> HistorySave {
        save_result((|| {
            fs::create_dir_all(dir)?;
            let mut file = OpenOptions::new()
                .create(true)
                .read(true)
                .append(true)
                .open(dir.join(PLAY_LOG_FILE))?;
            // The last byte tells whether an interrupted append left a partial line.
            let mut last = Vec::new();
            if file.seek(SeekFrom::End(0))? > 0 {
                file.seek(SeekFrom::End(-1))?;
                file.read_to_end(&mut last)?;
            }
            let line = append_line(&last, entry)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            file.write_all(&line)
        })())
    }

    fn replace_log(&self, dir: &Path, bytes: &[u8]) -> HistorySave {
        save_result(write_atomic(&dir.join(PLAY_LOG_FILE), bytes))
    }

    fn replace_history(&self, dir: &Path, history: &History) -> HistorySave {
        save_result(save_map_then(dir, HISTORY_FILE, history, || Ok(())))
    }

    fn clear_log(&self, dir: &Path) -> HistorySave {
        save_result(match fs::remove_file(dir.join(PLAY_LOG_FILE)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        })
    }

    fn log_len(&self, dir: &Path) -> HistoryRead<u64> {
        match fs::metadata(dir.join(PLAY_LOG_FILE)) {
            Ok(meta) => HistoryRead::Complete(meta.len()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => HistoryRead::Missing,
            Err(e) => HistoryRead::Unreadable {
                reason: e.to_string(),
            },
        }
    }
}

fn save_result(result: io::Result<()>) -> HistorySave {
    match result {
        Ok(()) => HistorySave::Saved,
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => HistorySave::Busy,
        Err(e) => HistorySave::Failed {
            reason: e.to_string(),
        },
    }
}

/// A missing store is empty. An unreadable one is an error, so that nothing replaces it.
pub fn readable<T: Default>(read: HistoryRead<T>) -> io::Result<T> {
    match read {
        HistoryRead::Missing => Ok(T::default()),
        HistoryRead::Complete(value) | HistoryRead::Partial(value) => Ok(value),
        HistoryRead::Unreadable { reason } => {
            Err(io::Error::new(io::ErrorKind::InvalidData, reason))
        }
    }
}

fn busy() -> io::Error {
    io::Error::new(io::ErrorKind::WouldBlock, "busy")
}

/// Run `body` while this process owns the history files. Another owner gives `WouldBlock`.
pub fn with_lock<T>(
    store: &impl HistoryStore,
    dir: &Path,
    body: impl FnOnce() -> io::Result<T>,
) -> io::Result<T> {
    let _lock = store.acquire_lock(dir).map_err(|e| {
        if e.kind() == io::ErrorKind::WouldBlock {
            busy()
        } else {
            e
        }
    })?;
    body()
}

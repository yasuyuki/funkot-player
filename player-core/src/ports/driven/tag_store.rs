//! The file that keeps manual tags. One [`TagPersistence::update`] covers the whole save: the
//! exclusive section, the fresh read, the decision of the core, the schema 1 backup and the
//! atomic replacement. The core never sees a state between those steps.
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "track-tags.json";
pub const LOCK_NAME: &str = "track-tags.lock";
/// The v1 bytes are kept here when the first v2 save replaces them.
pub const V1_BACKUP_NAME: &str = "track-tags.v1.json";

pub struct TagSave {
    pub bytes: Vec<u8>,
    /// The schema 1 file that `bytes` replaces. It must be kept before the replacement.
    pub v1_original: Option<Vec<u8>>,
}

pub struct FileTagPersistence;
impl TagPersistence for FileTagPersistence {}

/// Only `read` and `update` are called from outside. The other methods are the steps of
/// `update`, separate so that a test can make each of them fail.
pub trait TagPersistence: Send + Sync {
    /// Returns None when there is no file yet.
    fn read(&self, dir: &Path) -> io::Result<Option<Vec<u8>>> {
        match fs::read(dir.join(FILE_NAME)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Shows `decide` the current file and carries out the save that it returns, if any.
    /// Another writer gives `WouldBlock`, and `decide` is then not called. After any other
    /// error the previous file is still in place.
    fn update(
        &self,
        dir: &Path,
        decide: &mut dyn FnMut(io::Result<Option<Vec<u8>>>) -> Option<TagSave>,
    ) -> io::Result<()> {
        let _lock = self.lock(dir)?;
        let Some(save) = decide(self.read(dir)) else {
            return Ok(());
        };
        if let Some(original) = &save.v1_original {
            self.keep_v1(dir, original)?;
        }
        self.write(dir, FILE_NAME, &save.bytes)
    }

    /// The lockfile avoids `File::lock`, which Android filesystems may reject.
    fn lock(&self, dir: &Path) -> io::Result<TagLock> {
        fs::create_dir_all(dir)?;
        let path = dir.join(LOCK_NAME);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(_) => Ok(TagLock { path }),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "track tag store is busy",
            )),
            Err(e) => Err(e),
        }
    }

    /// An existing copy with other bytes is never overwritten. A failed write leaves no partial
    /// copy, which would otherwise refuse every later save.
    fn keep_v1(&self, dir: &Path, original: &[u8]) -> io::Result<()> {
        match fs::read(dir.join(V1_BACKUP_NAME)) {
            Ok(kept) if kept == original => Ok(()),
            Ok(_) => Err(io::Error::other(
                "a different v1 backup of track tags already exists",
            )),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                self.write(dir, V1_BACKUP_NAME, original)
            }
            Err(e) => Err(e),
        }
    }

    fn write(&self, dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        self.write_candidate(tmp.as_file_mut(), name, bytes)?;
        tmp.as_file().sync_all()?;
        self.replace(tmp, &dir.join(name))
    }

    fn write_candidate(&self, file: &mut File, _name: &str, bytes: &[u8]) -> io::Result<()> {
        file.write_all(bytes)
    }

    fn replace(&self, tmp: tempfile::NamedTempFile, dest: &Path) -> io::Result<()> {
        tmp.persist(dest).map(|_| ()).map_err(|error| error.error)
    }
}

/// Removes the lockfile when the exclusive section ends.
pub struct TagLock {
    path: PathBuf,
}
impl Drop for TagLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

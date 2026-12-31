//! Exclusive writer for the authoritative playback snapshot. Legacy inputs are
//! read-only. The lock spans import, conflict resolution and conditional saves.
use crate::playback_state::FILE_NAME;
#[cfg(any(test, feature = "test-support"))]
use crate::playback_state::{fail_persist_stage, park_at_crash_stage};
use crate::playlists::{LoadState, PlaylistError};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

pub const RESET_ANALYSIS: &str = "reset-analysis-on-start";
pub(crate) const LOCK_NAME: &str = "playlists.lock";

pub struct FilePersistence;
impl Persistence for FilePersistence {}

pub trait Persistence: Send + Sync {
    fn acquire_lock(&self, dir: &Path) -> io::Result<File> {
        fs::create_dir_all(dir)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join(LOCK_NAME))?;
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

    fn read_data(&self, dir: &Path, name: &str) -> io::Result<Vec<u8>> {
        fs::read(dir.join(name))
    }

    fn save_data(&self, dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
        crate::store::write_atomic(&dir.join(name), bytes)
    }

    fn read_optional(&self, dir: &Path, name: &str) -> io::Result<Option<Vec<u8>>> {
        match self.read_data(dir, name) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn load(&self, dir: &Path) -> io::Result<Option<Vec<u8>>> {
        self.read_optional(dir, FILE_NAME)
    }

    fn save_if_unchanged(
        &self,
        dir: &Path,
        expected: Option<&[u8]>,
        bytes: &[u8],
    ) -> Result<(), PlaylistError> {
        if self
            .load(dir)
            .map_err(|_| PlaylistError::StoreReadOnly {
                state: LoadState::IoError,
            })?
            .as_deref()
            != expected
        {
            return Err(PlaylistError::Stale);
        }
        self.atomic_replace(dir, bytes)
            .map_err(|error| PlaylistError::PersistFailed {
                message: error.to_string(),
            })
    }

    fn write_candidate(&self, file: &mut File, bytes: &[u8]) -> io::Result<()> {
        file.write_all(bytes)
    }
    fn replace(&self, tmp: tempfile::NamedTempFile, dest: &Path) -> io::Result<()> {
        tmp.persist(dest).map(|_| ()).map_err(|error| error.error)
    }
    fn atomic_replace(&self, dir: &Path, bytes: &[u8]) -> io::Result<()> {
        fs::create_dir_all(dir)?;
        #[cfg(any(test, feature = "test-support"))]
        park_at_crash_stage(0);
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        #[cfg(any(test, feature = "test-support"))]
        {
            fail_persist_stage(1)?;
            park_at_crash_stage(1);
        }
        self.write_candidate(tmp.as_file_mut(), bytes)?;
        #[cfg(any(test, feature = "test-support"))]
        {
            fail_persist_stage(2)?;
            park_at_crash_stage(2);
        }
        tmp.as_file().sync_all()?;
        #[cfg(any(test, feature = "test-support"))]
        {
            fail_persist_stage(3)?;
            park_at_crash_stage(3);
        }
        self.replace(tmp, &dir.join(FILE_NAME))?;
        #[cfg(any(test, feature = "test-support"))]
        park_at_crash_stage(4);
        Ok(())
    }

    fn request_analysis_reset(&self, dir: &Path) -> io::Result<()> {
        fs::write(dir.join(RESET_ANALYSIS), b"")
    }
    fn take_analysis_reset(&self, dir: &Path) -> io::Result<bool> {
        match fs::remove_file(dir.join(RESET_ANALYSIS)) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }
}

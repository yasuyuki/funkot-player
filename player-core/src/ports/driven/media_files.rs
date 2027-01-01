use std::{
    io,
    path::{Path, PathBuf},
};
pub struct Listing {
    pub files: Vec<PathBuf>,
    pub complete: bool,
}
pub trait MediaFiles {
    fn list(&self, dir: &Path) -> io::Result<Listing>;
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;
    fn is_file(&self, path: &Path) -> io::Result<bool>;

    fn exists(&self, path: &Path) -> io::Result<bool> {
        Ok(path.exists())
    }
    fn is_dir(&self, path: &Path) -> io::Result<bool> {
        Ok(path.is_dir())
    }
    fn read_dir(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        let mut entries = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            entries.push(entry?.path());
        }
        Ok(entries)
    }
    fn copy(&self, from: &Path, to: &Path) -> io::Result<u64> {
        std::fs::copy(from, to)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        std::fs::rename(from, to)
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }
    fn remove_dir_all(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_dir_all(path)
    }
}

/// Real files, used by share import and the headless TCK.
pub struct FsMediaFiles;

impl MediaFiles for FsMediaFiles {
    fn list(&self, dir: &Path) -> io::Result<Listing> {
        let files = self.read_dir(dir)?;
        Ok(Listing {
            files,
            complete: true,
        })
    }
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }
    fn is_file(&self, path: &Path) -> io::Result<bool> {
        Ok(path.is_file())
    }
}

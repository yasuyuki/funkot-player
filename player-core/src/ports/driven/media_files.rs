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
}

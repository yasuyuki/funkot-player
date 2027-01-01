//! Share import on real files in a scratch directory.
use funkot_player_core::{
    import_core::{self, ImportResult},
    ports::driven::media_files::{FsMediaFiles, MediaFiles},
    wire::{ImportCommand, ImportFault},
};
use serde_json::{json, Map, Value};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub struct Fixture {
    scratch: tempfile::TempDir,
    in_flight: bool,
    fault: Option<ImportFault>,
}

struct FaultyMedia {
    fault: Option<ImportFault>,
}

impl MediaFiles for FaultyMedia {
    fn list(
        &self,
        dir: &Path,
    ) -> io::Result<funkot_player_core::ports::driven::media_files::Listing> {
        FsMediaFiles.list(dir)
    }
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        FsMediaFiles.read(path)
    }
    fn is_file(&self, path: &Path) -> io::Result<bool> {
        FsMediaFiles.is_file(path)
    }
    fn read_dir(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        if self.fault == Some(ImportFault::ReadDir) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        FsMediaFiles.read_dir(dir)
    }
    fn copy(&self, from: &Path, to: &Path) -> io::Result<u64> {
        if self.fault == Some(ImportFault::Copy) {
            return Err(io::ErrorKind::WriteZero.into());
        }
        FsMediaFiles.copy(from, to)
    }
}

pub fn step(fixture: &mut Option<Fixture>, command: ImportCommand) -> io::Result<Value> {
    let fixture = match fixture {
        Some(fixture) => fixture,
        None => fixture.insert(Fixture::new()?),
    };
    fixture.run(command)
}

impl Fixture {
    fn new() -> io::Result<Self> {
        let scratch = tempfile::tempdir_in(std::env::current_dir()?)?;
        fs::create_dir(scratch.path().join("music"))?;
        fs::create_dir(scratch.path().join("funkot-import"))?;
        Ok(Self {
            scratch,
            in_flight: false,
            fault: None,
        })
    }
    fn music(&self) -> PathBuf {
        self.scratch.path().join("music")
    }
    fn staging(&self) -> PathBuf {
        self.scratch.path().join("funkot-import")
    }

    fn run(&mut self, command: ImportCommand) -> io::Result<Value> {
        let mut result = ImportResult::default();
        let mut error = None;
        match command {
            ImportCommand::Open {} | ImportCommand::Observe {} => {}
            ImportCommand::Crash {} => {
                self.in_flight = false;
                self.fault = None;
            }
            ImportCommand::Seed { name, text } => {
                fs::write(self.music().join(safe_name(&name)?), text)?;
            }
            ImportCommand::Stage { id, name, text } => {
                let dir = self.staging().join(safe_id(&id)?);
                fs::create_dir_all(&dir)?;
                fs::write(dir.join(staged_name(&name)?), text)?;
            }
            ImportCommand::StagePart { id, name, text } => {
                let dir = self.staging().join(format!("{}.part", safe_id(&id)?));
                fs::create_dir_all(&dir)?;
                fs::write(dir.join(staged_name(&name)?), text)?;
            }
            ImportCommand::StageLegacy { name, text } => {
                fs::write(self.staging().join(staged_name(&name)?), text)?;
            }
            ImportCommand::FinishPart { id } => {
                let from = self.staging().join(format!("{}.part", safe_id(&id)?));
                let to = self.staging().join(safe_id(&id)?);
                if from.exists() {
                    fs::rename(from, to)?;
                }
            }
            ImportCommand::InFlight { enabled } => self.in_flight = enabled,
            ImportCommand::Fault { step } => self.fault = step,
            ImportCommand::Take {} => {
                let media = FaultyMedia { fault: self.fault };
                match import_core::take_pending_import(
                    &media,
                    &self.staging(),
                    &self.music(),
                    self.in_flight,
                    0,
                    || Ok(self.in_flight),
                ) {
                    Ok(taken) => result = taken,
                    Err(message) => error = Some(message),
                }
            }
        }
        Ok(json!({
            "error": error,
            "result": result,
            "music": texts(&self.music())?,
            "staging": listing(&self.staging())?,
            "in_flight": self.in_flight,
        }))
    }
}

fn safe_id(id: &str) -> io::Result<&str> {
    if id.is_empty() || id.contains(['/', '\\', '.']) {
        Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid id"))
    } else {
        Ok(id)
    }
}

fn safe_name(name: &str) -> io::Result<&str> {
    if name.is_empty() || name.contains(['/', '\\']) || name == "." || name == ".." {
        Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid name"))
    } else {
        Ok(name)
    }
}

fn staged_name(name: &str) -> io::Result<&str> {
    let file_name = Path::new(name)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| *n != "." && *n != "..")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid name"))?;
    if file_name.contains(['/', '\\']) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid name"));
    }
    Ok(file_name)
}

fn texts(dir: &Path) -> io::Result<Map<String, Value>> {
    let mut files = Map::new();
    if !dir.exists() {
        return Ok(files);
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            files.insert(
                entry.file_name().to_string_lossy().into_owned(),
                json!(fs::read_to_string(entry.path()).unwrap_or_default()),
            );
        }
    }
    Ok(files)
}

fn listing(dir: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    if !dir.exists() {
        return Ok(names);
    }
    walk(dir, dir, &mut names)?;
    names.sort();
    Ok(names)
}

fn walk(root: &Path, dir: &Path, names: &mut Vec<String>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        names.push(rel);
        if entry.file_type()?.is_dir() {
            walk(root, &path, names)?;
        }
    }
    Ok(())
}

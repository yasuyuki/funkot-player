//! Builds a feedback archive from source maps in a scratch directory.
use funkot_player_core::{
    store::{self, FeedbackMeta},
    wire::{FeedbackCommand, FeedbackFault},
};
use serde_json::{json, Map, Value};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

const DEST: &str = "funkot-feedback.zip";
const SOURCES: [&str; 3] = [store::LIBRARY_FILE, store::FLAGS_FILE, store::LABELS_FILE];

pub struct Session {
    dir: tempfile::TempDir,
    fault: Option<FeedbackFault>,
}

impl Session {
    fn new() -> io::Result<Self> {
        Ok(Self {
            dir: tempfile::tempdir_in(std::env::current_dir()?)?,
            fault: None,
        })
    }

    fn data(&self) -> &Path {
        self.dir.path()
    }

    fn dest(&self) -> PathBuf {
        self.dir.path().join(DEST)
    }
}

fn meta() -> FeedbackMeta {
    FeedbackMeta {
        version_name: "test".into(),
        version_code: 1,
        funkot_core_git: String::new(),
        device_model: String::new(),
        sent_at: String::new(),
    }
}

fn read_sources(dir: &Path) -> io::Result<Map<String, Value>> {
    let mut files = Map::new();
    for name in SOURCES {
        match fs::read(dir.join(name)) {
            Ok(bytes) => {
                files.insert(
                    name.into(),
                    json!(String::from_utf8(bytes).map_err(io::Error::other)?),
                );
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(files)
}

fn read_archive(dest: &Path) -> io::Result<(bool, Vec<String>, Map<String, Value>)> {
    if !dest.exists() {
        return Ok((false, Vec::new(), Map::new()));
    }
    let file = fs::File::open(dest)?;
    let mut zip = zip::ZipArchive::new(file).map_err(io::Error::other)?;
    let mut entries = Vec::new();
    let mut archive = Map::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(io::Error::other)?;
        let name = entry.name().map_err(io::Error::other)?.to_string();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes)?;
        archive.insert(
            name.clone(),
            json!(String::from_utf8(bytes).map_err(io::Error::other)?),
        );
        entries.push(name);
    }
    Ok((true, entries, archive))
}

fn observe(session: &Session, error: Option<String>) -> io::Result<Value> {
    let (dest_exists, entries, archive) = read_archive(&session.dest())?;
    Ok(json!({
        "error": error,
        "dest_exists": dest_exists,
        "entries": entries,
        "archive": archive,
        "files": read_sources(session.data())?,
    }))
}

fn fail_write(dest: &Path, bytes: &[u8]) -> io::Result<()> {
    store::write_atomic_with(
        dest,
        bytes,
        |tmp, data| {
            fs::write(tmp, &data[..data.len() / 2])?;
            Err(io::ErrorKind::WriteZero.into())
        },
        |from, to| fs::rename(from, to),
        |tmp| {
            let _ = fs::remove_file(tmp);
        },
    )
}

pub fn step(session: &mut Option<Session>, command: FeedbackCommand) -> io::Result<Value> {
    if session.is_none() {
        *session = Some(Session::new()?);
    }
    let session = session.as_mut().unwrap();
    let mut error = None;
    match command {
        FeedbackCommand::Install { files } => {
            if files.keys().any(|name| !SOURCES.contains(&name.as_str())) {
                return Err(io::Error::other("unknown fixture file"));
            }
            for name in SOURCES {
                let path = session.data().join(name);
                match files.get(name) {
                    Some(text) => fs::write(path, text)?,
                    None if path.exists() => fs::remove_file(path)?,
                    None => {}
                }
            }
            if session.dest().exists() {
                fs::remove_file(session.dest())?;
            }
        }
        FeedbackCommand::Fault { step } => session.fault = step,
        FeedbackCommand::Export {} => {
            let dest = session.dest();
            if dest.exists() {
                fs::remove_file(&dest)?;
            }
            let result = if session.fault == Some(FeedbackFault::Write) {
                store::write_feedback_zip_with(session.data(), &dest, &meta(), fail_write)
            } else {
                store::write_feedback_zip(session.data(), &dest, &meta())
            };
            if let Err(e) = result {
                error = Some(e.to_string());
            }
        }
        FeedbackCommand::Observe {} => {}
    }
    observe(session, error)
}

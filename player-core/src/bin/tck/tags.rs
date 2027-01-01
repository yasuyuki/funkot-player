//! Runs the tag service on real files in a scratch directory. Each music file contains its own
//! content hash, so that a changed or written file shows.
use funkot_player_core::{
    ports::driven::tag_store::{
        FileTagPersistence, TagLock, TagPersistence, FILE_NAME, LOCK_NAME, V1_BACKUP_NAME,
    },
    tag_core::{
        store::TrackTagsStore,
        year::{Metadata, YearCandidate},
        IndexEntry, TagService, METADATA_VERSION,
    },
    wire::{TagsCommand, TagsFault, TagsMetadata, TagsTrack},
};
use serde_json::{json, Map, Value};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

type Fault = Arc<Mutex<Option<TagsFault>>>;

struct Files(Fault);
impl Files {
    fn fails(&self, step: TagsFault) -> bool {
        *self.0.lock().unwrap() == Some(step)
    }
}
impl TagPersistence for Files {
    fn read(&self, dir: &Path) -> io::Result<Option<Vec<u8>>> {
        if self.fails(TagsFault::Read) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        FileTagPersistence.read(dir)
    }
    fn write_candidate(&self, file: &mut File, name: &str, bytes: &[u8]) -> io::Result<()> {
        let step = if name == V1_BACKUP_NAME {
            TagsFault::Backup
        } else {
            TagsFault::Write
        };
        if self.fails(step) {
            file.write_all(&bytes[..bytes.len() / 2])?;
            return Err(io::ErrorKind::WriteZero.into());
        }
        file.write_all(bytes)
    }
    fn replace(&self, tmp: tempfile::NamedTempFile, dest: &Path) -> io::Result<()> {
        if self.fails(TagsFault::Replace) && dest.ends_with(FILE_NAME) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        FileTagPersistence.replace(tmp, dest)
    }
}

pub struct Fixture {
    service: TagService,
    other_process: Option<TagLock>,
    fault: Fault,
    year: u16,
    starts: u32,
    scratch: tempfile::TempDir,
}

/// Runs one command. The first one creates the fixture.
pub fn step(fixture: &mut Option<Fixture>, command: TagsCommand) -> io::Result<Value> {
    let fixture = match fixture {
        Some(fixture) => fixture,
        None => fixture.insert(Fixture::new()?),
    };
    let (error, changed, no_op) = fixture.run(command)?;
    Ok(json!({
        "error": error, "changed": changed, "no_op": no_op,
        "snapshot": fixture.service.snapshot(fixture.year),
        "files": texts(&fixture.data())?, "music": texts(&fixture.music())?,
    }))
}

impl Fixture {
    fn new() -> io::Result<Self> {
        let scratch = tempfile::tempdir_in(std::env::current_dir()?)?;
        for name in ["data", "music"] {
            fs::create_dir(scratch.path().join(name))?;
        }
        let fault = Fault::default();
        Ok(Self {
            service: start(scratch.path(), &fault, 0),
            other_process: None,
            fault,
            year: 2026,
            starts: 0,
            scratch,
        })
    }
    fn data(&self) -> PathBuf {
        self.scratch.path().join("data")
    }
    fn music(&self) -> PathBuf {
        self.scratch.path().join("music")
    }

    fn run(&mut self, command: TagsCommand) -> io::Result<(Option<&'static str>, usize, usize)> {
        match command {
            TagsCommand::Open {} => {
                self.starts += 1;
                self.service = start(self.scratch.path(), &self.fault, self.starts);
            }
            TagsCommand::Observe {} => {}
            TagsCommand::Clock { year } => self.year = year,
            TagsCommand::Publish { tracks } => {
                for track in &tracks {
                    put(
                        &self.music(),
                        &track.path,
                        track.hash.as_deref().or(Some("")),
                    )?;
                }
                let index = tracks.into_iter().map(|t| (t.path.clone(), entry(t)));
                self.service.publish(index.collect());
            }
            TagsCommand::Write { file, text } => put(&self.data(), &file, text.as_deref())?,
            TagsCommand::Replace { path, text } => put(&self.music(), &path, text.as_deref())?,
            TagsCommand::Fault { step } => {
                self.other_process = None;
                if step == Some(TagsFault::Lock) {
                    self.other_process = Some(FileTagPersistence.lock(&self.data())?);
                }
                *self.fault.lock().unwrap() = step;
            }
            TagsCommand::Edit(request) => {
                return Ok(match self.service.update(request, self.year) {
                    Ok(result) => (None, result.changed, result.no_op),
                    Err(error) => (Some(error.code), 0, 0),
                });
            }
        }
        Ok((None, 0, 0))
    }
}

fn start(scratch: &Path, fault: &Fault, number: u32) -> TagService {
    let music = scratch.join("music");
    TagService::new(
        TrackTagsStore::load_with(scratch.join("data"), Box::new(Files(Arc::clone(fault)))),
        Box::new(move |path, entry| {
            fs::read(music.join(path)).is_ok_and(|content| content == entry.hash.as_bytes())
        }),
        format!("start-{number}"),
    )
}

fn entry(track: TagsTrack) -> Option<IndexEntry> {
    let years = track.years.into_iter();
    Some(IndexEntry {
        hash: track.hash?,
        metadata_version: match track.metadata {
            TagsMetadata::Pending => METADATA_VERSION - 1,
            _ => METADATA_VERSION,
        },
        metadata_error: (track.metadata == TagsMetadata::Error).then(|| "unreadable".into()),
        embedded_metadata: Some(Metadata {
            genres: track.genres,
            year_candidates: years
                .map(|year| YearCandidate::new("YEAR".into(), year.value, year.semantic))
                .collect(),
            ..Default::default()
        }),
        ..Default::default()
    })
}

fn put(dir: &Path, name: &str, text: Option<&str>) -> io::Result<()> {
    if Path::new(name).file_name() != Some(name.as_ref()) {
        return Err(io::Error::other("not a file name"));
    }
    match text {
        Some(text) => fs::write(dir.join(name), text),
        None => match fs::remove_file(dir.join(name)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
    }
}

fn texts(dir: &Path) -> io::Result<Map<String, Value>> {
    let mut texts = Map::new();
    for file in fs::read_dir(dir)? {
        let file = file?;
        let name = file.file_name().to_string_lossy().into_owned();
        if name != LOCK_NAME {
            let text = String::from_utf8_lossy(&fs::read(file.path())?).into_owned();
            texts.insert(name, json!(text));
        }
    }
    Ok(texts)
}

//! File-backed probes. No expected values or fixture paths come from the SUT.
use funkot_player_core::{
    playback_state::{LegacyNormalChoice, PlaybackRecoveryStatus, PlaybackStore},
    playlists::{LoadState, PlaylistError},
    ports::driven::persistence::{FilePersistence, Persistence},
    queue::QueueItem,
    store,
    wire::PersistenceRequest,
};
use serde_json::{json, Value};
use std::{
    fs,
    io::{self, Write},
    path::Path,
    process::{self, Command},
    sync::Arc,
};

const SNAPSHOT: &str = "playback-state.json";
const CUT: i32 = 73;

struct Fault(String);
impl Persistence for Fault {
    fn load(&self, dir: &Path) -> io::Result<Option<Vec<u8>>> {
        if self.0 == "read_io" {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        FilePersistence.load(dir)
    }
    fn write_candidate(&self, file: &mut fs::File, bytes: &[u8]) -> io::Result<()> {
        if self.0.ends_with("_partial") {
            file.write_all(&bytes[..bytes.len() / 2])?;
            return Err(io::ErrorKind::WriteZero.into());
        }
        file.write_all(bytes)
    }
    fn replace(&self, tmp: tempfile::NamedTempFile, dest: &Path) -> io::Result<()> {
        if self.0.ends_with("_rename") || self.0 == "session" {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if self.0.ends_with("_crash_before") {
            process::exit(CUT);
        }
        FilePersistence.replace(tmp, dest)?;
        if self.0.ends_with("_crash_after") {
            process::exit(CUT);
        }
        Ok(())
    }
}

fn open(dir: &Path, scenario: &str) -> Arc<PlaybackStore> {
    PlaybackStore::open_with(dir.to_owned(), Arc::new(Fault(scenario.into())))
}

fn interrupt(dir: &Path, scenario: &str) -> bool {
    let store = open(dir, scenario);
    if scenario.starts_with("migration_") {
        store.load_state() == LoadState::IoError && !dir.join(SNAPSHOT).exists()
    } else {
        matches!(
            store.update(|s| {
                s.session.paused = false;
                Ok(())
            }),
            Err(PlaylistError::PersistFailed { .. })
        )
    }
}

// The parent owns the scratch directory. Exit from inside the actual replace
// operation, bypassing destructors, and let the parent reopen the same files.
pub fn crash_child(scenario: &str) {
    let inside_fixture = std::env::var_os("FUNKOT_TCK_WORKDIR").is_some_and(|root| {
        std::env::current_dir().is_ok_and(|dir| dir.parent() == Some(Path::new(&root)))
    });
    if inside_fixture
        && matches!(
            scenario,
            "migration_crash_before"
                | "migration_crash_after"
                | "save_crash_before"
                | "save_crash_after"
        )
    {
        interrupt(Path::new("."), scenario);
    }
    process::exit(1);
}
fn restart(dir: &Path) -> io::Result<funkot_player_core::playback_state::PlaybackState> {
    PlaybackStore::open(dir)
        .snapshot()
        .map_err(|e| io::Error::other(format!("{e:?}")))
}
fn ids(items: &[QueueItem]) -> Vec<&str> {
    items.iter().map(|i| i.entry_id.as_str()).collect()
}

pub fn exercise(req: &PersistenceRequest) -> io::Result<Value> {
    let scratch = tempfile::tempdir_in(std::env::current_dir()?)?;
    let dir = scratch.path();
    for (name, data) in &req.files {
        if !matches!(
            name.as_str(),
            SNAPSHOT
                | "queue.json"
                | "session.json"
                | "playlists.json"
                | "settings.json"
                | "playlists.lock"
                | "labels.json"
                | "library.json"
                | "flags.json"
        ) {
            return Err(io::Error::other("unknown fixture file"));
        }
        fs::write(dir.join(name), data)?;
    }
    let scenario = req.scenario.as_str();
    let mut result = match scenario {
        "migration" => {
            let first = PlaybackStore::open(dir);
            if first.snapshot().is_err() || !dir.join(SNAPSHOT).is_file() {
                return Err(io::Error::other("no migrated snapshot"));
            }
            drop(first);
            let state = restart(dir)?;
            json!({"schema":state.schema_version,"queue":ids(&state.queue),"paused":state.session.paused,
            "locale":state.settings.locale,"allow_non_funkot":state.settings.allow_non_funkot,
            "catalog_revision":state.catalog.revision,"in_flight":ids(&state.session.in_flight)})
        }
        "choose_queue" | "choose_catalog" => {
            let store = PlaybackStore::open(dir);
            let PlaybackRecoveryStatus::LegacyNormalConflict { token, .. } =
                store.recovery_status()
            else {
                return Err(io::Error::other("missing recovery token"));
            };
            let choice = if scenario == "choose_queue" {
                LegacyNormalChoice::QueueFile
            } else {
                LegacyNormalChoice::CatalogNormal
            };
            let blocked = store.update(|_| Ok(())).is_err() && !dir.join(SNAPSHOT).exists();
            let stale = matches!(
                store.resolve_legacy_normal_conflict(token + 1, choice, |_| Ok(())),
                Err(PlaylistError::Stale)
            ) && !dir.join(SNAPSHOT).exists();
            store
                .resolve_legacy_normal_conflict(token, choice, |_| Ok(()))
                .map_err(|e| io::Error::other(format!("{e:?}")))?;
            drop(store);
            json!({"blocked":blocked,"stale_refused":stale,"queue":ids(&restart(dir)?.queue)})
        }
        "malformed" | "legacy_corrupt" | "missing" | "duplicate" | "invalid" | "future" | "old"
        | "read_io" => {
            let store = open(dir, scenario);
            let refused = store.snapshot().is_err()
                && store
                    .update(|s| {
                        s.queue.clear();
                        Ok(())
                    })
                    .is_err();
            let mut report = json!(store.load_report());
            report["refused"] = json!(refused);
            report
        }
        "lock" => {
            let lock = FilePersistence.acquire_lock(dir)?;
            let second = PlaybackStore::open(dir);
            let refused = second.update(|_| Ok(())).is_err();
            let reason = second.load_state();
            drop(second);
            drop(lock);
            json!({"refused":refused,"reason":reason,"reopened":restart(dir).is_ok()})
        }
        "maps" => {
            let mut labels = store::load_labels(dir);
            labels.insert(
                "new".into(),
                store::TrackLabel {
                    verdict: true,
                    labeled_at_ms: 1,
                },
            );
            let mut library = store::load_overrides(dir);
            library.insert("new".into(), store::BarOverride::default());
            json!({"labels_refused":store::save_labels(dir,&labels).is_err(),"library_refused":store::save_overrides(dir,&library).is_err()})
        }
        "feedback" => {
            let meta = store::FeedbackMeta {
                version_name: "test".into(),
                version_code: 1,
                funkot_core_git: String::new(),
                device_model: String::new(),
                sent_at: String::new(),
            };
            let export = |data: &Path, name: &str| {
                let dest = dir.join(name);
                store::write_feedback_zip(data, &dest, &meta)
                    .is_err_and(|e| !e.to_string().is_empty())
                    && !dest.exists()
            };
            let unreadable = dir.join("unreadable");
            fs::create_dir_all(unreadable.join("library.json"))?;
            fs::write(unreadable.join("flags.json"), b"{}")?;
            json!({"corrupt_refused":export(dir,"corrupt.zip"),"unreadable_refused":export(&unreadable,"unreadable.zip")})
        }
        "session" => {
            let store = open(dir, scenario);
            let mut session = store
                .snapshot()
                .map_err(|_| io::Error::other("invalid session fixture"))?
                .session;
            session.paused = false;
            let core = funkot_player_core::control_core::ControlCore::new();
            core.record_progress_save(store::persist_session(dir, &session));
            let outcome = core.progress_save();
            json!({"failed":outcome.failure.is_some(),"retry":outcome.retry_pending})
        }
        name if name.starts_with("migration_") || name.starts_with("save_") => {
            let interrupted = if name.contains("_crash_") {
                Command::new(std::env::current_exe()?)
                    .current_dir(dir)
                    .env("FUNKOT_TCK_WORKDIR", std::env::current_dir()?)
                    .args(["--crash-at", name])
                    .stdin(process::Stdio::null())
                    .status()?
                    .code()
                    == Some(CUT)
            } else {
                interrupt(dir, name)
            };
            let state = restart(dir)?;
            json!({"interrupted":interrupted,"revision":state.revision,"queue":ids(&state.queue),"paused":state.session.paused})
        }
        _ => return Err(io::Error::other("unknown persistence scenario")),
    };
    result["originals"] = json!(req
        .files
        .iter()
        .all(|(name, data)| fs::read(dir.join(name)).is_ok_and(|bytes| bytes == data.as_bytes())));
    Ok(result)
}

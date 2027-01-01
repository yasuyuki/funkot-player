#[cfg(test)]
mod analysis_queue_tests;
mod audio_metadata;
#[cfg(any(target_os = "windows", test))]
mod current_track_http;
#[cfg(test)]
mod library_scan_tests;
#[cfg(test)]
mod manual_plan_log_tests;
mod mix_duration;
mod navigation_capture;
#[cfg(test)]
mod playlist_engine_contract_tests;
mod playlist_service;
mod store;
mod store_cache;
mod tag_service;
mod track_tags;
#[cfg(all(target_os = "windows", any(test, feature = "verified-capture")))]
mod verified_capture_control;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use funkot_core::engine::{prepare_tracks_parallel, Engine, EngineEvent, NavAction, PreparedTrack};
use funkot_core::EngineOptions;
use funkot_player_core::ports::driven::audio_out::{AudioOut, StreamError};
use funkot_player_core::render_step::{Overflow, RenderSource, RenderStep};
use funkot_player_core::{audio_power, engine_observation, output_guard, playback_diagnostics};

use funkot_player_core::queue::{self, DrainPolicy, QueueItem, QueueOrigin, SharedQueue};
use funkot_player_core::{playback_state, playlist_progress, playlists, queue_progress};
type HostSource = queue::NormalSupply<funkot_core::decode::AudioBuffer>;

#[cfg(test)]
use funkot_player_core::control_core::{
    is_stale_audition_event, manual_next_completed, NowTracker,
};
use funkot_player_core::control_core::{
    manual_next_owns_analysis, ControlCore, ManualNextPress, NextPlayback, PauseRequest, Phase,
    PlaybackChange, ALREADY_STARTED,
};
use funkot_player_core::ports::driven::core_engine::CoreEngine;
use funkot_player_core::ports::driven::{
    core_media::CoreMedia,
    media_files::{Listing, MediaFiles},
};
static RUNTIME: OnceLock<AppRuntime> = OnceLock::new();
struct AppRuntime {
    core: ControlCore,
    media: NativeMedia,
    playback: OnceLock<Playback>,
    data_dir: OnceLock<PathBuf>,
    app_handle: OnceLock<tauri::AppHandle>,
    service_running: AtomicBool,
    played_duration: Mutex<Option<(PathBuf, Option<f64>)>>,
}
fn runtime() -> &'static AppRuntime {
    RUNTIME.get_or_init(|| AppRuntime {
        core: ControlCore::new(),
        media: NativeMedia,
        playback: OnceLock::new(),
        data_dir: OnceLock::new(),
        app_handle: OnceLock::new(),
        service_running: AtomicBool::new(false),
        played_duration: Mutex::new(None),
    })
}
fn control() -> &'static ControlCore {
    &runtime().core
}
struct Playback {
    paused: Arc<AtomicBool>,
    nav_tx: SyncSender<NavAction>,
    render: Arc<Mutex<RenderState>>,
    observation: Arc<engine_observation::EngineObservation>,
    event_tx: SyncSender<PlaybackEvent>,
    sample_rate: u32,
}

impl Playback {
    /// The user paused the mix. An audition also pauses it while it is built.
    fn paused_by_user(&self, render: &RenderState) -> bool {
        self.paused.load(Ordering::Acquire)
            && !control().audition_preparing.load(Ordering::Acquire)
            && !control().auditioning()
            && render.audition.is_none()
    }

    fn publish_engine_observation(&self, engine: &Engine) {
        self.observation
            .publish(engine.current_index(), engine.is_finished());
    }

    fn resume_finished_engine(&self) {
        let mut render = self.render.lock().unwrap_or_else(|e| e.into_inner());
        if render.engine.is_finished() {
            render.engine.resume();
        }
        self.publish_engine_observation(&render.engine);
    }
}

fn stream_wake() -> &'static audio_power::StreamWake {
    &control().wake
}

fn emit_playback_changed() {
    if let Some(app) = runtime().app_handle.get() {
        use tauri::Emitter;
        let _ = app.emit("playback-changed", ());
    }
}

static ALLOW_NON_FUNKOT: AtomicBool = AtomicBool::new(true);

/// Whether Android's foreground playback service has been started for this
/// process. Settings-only actions must not call `syncFrom` before playback:
/// `startForegroundService` would otherwise create a ghost notification.
static LOCALE_TAG: Mutex<String> = Mutex::new(String::new());

static HISTORY_REVISION: AtomicU64 = AtomicU64::new(0);

const LABELING_HEAD_SECS: f64 = 20.0;

const LABELING_AVAILABLE: bool = !cfg!(target_os = "android");

fn effective_labeling_mode(setting: bool) -> bool {
    setting && LABELING_AVAILABLE
}

#[cfg(test)]
mod labeling_mode_tests {
    use super::*;

    #[test]
    fn labeling_mode_is_desktop_only() {
        assert!(!effective_labeling_mode(false));
        #[cfg(not(target_os = "android"))]
        assert!(effective_labeling_mode(true));
        #[cfg(target_os = "android")]
        assert!(!effective_labeling_mode(true));
        assert_eq!(effective_labeling_mode(true), LABELING_AVAILABLE);
    }
}

fn persist_pause_state(paused: &AtomicBool) {
    {
        let mut session = control()
            .session
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        session.paused = control().listener_paused(paused);
    }
    persist_session();
}

fn resume_finished_engine_before_play() {
    if let Some(playback) = runtime().playback.get() {
        playback.resume_finished_engine();
    }
}

fn change_native_pause(paused: &AtomicBool, request: PauseRequest) -> Option<bool> {
    let value = control().change_pause(paused, request, resume_finished_engine_before_play)?;
    persist_pause_state(paused);
    stream_wake().notify();
    Some(value)
}
fn flip_paused(paused: &AtomicBool) -> bool {
    change_native_pause(paused, PauseRequest::Toggle).expect("toggle always changes pause")
}
#[cfg(any(target_os = "android", test))]
fn set_paused(paused: &AtomicBool, desired: bool) -> bool {
    change_native_pause(paused, PauseRequest::Set(desired)).is_some()
}

fn ensure_pause_allowed(auditioning: bool, preparing: bool) -> Result<(), String> {
    if auditioning || preparing {
        Err("audition in progress".into())
    } else {
        Ok(())
    }
}

#[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
fn pack_native_control_state(paused: bool, phase: Phase, resume_owed: bool) -> i32 {
    let observe = !paused || resume_owed;
    ((observe as i32) << 4) | ((phase as i32) << 1) | (paused as i32)
}

#[cfg(target_os = "android")]
fn native_control_state() -> i32 {
    use funkot_player_core::ports::driving::observation::Observation;
    let state = control().snapshot();
    let paused = runtime()
        .playback
        .get()
        .is_some_and(|p| control().listener_paused(&p.paused));
    pack_native_control_state(paused, state.phase, state.resume_owed)
}

#[cfg(any(target_os = "android", test))]
fn focus_event(
    action: i32,
) -> Option<funkot_player_core::ports::driven::media_session::FocusEvent> {
    use funkot_player_core::ports::driven::media_session::FocusEvent::*;
    match action {
        6 => Some(InterruptionBegan),
        7 => Some(InterruptionEnded),
        8 => Some(FocusLostPermanently),
        9 => Some(OutputBecameNoisy),
        10 => Some(ObservationStarted),
        11 => Some(ObservationDelayed),
        12 => Some(ObservationFailed),
        13 => Some(ObservationLost),
        _ => None,
    }
}

#[cfg(any(target_os = "android", test))]
fn apply_focus(
    core: &ControlCore,
    playback: &Playback,
    event: funkot_player_core::ports::driven::media_session::FocusEvent,
) -> bool {
    let _transport = core.audition_lock.lock().unwrap_or_else(|e| e.into_inner());
    // Serialize the intent change with the callback that publishes its phase.
    let mut state = playback.render.lock().unwrap_or_else(|e| e.into_inner());
    let mut retired = None;
    let changed = core.focus(event, &playback.paused, || {
        retired = state.audition.take();
        state.was_in_transition = state.engine.transition_frames_into().is_some();
        state.stall.reset_silence();
    });
    drop(state);
    drop(retired);
    changed
}

/// Whether the notification's transport still has a playback session behind
/// it (`playbackAlive` in Kotlin).
///
/// While paused, `PlaybackService` leaves the foreground but keeps its
/// notification, so that notification can outlive both the service and the
/// process: Android keeps it posted for the package, and its `PendingIntent`s
/// then start a *fresh* process where nothing is playing. Kotlin asks this
/// before acting on such a start (and before re-posting from `onDestroy`) so
/// a stale notification retires itself instead of offering transport controls
/// with nothing behind them.
///
/// `Failed` counts as dead — the audio thread gave up — while `Disconnected`
/// does not: `audio_thread` is still retrying the output device.
#[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
fn playback_session_alive(has_playback: bool, phase: Phase) -> bool {
    match phase {
        Phase::Idle | Phase::Failed => false,
        Phase::Starting => true,
        _ => has_playback,
    }
}

#[derive(serde::Serialize, Clone, Debug)]
struct AppDirs {
    music_dir: String,
    cache_dir: String,
    data_dir: String,
    music_dir_custom: Option<String>,
    music_dir_unavailable: bool,
    music_dir_needed: bool,
    music_dir_configurable: bool,
}

/// Ask Android for the app's own directories.
///
/// The paths are predictable (`/storage/emulated/0/Android/data/<pkg>/files/...`)
/// but hard-coding them does not work: a directory created from outside the app
/// — over adb or MTP — is owned by `shell:ext_data_rw`, and the app then cannot
/// even list it (`Permission denied`). `getExternalFilesDir` creates it with the
/// right ownership, so the app has to be the one to ask.
#[cfg(target_os = "android")]
fn platform_dirs() -> Result<AppDirs, String> {
    static ANDROID_DIRS: OnceLock<AppDirs> = OnceLock::new();
    if let Some(cached) = ANDROID_DIRS.get() {
        return Ok(cached.clone());
    }

    let (music, files): (String, String) = android_with_context(|env, context| {
        let music_kind = env
            .get_static_field(
                jni::jni_str!("android/os/Environment"),
                jni::jni_str!("DIRECTORY_MUSIC"),
                jni::jni_sig!("Ljava/lang/String;"),
            )?
            .l()?;
        let music_file = env
            .call_method(
                context,
                jni::jni_str!("getExternalFilesDir"),
                jni::jni_sig!("(Ljava/lang/String;)Ljava/io/File;"),
                &[(&music_kind).into()],
            )?
            .l()?;
        if music_file.is_null() {
            return Err(jni::errors::Error::NullPtr("getExternalFilesDir"));
        }

        let files_file = env
            .call_method(
                context,
                jni::jni_str!("getFilesDir"),
                jni::jni_sig!("()Ljava/io/File;"),
                &[],
            )?
            .l()?;

        Ok((
            android_file_path(env, &music_file)?,
            android_file_path(env, &files_file)?,
        ))
    })
    .map_err(|e: jni::errors::Error| format!("cannot resolve Android app dirs: {e}"))?;

    let data = PathBuf::from(&files);
    let cache = data.join("funkot-cache");
    ensure_dirs(Some(Path::new(&music)), &cache, &data)?;
    let dirs = AppDirs {
        music_dir: music,
        cache_dir: cache.to_string_lossy().into_owned(),
        data_dir: files,
        music_dir_custom: None,
        music_dir_unavailable: false,
        music_dir_needed: false,
        music_dir_configurable: false,
    };
    let _ = ANDROID_DIRS.set(dirs.clone());
    Ok(dirs)
}

#[cfg(desktop)]
fn platform_dirs(app: &tauri::AppHandle) -> Result<AppDirs, String> {
    use tauri::Manager;

    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("cannot resolve app data dir: {e}"))?;
    let cache = base.join("funkot-cache");
    ensure_dirs(None, &cache, &base)?;
    let configured = store::load_settings(&base).music_dir;
    let (music, unavailable, needed) =
        resolve_music_dir(configured.as_deref(), |p| std::fs::read_dir(p).is_ok());
    if unavailable {
        log::warn!(
            "configured music dir {} is not readable; music_dir_needed until a usable folder is chosen",
            configured.as_deref().unwrap_or(Path::new("")).display()
        );
    }
    ensure_dirs(music.as_deref(), &cache, &base)?;
    Ok(AppDirs {
        music_dir: music
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default(),
        cache_dir: cache.to_string_lossy().into_owned(),
        data_dir: base.to_string_lossy().into_owned(),
        music_dir_custom: configured.map(|p| p.to_string_lossy().into_owned()),
        music_dir_unavailable: unavailable,
        music_dir_needed: needed,
        music_dir_configurable: true,
    })
}

#[cfg_attr(target_os = "android", allow(dead_code))]
fn resolve_music_dir(
    configured: Option<&Path>,
    readable: impl Fn(&Path) -> bool,
) -> (Option<PathBuf>, bool, bool) {
    match configured {
        None => (None, false, true),
        Some(p) if readable(p) => (Some(p.to_path_buf()), false, false),
        Some(_) => (None, true, true),
    }
}

#[cfg_attr(target_os = "android", allow(dead_code))]
fn check_music_dir_shape(candidate: &Path, data_dir: &Path) -> Result<(), &'static str> {
    if !candidate.is_absolute() {
        return Err("not_absolute");
    }
    if data_dir.starts_with(candidate) {
        return Err("contains_app_data");
    }
    Ok(())
}

#[cfg(not(target_os = "android"))]
fn inspect_picked_music_dir(path: &Path, data_dir: &Path) -> Result<(), &'static str> {
    check_music_dir_shape(path, data_dir)?;
    match std::fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err("not_found"),
        Err(_) => Err("not_readable"),
        Ok(meta) if !meta.is_dir() => Err("not_a_directory"),
        Ok(_) => {
            if std::fs::read_dir(path).is_err() {
                Err("not_readable")
            } else {
                Ok(())
            }
        }
    }
}

#[cfg(not(target_os = "android"))]
fn store_picked_music_dir(data_dir: &Path, path: &Path) -> Result<(), String> {
    let _index = INDEX_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let _saving = SAVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut settings = store::load_settings(data_dir);
    let path_changed = settings.music_dir.as_deref() != Some(path);
    settings.music_dir = Some(path.to_path_buf());
    if path_changed {
        settings.arrivals_baseline_done = false;
    }
    store::save_settings(data_dir, &settings).map_err(|e| format!("cannot save settings: {e}"))
}

#[cfg(test)]
mod music_dir_tests {
    use super::*;

    #[test]
    fn resolve_music_dir_unset_is_needed() {
        let (music, unavailable, needed) = resolve_music_dir(None, |_| true);
        assert!(music.is_none());
        assert!(!unavailable);
        assert!(needed);
    }

    #[test]
    fn resolve_music_dir_uses_configured_when_readable() {
        let configured = Path::new("/elsewhere/MyMusic");
        let (music, unavailable, needed) = resolve_music_dir(Some(configured), |_| true);
        assert_eq!(music.as_deref(), Some(configured));
        assert!(!unavailable);
        assert!(!needed);
    }

    #[test]
    fn resolve_music_dir_unreadable_is_needed() {
        let configured = Path::new("/gone/MyMusic");
        let (music, unavailable, needed) = resolve_music_dir(Some(configured), |_| false);
        assert!(music.is_none());
        assert!(unavailable);
        assert!(needed);
    }

    fn shape_data_dir() -> PathBuf {
        std::env::current_dir()
            .unwrap()
            .join("shape-fixture")
            .join("app")
    }

    #[test]
    fn check_music_dir_shape_rejects_a_relative_path() {
        let data_dir = shape_data_dir();
        assert_eq!(
            check_music_dir_shape(Path::new("relative/Music"), &data_dir),
            Err("not_absolute")
        );
    }

    #[test]
    fn check_music_dir_shape_rejects_a_parent_of_data_dir() {
        let data_dir = shape_data_dir();
        assert_eq!(
            check_music_dir_shape(data_dir.parent().unwrap(), &data_dir),
            Err("contains_app_data")
        );
    }

    #[test]
    fn check_music_dir_shape_accepts_a_sibling_of_data_dir() {
        let data_dir = shape_data_dir();
        assert_eq!(
            check_music_dir_shape(&data_dir.with_file_name("Music"), &data_dir),
            Ok(())
        );
    }

    #[test]
    fn check_music_dir_shape_accepts_the_default_music_dir() {
        let data_dir = shape_data_dir();
        assert_eq!(
            check_music_dir_shape(&data_dir.join("Music"), &data_dir),
            Ok(())
        );
    }

    #[test]
    fn check_music_dir_shape_rejects_when_candidate_equals_data_dir() {
        let data_dir = shape_data_dir();
        assert_eq!(
            check_music_dir_shape(&data_dir, &data_dir),
            Err("contains_app_data")
        );
    }

    #[test]
    fn resolve_music_dir_probes_only_the_configured_path() {
        let configured = Path::new("/elsewhere/MyMusic");
        let probed = std::cell::Cell::new(Vec::new());
        let (_, _, _) = resolve_music_dir(Some(configured), |p| {
            let mut seen = probed.take();
            seen.push(p.to_path_buf());
            probed.set(seen);
            true
        });
        assert_eq!(probed.into_inner(), vec![configured.to_path_buf()]);
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn inspect_picked_music_dir_rejects_a_missing_folder() {
        let root = tempfile::tempdir().unwrap();
        let missing = root.path().join("missing");
        let data = root.path().join("data");
        assert_eq!(inspect_picked_music_dir(&missing, &data), Err("not_found"));
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn inspect_picked_music_dir_rejects_a_file() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("track.mp3");
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(
            inspect_picked_music_dir(&file, &root.path().join("data")),
            Err("not_a_directory")
        );
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn inspect_picked_music_dir_accepts_a_readable_directory() {
        let root = tempfile::tempdir().unwrap();
        let music = root.path().join("Music");
        std::fs::create_dir(&music).unwrap();
        assert_eq!(
            inspect_picked_music_dir(&music, &root.path().join("data")),
            Ok(())
        );
    }

    #[cfg(all(unix, not(target_os = "android")))]
    #[test]
    fn inspect_picked_music_dir_follows_whether_this_process_can_list_the_directory() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let music = root.path().join("Music");
        std::fs::create_dir(&music).unwrap();
        std::fs::set_permissions(&music, std::fs::Permissions::from_mode(0o000)).unwrap();
        let readable = std::fs::read_dir(&music).is_ok();
        let result = inspect_picked_music_dir(&music, &root.path().join("data"));
        std::fs::set_permissions(&music, std::fs::Permissions::from_mode(0o700)).unwrap();
        if readable {
            assert_eq!(result, Ok(()));
        } else {
            assert_eq!(result, Err("not_readable"));
        }
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn store_picked_music_dir_clears_the_baseline_when_the_folder_changes() {
        let root = tempfile::tempdir().unwrap();
        let first = root.path().join("first");
        let second = root.path().join("second");
        std::fs::create_dir(&first).unwrap();
        std::fs::create_dir(&second).unwrap();
        store::save_settings(
            root.path(),
            &store::Settings {
                music_dir: Some(first),
                arrivals_baseline_done: true,
                ..store::Settings::default()
            },
        )
        .unwrap();
        store_picked_music_dir(root.path(), &second).unwrap();
        let loaded = store::load_settings(root.path());
        assert_eq!(loaded.music_dir.as_deref(), Some(second.as_path()));
        assert!(!loaded.arrivals_baseline_done);
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn store_picked_music_dir_keeps_the_baseline_for_the_same_folder() {
        let root = tempfile::tempdir().unwrap();
        let music = root.path().join("Music");
        std::fs::create_dir(&music).unwrap();
        store::save_settings(
            root.path(),
            &store::Settings {
                music_dir: Some(music.clone()),
                arrivals_baseline_done: true,
                ..store::Settings::default()
            },
        )
        .unwrap();
        store_picked_music_dir(root.path(), &music).unwrap();
        let loaded = store::load_settings(root.path());
        assert_eq!(loaded.music_dir.as_deref(), Some(music.as_path()));
        assert!(loaded.arrivals_baseline_done);
    }
}

static MIGRATED: std::sync::Once = std::sync::Once::new();

fn ensure_dirs(
    music: Option<&std::path::Path>,
    cache: &std::path::Path,
    data: &std::path::Path,
) -> Result<(), String> {
    if let Some(music) = music {
        std::fs::create_dir_all(music)
            .map_err(|e| format!("cannot create {}: {e}", music.display()))?;
    }
    for dir in [cache, data] {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    MIGRATED.call_once(|| store::migrate_from(cache, data));
    Ok(())
}

fn resolve_dirs(#[allow(unused)] app: &tauri::AppHandle) -> Result<AppDirs, String> {
    #[cfg(target_os = "android")]
    let dirs = platform_dirs();
    #[cfg(not(target_os = "android"))]
    let dirs = platform_dirs(app);
    dirs
}

#[tauri::command]
fn app_dirs(app: tauri::AppHandle) -> Result<AppDirs, String> {
    let dirs = resolve_dirs(&app);
    if let Ok(d) = &dirs {
        log::info!(
            "music: {} / cache: {} / data: {}",
            d.music_dir,
            d.cache_dir,
            d.data_dir
        );
    }
    dirs
}

/// Resolve (and create) the Music folder, open it on desktop, and return its
/// absolute path.
///
/// Desktop only in practice: the Android music folder sits under
/// `Android/data`, which no file manager can reach since Android 11 (both
/// `ACTION_VIEW` and `ACTION_OPEN_DOCUMENT_TREE` are refused there), so the
/// UI hides the menu item and shows the path in the log panel instead. The
/// Android arm is left as a path-returning no-op rather than an error: it
/// stays honest if something else ever calls it, and the folder is created
/// by `ensure_dirs` on every launch regardless.
#[tauri::command]
fn open_music_dir(app: tauri::AppHandle) -> Result<String, String> {
    let dirs = resolve_dirs(&app)?;
    if dirs.music_dir_needed {
        return Err("music_dir_needed".into());
    }
    let music = PathBuf::from(&dirs.music_dir);
    std::fs::create_dir_all(&music)
        .map_err(|e| format!("cannot create {}: {e}", music.display()))?;

    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(&music)
            .spawn()
            .map_err(|e| format!("cannot open Music folder: {e}"))?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&music)
            .spawn()
            .map_err(|e| format!("cannot open Music folder: {e}"))?;
    }
    #[cfg(all(not(target_os = "windows"), desktop, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(&music)
            .spawn()
            .map_err(|e| format!("cannot open Music folder (xdg-open): {e}"))?;
    }

    Ok(dirs.music_dir)
}

#[derive(serde::Serialize, Clone, Debug)]
struct SetMusicDirResult {
    changed: bool,
    dirs: AppDirs,
    restart_required: bool,
}

/// Opens a native folder-picker and, if the listener confirms a folder,
/// validates it and saves it to `settings.json` (`store::Settings`),
/// applying it to every command from here on (except the already-running
/// automatic selection — see [`SetMusicDirResult::restart_required`]).
///
/// Does not move, copy, or delete anything: the previous folder's files stay
/// exactly where they are, and the analysis cache / hand corrections are
/// keyed by content hash, so they carry over automatically for any file that
/// is also present under the new folder.
///
/// Errors are one of `"not_absolute"` / `"not_found"` / `"not_a_directory"`
/// / `"not_readable"` / `"contains_app_data"` / `"unsupported_platform"`
/// (Android has no folder-picker backend, so it always returns the last
/// one). `src/lib/tauri.ts` and `OverflowMenu.svelte` match on these exact
/// strings — keep this contract in sync on all three, the same as
/// `reorder`/`dequeue`'s error codes.
///
/// `title` is the dialog's window title, passed in already translated. The
/// UI's message catalogue is the only place any of these words live, so this
/// layer takes the string rather than holding a second, unreachable copy of
/// it per language.
///
/// Runs on a worker thread (`commands!`): `FileDialog::pick_folder` blocks,
/// so it must never run on the main thread.
#[tauri::command]
fn set_music_dir(app: tauri::AppHandle, title: String) -> Result<SetMusicDirResult, String> {
    #[cfg(mobile)]
    {
        let _ = (&app, &title);
        Err("unsupported_platform".into())
    }
    #[cfg(desktop)]
    {
        use tauri::Manager;

        let dirs = resolve_dirs(&app)?;

        let mut dialog = rfd::FileDialog::new().set_title(&title);
        if !dirs.music_dir.is_empty() {
            dialog = dialog.set_directory(&dirs.music_dir);
        }
        if let Some(window) = app.get_webview_window("main") {
            dialog = dialog.set_parent(&window);
        }
        let Some(path) = dialog.pick_folder() else {
            return Ok(SetMusicDirResult {
                changed: false,
                dirs,
                restart_required: false,
            });
        };
        let data = Path::new(&dirs.data_dir);
        inspect_picked_music_dir(&path, data)?;
        store_picked_music_dir(data, &path)?;

        let dirs = resolve_dirs(&app)?;
        let restart_required = *control().started.lock().unwrap();
        Ok(SetMusicDirResult {
            changed: true,
            dirs,
            restart_required,
        })
    }
}

#[derive(serde::Serialize, Clone, Debug)]
struct ShareFeedbackResult {
    mode: String,
    path: String,
}

#[tauri::command]
fn share_feedback(app: tauri::AppHandle, title: String) -> Result<ShareFeedbackResult, String> {
    let dirs = resolve_dirs(&app)?;

    #[cfg(target_os = "android")]
    let staging_root = android_cache_dir()?;
    #[cfg(not(target_os = "android"))]
    let staging_root = PathBuf::from(&dirs.cache_dir);

    let staging_dir = staging_root.join("funkot-export");
    let sent_at = store::utc_rfc3339_now();
    let filename_stamp = store::feedback_filename_stamp(&sent_at);
    let zip_path = staging_dir.join(format!("funkot-feedback-{filename_stamp}.zip"));

    #[cfg(target_os = "android")]
    let device_model = android_device_model();
    #[cfg(not(target_os = "android"))]
    let device_model = "desktop".to_string();

    let meta = store::FeedbackMeta {
        version_name: env!("FUNKOT_VERSION_NAME").into(),
        version_code: env!("FUNKOT_VERSION_CODE").parse().unwrap_or(1),
        funkot_core_git: env!("FUNKOT_CORE_GIT").into(),
        device_model,
        sent_at,
    };

    {
        let _saving = SAVE_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        store::write_feedback_zip(Path::new(&dirs.data_dir), &zip_path, &meta)
            .map_err(|e| format!("cannot write feedback zip: {e}"))?;
    }

    let path = zip_path.to_string_lossy().into_owned();

    #[cfg(target_os = "android")]
    {
        feedback_share(&path, &title)?;
        Ok(ShareFeedbackResult {
            mode: "shared".into(),
            path,
        })
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = title;
        Ok(ShareFeedbackResult {
            mode: "saved".into(),
            path,
        })
    }
}

#[derive(serde::Serialize, Clone, Debug, Default)]
struct ImportResult {
    tracks: u32,
    skipped: u32,
    failed: u32,
    in_flight: bool,
}

#[tauri::command]
fn take_pending_import(app: tauri::AppHandle) -> Result<ImportResult, String> {
    #[cfg(not(target_os = "android"))]
    {
        let _ = &app;
        Ok(ImportResult::default())
    }
    #[cfg(target_os = "android")]
    {
        let dirs = resolve_dirs(&app)?;
        let music_dir = Path::new(&dirs.music_dir);

        let in_flight = android_import_has_in_flight()?;

        let staging_dir = android_cache_dir()?.join("funkot-import");

        let failed = android_import_take_failed()?;

        let mut result = ImportResult {
            in_flight,
            failed,
            ..ImportResult::default()
        };
        let entries = match std::fs::read_dir(&staging_dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(result),
            Err(e) => return Err(format!("cannot read {}: {e}", staging_dir.display())),
        };

        for entry in entries.filter_map(|e| e.ok()) {
            take_staged_import(
                &entry.path(),
                music_dir,
                android_import_has_in_flight,
                &mut result,
            );
        }
        Ok(result)
    }
}

static INDEX_LOCK: Mutex<()> = Mutex::new(());

static SAVE_LOCK: Mutex<()> = Mutex::new(());

static LAST_FLAG_UNDO: Mutex<Option<String>> = Mutex::new(None);

static LAST_DISMISS_UNDO: Mutex<Option<String>> = Mutex::new(None);

use funkot_player_core::{
    library_core::{
        analysis::{AnalysisClaim, AnalysisQueue, ANALYSIS_QUEUE},
        FolderLabelUndo, LibraryCore,
    },
    ports::driving::library::Library,
};
static LIBRARY: Mutex<LibraryCore> = Mutex::new(LibraryCore::new());
fn library() -> std::sync::MutexGuard<'static, LibraryCore> {
    LIBRARY.lock().unwrap_or_else(|e| e.into_inner())
}

static LAST_FOLDER_LABEL_UNDO: Mutex<Option<Vec<FolderLabelUndo>>> = Mutex::new(None);

fn persist_session() {
    save_live_session(
        control(),
        runtime().data_dir.get().map(PathBuf::as_path),
        false,
    );
}

fn save_live_session(core: &ControlCore, dir: Option<&Path>, retry_only: bool) {
    let _saving = SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if retry_only && !core.progress_save().retry_pending {
        return;
    }
    let outcome = if let Some(dir) = dir {
        let session = core
            .session
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        store::persist_session(dir, &session)
    } else {
        store::ProgressSave {
            failure: Some("session data directory not resolved yet".into()),
            retry_pending: true,
        }
    };
    core.record_progress_save(outcome);
}

fn retry_session_save(core: &ControlCore, dir: &Path) {
    // Avoid contending with edits on healthy ticks. Check again under
    // SAVE_LOCK in case another save has already caught up.
    if core.progress_save().retry_pending {
        save_live_session(core, Some(dir), true);
    }
}

#[test]
fn session_retry_saves_latest_live_progress_and_stops_after_success() {
    let dir = tempfile::tempdir().unwrap();
    let core = ControlCore::new();
    let path = dir.path();
    let store = playback_state::PlaybackStore::open(path);
    let mut initial = store::Session::new();
    initial.paused = true;
    store::save_session(path, &initial).unwrap();
    let snapshot = store.snapshot().unwrap();
    playback_state::set_fail_persist_stage(3);
    save_live_session(&core, Some(path), false);
    assert!(core.progress_save().failure.is_some());
    assert!(core.progress_save().retry_pending);
    assert!(!core.session.lock().unwrap().paused);
    assert_eq!(store.snapshot().unwrap(), snapshot);
    core.session.lock().unwrap().paused = true;
    retry_session_save(&core, path);
    assert!(core.progress_save().failure.is_none());
    let saved = store.snapshot().unwrap();
    assert!(saved.session.paused);
    assert!(saved.revision > snapshot.revision);
    retry_session_save(&core, path);
    assert_eq!(store.snapshot().unwrap().revision, saved.revision);
}

/// Where the audio thread reports back to the UI. `cpal::Stream` is not `Send`
/// on every platform, so it never leaves the thread that created it.
struct AppState {
    log_rx: Mutex<Option<Receiver<String>>>,
    lines: Mutex<Vec<String>>,

    queue: SharedQueue,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            log_rx: Mutex::new(None),
            lines: Mutex::new(Vec::new()),

            queue: queue::new_shared_queue(),
        }
    }
}

struct StallWatch {
    silent_frames: u64,
    stall_after_frames: u64,
    started: bool,
}

const STALL_AFTER: std::time::Duration = std::time::Duration::from_secs(2);

impl StallWatch {
    fn new(sample_rate: u32) -> Self {
        Self {
            silent_frames: 0,
            stall_after_frames: STALL_AFTER.as_secs() * u64::from(sample_rate),
            started: false,
        }
    }

    fn observe(&mut self, frames: u64, silent: bool) -> Phase {
        if !silent {
            self.silent_frames = 0;
            self.started = true;
            return Phase::Playing;
        }

        self.silent_frames += frames;
        if !self.started {
            return Phase::Starting;
        }
        if self.silent_frames >= self.stall_after_frames {
            return Phase::Stalled;
        }
        Phase::Playing
    }

    fn reset_silence(&mut self) {
        self.silent_frames = 0;
    }
}

#[cfg(test)]
mod cb_watch_tests {
    use super::*;

    #[test]
    fn moving_ticks_never_report_lost() {
        let mut w = CallbackWatch::new(0);
        for t in 1..=10 {
            assert!(!w.observe(t, false));
        }
    }

    #[test]
    fn stuck_under_the_threshold_is_not_lost() {
        let mut w = CallbackWatch::new(5);
        assert!(!w.observe(5, false));
        assert!(!w.observe(5, false));
    }

    #[test]
    fn stuck_for_the_full_threshold_is_lost() {
        let mut w = CallbackWatch::new(5);
        assert!(!w.observe(5, false));
        assert!(!w.observe(5, false));
        assert!(w.observe(5, false));
    }

    #[test]
    fn recovering_after_stuck_resets_and_reports_alive() {
        let mut w = CallbackWatch::new(5);
        assert!(!w.observe(5, false));
        assert!(!w.observe(5, false));
        assert!(w.observe(5, false));
        assert!(!w.observe(6, false));
        assert!(!w.observe(6, false));
        assert!(!w.observe(6, false));
    }

    #[test]
    fn error_seen_with_stuck_ticks_reports_lost_on_the_first_observation() {
        let mut w = CallbackWatch::new(5);
        assert!(w.observe(5, true));
    }

    #[test]
    fn error_seen_with_moving_ticks_is_not_lost() {
        let mut w = CallbackWatch::new(5);
        assert!(!w.observe(6, true));
    }

    use audio_power::OutputStreamState::{Running, SuspendedPaused};
    use audio_power::StreamErrorMark;
    use cpal::ErrorKind;

    #[test]
    fn a_glitch_during_playback_is_not_a_loss_once_the_stream_sleeps() {
        for kind in [
            ErrorKind::Xrun,
            ErrorKind::DeviceChanged,
            ErrorKind::RealtimeDenied,
            ErrorKind::BackendError,
        ] {
            let mark = StreamErrorMark::new();
            let mut w = CallbackWatch::new(5);
            mark.report(stream_error(kind));
            mark.callback_started();
            assert!(!output_lost(Running, &mut w, 6, mark.is_set()), "{kind}");
            assert!(
                !output_lost(SuspendedPaused, &mut w, 6, mark.is_set()),
                "{kind}"
            );
        }
    }

    #[test]
    fn an_xrun_just_before_the_stream_sleeps_is_not_a_loss() {
        let mark = StreamErrorMark::new();
        mark.report(stream_error(ErrorKind::Xrun));
        let mut w = CallbackWatch::new(5);
        assert!(!output_lost(SuspendedPaused, &mut w, 5, mark.is_set()));
    }

    #[test]
    fn an_error_no_callback_followed_is_a_loss_awake_or_asleep() {
        let mark = StreamErrorMark::new();
        mark.callback_started();
        mark.report(stream_error(ErrorKind::DeviceNotAvailable)); // while that callback runs
        mark.report(stream_error(ErrorKind::Xrun));
        let mut w = CallbackWatch::new(5);
        assert!(output_lost(Running, &mut w, 5, mark.is_set()));
        assert!(output_lost(SuspendedPaused, &mut w, 5, mark.is_set()));
        mark.clear();
        assert!(!output_lost(SuspendedPaused, &mut w, 5, mark.is_set()));
    }

    #[test]
    fn a_stream_that_must_be_rebuilt_is_reopened_at_the_next_sleep() {
        let mark = StreamErrorMark::new();
        mark.report(stream_error(ErrorKind::StreamInvalidated));
        mark.report(stream_error(ErrorKind::BackendError));
        mark.callback_started();
        let mut w = CallbackWatch::new(5);
        assert!(!output_lost(Running, &mut w, 6, mark.is_set()));
        assert!(output_lost(SuspendedPaused, &mut w, 6, mark.is_set()));
    }
}

#[cfg(test)]
mod stall_watch_tests {
    use super::*;

    fn watch() -> StallWatch {
        let w = StallWatch::new(2);
        assert_eq!(
            w.stall_after_frames, 4,
            "tests below assume a 4-frame threshold"
        );
        w
    }

    #[test]
    fn starting_until_the_first_sound() {
        let mut w = watch();
        assert!(w.observe(4, true) == Phase::Starting);
        assert!(w.observe(4, true) == Phase::Starting);
    }

    #[test]
    fn playing_once_sound_arrives() {
        let mut w = watch();
        w.observe(4, true);
        assert!(w.observe(4, false) == Phase::Playing);
    }

    #[test]
    fn stalls_after_enough_silence_once_started() {
        let mut w = watch();
        w.observe(4, false);
        assert!(w.observe(3, true) == Phase::Playing);
        assert!(w.observe(1, true) == Phase::Stalled);
        assert!(w.observe(100, true) == Phase::Stalled);
    }

    #[test]
    fn recovers_to_playing_once_sound_returns() {
        let mut w = watch();
        w.observe(4, false);
        w.observe(4, true);
        assert!(w.observe(1, true) == Phase::Stalled);
        assert!(w.observe(4, false) == Phase::Playing);
    }

    #[test]
    fn pausing_does_not_bank_silence_toward_a_stall() {
        let mut w = watch();
        w.observe(4, false);
        for _ in 0..10 {
            w.reset_silence();
        }
        assert!(w.observe(3, true) == Phase::Playing);
    }

    #[test]
    fn phase_survives_the_round_trip_through_the_atomic() {
        for p in [
            Phase::Idle,
            Phase::Starting,
            Phase::Playing,
            Phase::Paused,
            Phase::Stalled,
            Phase::Failed,
            Phase::Disconnected,
        ] {
            assert!(
                Phase::from_u8(p as u8) == p,
                "{} did not round-trip",
                p.as_str()
            );
        }
    }
}

#[cfg(test)]
mod flip_paused_tests {
    use super::*;
    use std::sync::Mutex;

    static PHASE_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn pause_while_disconnected_keeps_phase() {
        let _guard = PHASE_LOCK.lock().unwrap();
        control().set_phase(Phase::Disconnected);
        let paused = AtomicBool::new(false);
        assert!(flip_paused(&paused));
        assert!(paused.load(Ordering::Relaxed));
        assert!(control().phase() == Phase::Disconnected);
        control().set_phase(Phase::Idle);
    }

    #[test]
    fn pause_while_playing_sets_paused_phase() {
        let _guard = PHASE_LOCK.lock().unwrap();
        control().set_phase(Phase::Playing);
        let paused = AtomicBool::new(false);
        assert!(flip_paused(&paused));
        assert!(paused.load(Ordering::Relaxed));
        assert!(control().phase() == Phase::Paused);
        control().set_phase(Phase::Idle);
    }

    #[test]
    fn set_pause_and_play_are_idempotent() {
        let _guard = PHASE_LOCK.lock().unwrap();
        control().set_phase(Phase::Playing);
        let paused = AtomicBool::new(false);
        assert!(set_paused(&paused, true));
        assert!(paused.load(Ordering::Relaxed));
        assert!(!set_paused(&paused, true));
        assert!(set_paused(&paused, false));
        assert!(!paused.load(Ordering::Relaxed));
        assert!(!set_paused(&paused, false));
        control().set_phase(Phase::Idle);
    }

    #[test]
    fn toggle_remains_compatible_with_set_pause() {
        let _guard = PHASE_LOCK.lock().unwrap();
        control().set_phase(Phase::Playing);
        let paused = AtomicBool::new(false);
        assert!(flip_paused(&paused));
        assert!(!set_paused(&paused, true));
        assert!(!flip_paused(&paused));
        assert!(!set_paused(&paused, false));
        control().set_phase(Phase::Idle);
    }

    #[test]
    fn pause_after_failure_keeps_failed() {
        let _guard = PHASE_LOCK.lock().unwrap();
        control().set_phase(Phase::Failed);
        let paused = AtomicBool::new(false);
        assert!(flip_paused(&paused));
        assert!(control().phase() == Phase::Failed);
        assert!(!playback_session_alive(true, control().phase()));
        control().set_phase(Phase::Idle);
    }

    #[test]
    fn set_pause_after_failure_keeps_failed() {
        let _guard = PHASE_LOCK.lock().unwrap();
        control().set_phase(Phase::Failed);
        let paused = AtomicBool::new(false);
        assert!(set_paused(&paused, true));
        assert!(control().phase() == Phase::Failed);
        assert!(!playback_session_alive(true, control().phase()));
        control().set_phase(Phase::Idle);
    }

    #[test]
    fn set_pause_while_disconnected_keeps_phase() {
        let _guard = PHASE_LOCK.lock().unwrap();
        control().set_phase(Phase::Disconnected);
        let paused = AtomicBool::new(false);
        assert!(set_paused(&paused, true));
        assert!(paused.load(Ordering::Relaxed));
        assert!(control().phase() == Phase::Disconnected);
        control().set_phase(Phase::Idle);
    }

    #[test]
    fn finished_pause_is_mirrored_to_session() {
        let _guard = PHASE_LOCK.lock().unwrap();
        let paused = AtomicBool::new(false);
        control().set_phase(Phase::Playing);
        persist_pause_state(&paused);
        assert!(!control().session.lock().unwrap().paused);

        paused.store(true, Ordering::Relaxed);
        control().set_phase(Phase::Paused);
        persist_pause_state(&paused);
        assert!(control().session.lock().unwrap().paused);
        assert!(control().phase() == Phase::Paused);
        control().set_phase(Phase::Idle);
    }

    #[test]
    fn delayed_finished_mirror_preserves_newer_play_and_phase() {
        let _guard = PHASE_LOCK.lock().unwrap();
        let paused = AtomicBool::new(true);
        persist_pause_state(&paused);
        assert!(control().session.lock().unwrap().paused);

        paused.store(false, Ordering::Relaxed);
        control().set_phase(Phase::Playing);
        persist_pause_state(&paused);
        assert!(!control().session.lock().unwrap().paused);
        assert!(!paused.load(Ordering::Relaxed));
        assert!(control().phase() == Phase::Playing);

        paused.store(true, Ordering::Relaxed);
        control().set_phase(Phase::Disconnected);
        persist_pause_state(&paused);
        assert!(control().session.lock().unwrap().paused);
        assert!(control().phase() == Phase::Disconnected);
        control().set_phase(Phase::Idle);
    }

    #[test]
    fn pack_native_control_state_encodes_paused_and_phase() {
        assert!(
            pack_native_control_state(true, Phase::Disconnected, false)
                == ((Phase::Disconnected as i32) << 1) | 1
        );
        assert_eq!(pack_native_control_state(false, Phase::Playing, false), 20);
        assert_eq!(pack_native_control_state(true, Phase::Paused, true), 23);
        assert_eq!(pack_native_control_state(true, Phase::Paused, false), 7);
        assert!(focus_event(5).is_none());
        assert!((6..=13).all(|code| focus_event(code).is_some()));
    }

    #[test]
    fn stale_notification_has_no_live_playback_session() {
        assert!(!playback_session_alive(false, Phase::Idle));
        assert!(!playback_session_alive(false, Phase::Playing));
        assert!(playback_session_alive(false, Phase::Starting));
        assert!(!playback_session_alive(true, Phase::Failed));
        assert!(playback_session_alive(true, Phase::Paused));
        assert!(playback_session_alive(true, Phase::Disconnected));
        assert!(playback_session_alive(true, Phase::Playing));
    }

    #[test]
    fn pause_rejected_while_auditioning() {
        assert!(ensure_pause_allowed(true, false).is_err());
        assert!(ensure_pause_allowed(false, true).is_err());
        assert!(ensure_pause_allowed(true, true).is_err());
        assert!(ensure_pause_allowed(false, false).is_ok());
    }

    #[test]
    fn failed_audition_prepare_restores_the_listeners_pause() {
        let core = ControlCore::new();
        for before in [true, false] {
            let paused = AtomicBool::new(before);
            let built = core.prepare_audition(
                core.try_audition_lock().unwrap(),
                &paused,
                || {
                    assert!(
                        paused.load(Ordering::Relaxed),
                        "queue muted while preparing"
                    );
                    Err::<(), _>("prepare audition tracks: unreadable".to_string())
                },
                |_| Ok(()),
            );
            assert!(built.is_err());
            assert_eq!(paused.load(Ordering::Relaxed), before, "failed build");
            let installed = core.prepare_audition(
                core.try_audition_lock().unwrap(),
                &paused,
                || Ok(()),
                |_| Err("not playing".to_string()),
            );
            assert!(installed.is_err());
            assert_eq!(paused.load(Ordering::Relaxed), before, "failed install");
        }
    }

    #[test]
    fn overlapping_audition_work_refuses_resume_and_pause() {
        let _in_flight = control()
            .audition_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        assert_eq!(resume_autodj(), Err("audition in progress".to_string()));
        assert_eq!(toggle_pause(), Err("audition in progress".to_string()));
    }
}

enum PlaybackEvent {
    #[cfg(debug_assertions)]
    NextRenderReady {
        unix_ms: u64,
        current_index: usize,
        path: PathBuf,
    },
    Engine {
        event: EngineEvent,
        audition: bool,
    },
    TransitionEnded {
        audition: bool,
    },
}

#[cfg(test)]
mod now_tracker_tests {
    use super::*;

    fn p(name: &str) -> PathBuf {
        PathBuf::from(name)
    }

    #[test]
    fn first_track_started_sets_now_and_leaves_previous_none() {
        let mut t = NowTracker::new();
        t.on_track_started(p("a.wav"), 100, 0);
        assert_eq!(t.now, Some(p("a.wav")));
        assert_eq!(t.previous, None);
        assert_eq!(
            t.now_started_frames,
            Some(100),
            "now_started_frames must land on the stamp TrackStarted was reported at"
        );
    }

    #[test]
    fn transition_started_alone_does_not_move_now_until_it_ends() {
        let mut t = NowTracker::new();
        t.on_track_started(p("a.wav"), 100, 0);
        t.on_transition_started(p("a.wav"), p("b.wav"), Origin::Automatic, 200, 0);
        assert_eq!(
            t.now,
            Some(p("a.wav")),
            "TransitionStarted alone must not switch now"
        );
        assert_eq!(t.now_started_frames, Some(100), "nor its stamp");
        t.on_transition_ended();
        assert_eq!(t.now, Some(p("b.wav")));
        assert_eq!(t.previous, Some(p("a.wav")));
        assert_eq!(
            t.now_started_frames,
            Some(200),
            "TransitionEnded promotes now_started_frames to this transition's own stamp"
        );
    }

    #[test]
    fn track_started_mid_transition_does_not_jump_ahead_of_transition_ended() {
        let mut t = NowTracker::new();
        t.on_track_started(p("a.wav"), 100, 0);
        t.on_transition_started(p("a.wav"), p("b.wav"), Origin::Automatic, 200, 0);
        t.on_track_started(p("b.wav"), 250, 0);
        assert_eq!(t.now, Some(p("a.wav")));
    }

    #[test]
    fn a_transition_started_while_one_is_in_progress_folds_the_interrupted_one_in() {
        let mut t = NowTracker::new();
        t.on_track_started(p("a.wav"), 100, 0);
        t.on_transition_started(p("a.wav"), p("b.wav"), Origin::Automatic, 200, 0);
        t.on_transition_started(p("b.wav"), p("c.wav"), Origin::Automatic, 300, 0);
        assert_eq!(
            t.now,
            Some(p("b.wav")),
            "the interrupted transition's destination is what is actually playing"
        );
        assert_eq!(t.previous, Some(p("a.wav")));
        assert_eq!(t.now_started_frames, Some(200), "now_started_frames must promote to the interrupted transition's own stamp, not the one that interrupted it");
        assert!(t.last_transition.is_none());
    }

    #[test]
    fn the_transition_that_did_the_interrupting_is_recorded_normally_once_it_ends() {
        let mut t = NowTracker::new();
        t.on_track_started(p("a.wav"), 100, 0);
        t.on_transition_started(p("a.wav"), p("b.wav"), Origin::Automatic, 200, 0);
        t.on_transition_started(p("b.wav"), p("c.wav"), Origin::Automatic, 300, 0);
        t.on_transition_ended();
        assert_eq!(t.now, Some(p("c.wav")));
        assert_eq!(t.previous, Some(p("b.wav")));
        assert_eq!(t.now_started_frames, Some(300));
        let last = t.last_transition.as_ref().expect("B->C should be recorded");
        assert_eq!(last.from, p("b.wav"));
        assert_eq!(last.to, p("c.wav"));
    }

    #[test]
    fn automatic_transition_is_recorded_as_the_last_completed_transition() {
        let mut t = NowTracker::new();
        t.on_track_started(p("a.wav"), 100, 0);
        t.on_transition_started(p("a.wav"), p("b.wav"), Origin::Automatic, 200, 0);
        t.on_transition_ended();
        let last = t
            .last_transition
            .as_ref()
            .expect("automatic transition should be recorded");
        assert_eq!(last.from, p("a.wav"));
        assert_eq!(last.to, p("b.wav"));
        assert_eq!(last.origin, Origin::Automatic);
    }

    #[test]
    fn manual_transition_is_not_recorded_as_the_last_automatic_transition() {
        let mut t = NowTracker::new();
        t.on_track_started(p("a.wav"), 100, 0);
        t.on_transition_started(p("a.wav"), p("b.wav"), Origin::Manual, 200, 0);
        t.on_transition_ended();
        assert!(t.last_transition.is_none());
        assert_eq!(t.now, Some(p("b.wav")));
    }

    #[test]
    fn audition_transition_is_not_recorded_as_the_last_automatic_transition() {
        let mut t = NowTracker::new();
        t.on_track_started(p("a.wav"), 100, 0);
        t.on_transition_started(p("a.wav"), p("b.wav"), Origin::Audition, 200, 0);
        t.on_transition_ended();
        assert!(t.last_transition.is_none());
        assert_eq!(t.now, Some(p("b.wav")));
    }

    #[test]
    fn restart_current_is_not_recorded_as_the_last_automatic_transition() {
        let mut t = NowTracker::new();
        t.on_track_started(p("a.wav"), 100, 0);
        t.on_transition_started(p("a.wav"), p("a.wav"), Origin::Automatic, 200, 0);
        t.on_transition_ended();
        assert!(t.last_transition.is_none());
        assert_eq!(t.now, Some(p("a.wav")));
    }

    #[test]
    fn incoming_position_includes_skipped_intro_at_pause_and_natural_end() {
        for sample_rate in [44_100u32, 48_000] {
            // Issue #44: a 120s source at 180 BPM stretches to 109.09s.
            // The incoming 32-bar intro is entered 16 bars in, after the
            // first downbeat. Audible elapsed alone ended near 1:29/1:49.
            let full = (120.0 / 1.1 * sample_rate as f64).round() as u64;
            let entry = (16.0 * 4.0 * 60.0 / 198.0 * sample_rate as f64).round() as u64
                + sample_rate as u64 / 12;
            let start = sample_rate as u64 * 500;
            let mut t = NowTracker::new();
            t.on_track_started(p("a.wav"), 0, 11);
            t.on_transition_started(p("a.wav"), p("b.wav"), Origin::Automatic, start, entry);
            t.on_track_started(p("b.wav"), start + 192, entry);
            assert_eq!(t.now_entry_frame_out, 11);
            t.on_transition_ended();
            let position = |frames| {
                track_position_secs(
                    frames,
                    t.now_started_frames.unwrap(),
                    t.now_entry_frame_out,
                    sample_rate,
                )
                .unwrap()
            };
            let paused_at = start + sample_rate as u64 * 30;
            assert_eq!(
                position(paused_at),
                30.0 + entry as f64 / sample_rate as f64
            );
            assert_eq!(
                position(start + full - entry),
                full as f64 / sample_rate as f64
            );
            assert_eq!(position(start + full - entry).floor() as u64, 109);
            assert_eq!(
                ((full - entry) as f64 / sample_rate as f64).floor() as u64,
                89
            );
        }
        assert_eq!(track_position_secs(50, 100, 7, 0), None);
        assert_eq!(track_position_secs(50, 100, 7, 10), Some(0.7));
    }

    #[test]
    fn entry_offsets_follow_interrupts_and_same_path_restarts() {
        let mut t = NowTracker::new();
        t.on_track_started(p("a.wav"), 100, 10);
        t.on_transition_started(p("a.wav"), p("b.wav"), Origin::Automatic, 200, 2000);
        t.on_transition_started(p("b.wav"), p("c.wav"), Origin::Manual, 300, 3000);
        assert_eq!(
            (t.now_started_frames, t.now_entry_frame_out),
            (Some(200), 2000)
        );
        t.on_transition_ended();
        assert_eq!(
            (t.now_started_frames, t.now_entry_frame_out),
            (Some(300), 3000)
        );
        t.on_transition_started(p("c.wav"), p("c.wav"), Origin::Manual, 400, 20);
        t.on_transition_ended();
        assert_eq!(
            (t.now_started_frames, t.now_entry_frame_out),
            (Some(400), 20)
        );
        t.on_track_started(p("b.wav"), 500, 30);
        assert_eq!(
            (t.now_started_frames, t.now_entry_frame_out),
            (Some(500), 30)
        );
    }

    #[test]
    fn transition_ended_without_one_in_progress_is_a_no_op() {
        let mut t = NowTracker::new();
        t.on_track_started(p("a.wav"), 100, 0);
        let before_now = t.now.clone();
        let before_previous = t.previous.clone();
        assert!(t.on_transition_ended().is_none());
        assert_eq!(t.now, before_now);
        assert_eq!(t.previous, before_previous);
        assert!(t.last_transition.is_none());
    }
}

use funkot_player_core::control_core::{output_lost, CallbackWatch, Origin, REOPEN_COOLDOWN};

struct RenderState {
    engine: Engine,
    audition: Option<Engine>,
    stall: StallWatch,
    was_in_transition: bool,
    overflow: Overflow<PlaybackEvent, 8>,
    #[cfg(debug_assertions)]
    ready_after: Option<(u64, usize)>,
}

impl RenderState {
    fn send_event(&mut self, tx: &SyncSender<PlaybackEvent>, event: PlaybackEvent) {
        self.overflow
            .record(tx, &control().events_dropped, event, |event| {
                // One slot per change of the main and audition observations.
                let (kind, audition) = match event {
                    PlaybackEvent::Engine { event, audition } => (
                        match event {
                            EngineEvent::TransitionStarted { .. } => 0,
                            EngineEvent::TrackStarted { .. } => 1,
                            EngineEvent::Finished => 2,
                            EngineEvent::TrackFailed { .. } => return None,
                        },
                        audition,
                    ),
                    PlaybackEvent::TransitionEnded { audition } => (3, audition),
                    #[cfg(debug_assertions)]
                    PlaybackEvent::NextRenderReady { .. } => return None,
                };
                Some(kind * 2 + usize::from(*audition))
            });
    }
}

#[cfg(debug_assertions)]
impl RenderState {
    fn next_ready_event(&mut self) -> Option<PlaybackEvent> {
        let ready = self
            .engine
            .current_index()
            .zip(self.engine.next_track_path());
        let key = ready.map(|(index, _)| (self.engine.source_generation(), index));
        if self.ready_after == key {
            return None;
        }
        self.ready_after = key;
        // Timestamp the first playable prefix, not the later log write or full render.
        ready.map(|(current_index, path)| PlaybackEvent::NextRenderReady {
            unix_ms: now_ms(),
            current_index,
            path: path.to_owned(),
        })
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn publish_next_state(engine: &Engine) -> (bool, bool) {
    control().publish_next_state(
        engine.next_track_path().is_some(),
        engine.is_finished(),
        engine.current_index(),
    )
}
fn request_skip_next() -> Result<(), String> {
    navigation_capture::request_next();

    let playback = runtime().playback.get().ok_or("not playing")?;
    if control().request_skip_next(playback)? != ManualNextPress::Waiting {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("funkot-next-wait".into())
        .spawn(|| {
            while control().manual_next_pending.load(Ordering::Acquire) {
                if matches!(
                    control().phase(),
                    Phase::Idle | Phase::Failed | Phase::Disconnected
                ) {
                    // A later press may own the flag by now. Its dispatch
                    // must not lose it between its check and its send.
                    let _render = runtime()
                        .playback
                        .get()
                        .map(|p| p.render.lock().unwrap_or_else(|e| e.into_inner()));
                    control()
                        .manual_next_pending
                        .store(false, Ordering::Release);
                    break;
                }
                if control().next_dispatch_ready() || is_paused() {
                    if let Some(playback) = runtime().playback.get() {
                        match control().dispatch_manual_next(playback) {
                            Ok(true) => break,
                            Ok(false) => {}
                            Err(error) => {
                                log::warn!("manual Next dispatch failed: {error}");
                                control()
                                    .manual_next_pending
                                    .store(false, Ordering::Release);
                                break;
                            }
                        }
                    } else {
                        control()
                            .manual_next_pending
                            .store(false, Ordering::Release);
                        break;
                    }
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        })
        .map_err(|e| {
            control()
                .manual_next_pending
                .store(false, Ordering::Release);
            e.to_string()
        })?;
    Ok(())
}

fn commit_future_update_on(
    playback: &Playback,
    token: funkot_core::engine::FutureUpdate,
    prepared: funkot_core::engine::PreparedSourceReplacement,
) -> funkot_core::engine::RetiredFuture {
    let mut render = playback.render.lock().unwrap_or_else(|e| e.into_inner());
    let retired = funkot_player_core::ports::driven::core_engine::FutureUpdate::commit(
        &mut *render,
        token,
        prepared,
    );
    control().forget_discarded_manual_next();
    playback.publish_engine_observation(&render.engine);
    retired
}

/// Takes in a next track that finished loading while paused, so the screen
/// does not show it as still preparing until playback resumes.
fn refresh_next_while_paused() {
    let Some(playback) = runtime().playback.get() else {
        return;
    };
    let Ok(mut render) = playback.render.try_lock() else {
        return;
    };
    if playback.paused_by_user(&render) && control().fade.silent().is_some() {
        playback.publish_paused_engine(&mut render);
    }
}

/// The request that started a transition decides its origin, however long the
/// engine took to carry it out (#171).
fn transition_origin(audition: bool, navigation: Option<NavAction>) -> Origin {
    match navigation {
        _ if audition => Origin::Audition,
        Some(_) => Origin::Manual,
        None => Origin::Automatic,
    }
}

fn origin_label(origin: Origin) -> &'static str {
    match origin {
        Origin::Automatic => "automatic",
        Origin::Manual => "manual",
        Origin::Audition => "audition",
    }
}

#[cfg(test)]
mod manual_next_state_tests {
    use super::*;

    #[test]
    fn current_index_releases_next_without_a_transition_event() {
        assert!(!manual_next_completed(7, Some(7), false));
        assert!(manual_next_completed(7, Some(8), false));
        assert!(manual_next_completed(7, None, true));
    }

    #[test]
    fn analysis_yields_for_a_pending_or_sent_next() {
        assert!(manual_next_owns_analysis(false, true));
        assert!(manual_next_owns_analysis(true, false));
        assert!(!manual_next_owns_analysis(false, false));
    }
}

fn file_name_str(path: &Path) -> String {
    path.file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("?")
        .to_string()
}

fn path_str(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct CachedTags {
    title: Option<String>,
    artist: Option<String>,
}

static TAG_CACHE: LazyLock<Mutex<HashMap<PathBuf, CachedTags>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn session_metadata_for(now: Option<&Path>, tags: &CachedTags) -> (String, String) {
    let Some(path) = now else {
        return ("funkot-player".to_string(), String::new());
    };
    let title = tags
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| file_name_str(path));
    let artist = tags
        .artist
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_default();
    (title, artist)
}

fn probe_tags_inner(path: &Path) -> Result<CachedTags, String> {
    let (title, artist) = store::probe_audio_tags(path)?;
    Ok(CachedTags { title, artist })
}

fn cached_tags_for(path: &Path) -> CachedTags {
    {
        let cache = TAG_CACHE.lock().unwrap();
        if let Some(tags) = cache.get(path) {
            return tags.clone();
        }
    }
    match probe_tags_inner(path) {
        Ok(tags) => {
            TAG_CACHE
                .lock()
                .unwrap()
                .insert(path.to_path_buf(), tags.clone());
            tags
        }
        Err(err) => {
            log::debug!("tag probe failed for {}: {err}", path.display());
            CachedTags::default()
        }
    }
}

#[cfg(target_os = "windows")]
fn current_track_http_snapshot() -> current_track_http::CurrentTrackSnapshot {
    let (path, auditioning) = {
        let now = control()
            .now
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        (
            now.now.clone(),
            control().auditioning() || control().audition_preparing.load(Ordering::Relaxed),
        )
    };
    let Some(path) = path else {
        return current_track_http::CurrentTrackSnapshot::empty();
    };
    if auditioning {
        return current_track_http::CurrentTrackSnapshot::empty();
    }
    let tags = cached_tags_for(&path);
    let metadata = session_metadata_for(Some(path.as_path()), &tags);
    let now = control()
        .now
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if now.now.as_ref() != Some(&path) {
        return current_track_http::CurrentTrackSnapshot::empty();
    }
    current_track_http::CurrentTrackSnapshot::from_state(
        Some(metadata),
        control().phase() == Phase::Playing,
        is_paused(),
        control().auditioning() || control().audition_preparing.load(Ordering::Relaxed),
    )
}

#[cfg(target_os = "android")]
#[derive(serde::Serialize)]
struct NotificationTrack {
    title: String,
    artist: String,
    target: Option<playlist_service::TrackTarget>,
    favorite: bool,
}

#[cfg(target_os = "android")]
fn notification_track() -> NotificationTrack {
    let path = control()
        .now
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .now
        .clone();
    let (title, artist) = match path.as_deref() {
        Some(path) => session_metadata_for(Some(path), &cached_tags_for(path)),
        None => session_metadata_for(None, &CachedTags::default()),
    };
    let target = path.and_then(|path| {
        let hash = runtime()
            .data_dir
            .get()
            .and_then(|dir| store_cache::content_hash(dir, &path).ok())
            .or_else(|| runtime().media.content_hash(&path).ok())?;
        Some(playlist_service::TrackTarget {
            path: path.to_string_lossy().into_owned(),
            expected_hash: Some(hash),
        })
    });
    let favorite = target
        .as_ref()
        .and_then(|track| track.expected_hash.as_ref())
        .is_some_and(|hash| {
            playlist_service::existing().is_some_and(|service| {
                service
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .is_favorite(hash)
            })
        });
    NotificationTrack {
        title,
        artist,
        target,
        favorite,
    }
}

#[cfg(test)]
mod session_metadata_tests {
    use super::*;

    #[test]
    fn tagged_title_and_artist() {
        let tags = CachedTags {
            title: Some("My Title".into()),
            artist: Some("The Artist".into()),
        };
        assert_eq!(
            session_metadata_for(Some(Path::new("/music/track.flac")), &tags),
            ("My Title".into(), "The Artist".into())
        );
    }

    #[test]
    fn missing_title_falls_back_to_file_name() {
        let tags = CachedTags {
            title: None,
            artist: Some("The Artist".into()),
        };
        assert_eq!(
            session_metadata_for(Some(Path::new("/music/track.wav")), &tags),
            ("track.wav".into(), "The Artist".into())
        );
    }

    #[test]
    fn without_now_falls_back() {
        let tags = CachedTags {
            title: Some("ignored".into()),
            artist: Some("ignored".into()),
        };
        assert_eq!(
            session_metadata_for(None, &tags),
            ("funkot-player".into(), String::new())
        );
    }

    #[test]
    fn blank_tags_treated_as_absent() {
        let tags = CachedTags {
            title: Some("   ".into()),
            artist: Some("\t".into()),
        };
        assert_eq!(
            session_metadata_for(Some(Path::new("/music/track.wav")), &tags),
            ("track.wav".into(), String::new())
        );
    }

    #[test]
    fn untagged_uses_file_name() {
        assert_eq!(
            session_metadata_for(Some(Path::new("/music/track.wav")), &CachedTags::default()),
            ("track.wav".into(), String::new())
        );
    }
}

pub(crate) fn retire_started_in_flight_in_memory(item: &QueueItem) {
    let mut session = control()
        .session
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    store::retire_revoked(&mut session.in_flight, item);
}

fn retire_started_in_flight(item: &QueueItem) {
    retire_started_in_flight_in_memory(item);
    persist_session();
}

fn record_heard(path: &Path, origin: Option<QueueOrigin>) {
    let Some(data_dir) = runtime().data_dir.get() else {
        log::warn!("record_heard: data directory not resolved yet");
        return;
    };
    let hash = match store_cache::content_hash(data_dir, path) {
        Ok(h) => h,
        Err(e) => {
            log::warn!("record_heard: cannot hash {}: {e}", path.display());
            return;
        }
    };
    record_heard_in(data_dir, &hash, now_ms(), origin, &HISTORY_REVISION);
}

fn record_heard_in(
    data_dir: &Path,
    hash: &str,
    at_ms: u64,
    origin: Option<QueueOrigin>,
    revision: &AtomicU64,
) -> funkot_player_core::history_core::RecordOutcome {
    let _saving = SAVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let outcome = funkot_player_core::history_core::record_heard(
        &funkot_player_core::ports::driven::history::FileHistoryStore,
        data_dir,
        hash,
        at_ms,
        origin,
    );
    if let Some(error) = &outcome.log.error {
        log::warn!("cannot persist play log: {error}");
    }
    if let Some(error) = &outcome.counts.error {
        log::warn!("cannot persist history: {error}");
    }
    if outcome.changed() {
        revision.fetch_add(1, Ordering::Relaxed);
    }
    outcome
}

fn log_manual_plan(render: &Mutex<RenderState>) {
    let plan = {
        let render = render.lock().unwrap_or_else(|e| e.into_inner());
        render.engine.last_manual_plan_diagnostic()
    };
    if let Some(plan) = plan {
        log::info!(
            "manual next plan: reason={}, simple={}, entry={}, start={}",
            plan.reason,
            plan.simple,
            plan.entry,
            plan.start
        );
    } else {
        log::info!("manual next plan: no local plan (head-only or direct navigation)");
    }
}

fn startup_fallback_ready(failed: &mut Option<usize>, event: &EngineEvent) -> bool {
    match event {
        EngineEvent::TrackFailed { index, .. } => {
            *failed = Some(*index);
            false
        }
        EngineEvent::TrackStarted { index, .. } => failed.is_some_and(|old| old != *index),
        EngineEvent::Finished => true,
        _ => false,
    }
}

#[test]
fn failed_first_track_keeps_bulk_work_waiting_until_replacement_starts() {
    let mut failed = None;
    let started = |index| EngineEvent::TrackStarted {
        index,
        path: PathBuf::new(),
        entry_frame_out: 0,
    };
    assert!(!startup_fallback_ready(&mut failed, &started(0)));
    assert!(!startup_fallback_ready(
        &mut failed,
        &EngineEvent::TrackFailed {
            index: 0,
            path: PathBuf::new(),
            message: "decode failed".into(),
        }
    ));
    assert!(!startup_fallback_ready(&mut failed, &started(0)));
    assert!(startup_fallback_ready(&mut failed, &started(1)));
    assert!(startup_fallback_ready(&mut failed, &EngineEvent::Finished));
}

fn events_thread(rx: Receiver<PlaybackEvent>) {
    let mut failed_start = None;
    let playback = runtime()
        .playback
        .get()
        .expect("playback installed before event thread");
    let mut tail = Overflow::<PlaybackEvent, 8>::default().drain();
    let events = std::iter::from_fn(|| {
        if let Some(event) = tail.next().or_else(|| rx.try_recv().ok()) {
            return Some(event);
        }
        {
            // Producers hold this lock through try_send and overflow capture.
            // Check the channel again before detaching the coalesced tail.
            let mut render = playback.render.lock().unwrap_or_else(|e| e.into_inner());
            if let Ok(event) = rx.try_recv() {
                return Some(event);
            }
            tail = render.overflow.drain();
        }
        tail.next().or_else(|| rx.recv().ok())
    });
    for ev in events {
        if let PlaybackEvent::Engine {
            event,
            audition: false,
        } = &ev
        {
            if control().first_track_preparing.load(Ordering::Relaxed)
                && startup_fallback_ready(&mut failed_start, event)
            {
                control()
                    .first_track_preparing
                    .store(false, Ordering::Relaxed);
            }
        }
        match ev {
            PlaybackEvent::Engine {
                event:
                    EngineEvent::TransitionStarted {
                        from,
                        to,
                        entry_frame_out,
                        navigation,
                    },
                audition,
            } => {
                let origin = transition_origin(audition, navigation);
                if origin == Origin::Manual {
                    if let Some(playback) = runtime().playback.get() {
                        log_manual_plan(&playback.render);
                    }
                }
                let Some(effect) = control().apply_event(
                    audition,
                    PlaybackChange::Transition {
                        from,
                        to,
                        origin,
                        entry: entry_frame_out,
                    },
                ) else {
                    continue;
                };
                if effect.changed {
                    service_sync_state();
                    emit_playback_changed();
                }
                if let Some(path) = effect.heard {
                    record_heard(&path, playlist_service::current_queue_origin());
                }
            }
            PlaybackEvent::Engine {
                event:
                    EngineEvent::TrackStarted {
                        index,
                        path,
                        entry_frame_out,
                    },
                audition,
            } => {
                let started_origin = if audition {
                    None
                } else {
                    playlist_service::started(index)
                };
                let Some(effect) = control().apply_event(
                    audition,
                    PlaybackChange::Started {
                        path,
                        entry: entry_frame_out,
                    },
                ) else {
                    continue;
                };
                if effect.changed {
                    service_sync_state();
                    emit_playback_changed();
                }
                if let Some(path) = effect.heard {
                    record_heard(&path, started_origin);
                }
            }
            PlaybackEvent::Engine {
                event:
                    EngineEvent::TrackFailed {
                        index,
                        path,
                        message,
                    },
                audition,
            } => {
                if !audition {
                    playlist_service::failed(index, &message);
                }
                log::warn!("track failed: {} ({message})", path.display());
            }
            PlaybackEvent::Engine {
                event: EngineEvent::Finished,
                audition,
            } => {
                if !audition {
                    playlist_service::finished();
                    if let Some(playback) = runtime().playback.get() {
                        persist_pause_state(&playback.paused);
                    }
                    service_sync_state();
                    emit_playback_changed();
                }
                log::info!("engine reports finished");
            }
            #[cfg(debug_assertions)]
            PlaybackEvent::NextRenderReady {
                unix_ms,
                current_index,
                path,
            } => {
                log::info!(
                    "next render ready: unix_ms={unix_ms} current_index={current_index} next={}",
                    path.display()
                );
            }
            PlaybackEvent::TransitionEnded { audition } => {
                let Some(effect) = control().apply_event(audition, PlaybackChange::TransitionEnded)
                else {
                    continue;
                };
                if let Some((from, to, origin)) = effect.completed {
                    log::info!(
                        "transition: {} -> {} ({})",
                        from.display(),
                        to.display(),
                        origin_label(origin)
                    );
                }
                if effect.changed {
                    service_sync_state();
                    emit_playback_changed();
                }
                if let Some(path) = effect.heard {
                    record_heard(&path, playlist_service::current_queue_origin());
                }
            }
        }
    }
}

#[cfg(test)]
mod stale_audition_event_tests {
    use super::*;

    #[test]
    fn audition_events_while_auditioning_are_kept() {
        assert!(!is_stale_audition_event(true, true));
    }

    #[test]
    // Temporary CT (W1-04): retire when W1-05 covers events_thread across resume.
    fn events_thread_ignores_delayed_audition_end() {
        let c = ControlCore::new();
        c.apply_event(
            false,
            PlaybackChange::Started {
                path: "main".into(),
                entry: 0,
            },
        )
        .unwrap();
        c.park_audition();
        let effect = c
            .apply_event(
                true,
                PlaybackChange::Started {
                    path: "preview".into(),
                    entry: 0,
                },
            )
            .unwrap();
        assert!(effect.changed && effect.heard.is_none());
        c.resume_autodj(&AtomicBool::new(false), || {}, || {});
        assert!(c
            .apply_event(true, PlaybackChange::TransitionEnded)
            .is_none());
        assert_eq!(
            c.now.lock().unwrap().now.as_deref(),
            Some(Path::new("main"))
        );
    }

    #[test]
    fn audition_events_after_resume_are_dropped() {
        assert!(is_stale_audition_event(true, false));
    }

    #[test]
    fn main_engine_events_are_never_stale() {
        assert!(!is_stale_audition_event(false, false));
        assert!(!is_stale_audition_event(false, true));
    }
}

fn log_playback_diagnostics(sample_rate: u32, snapshot: playback_diagnostics::DiagnosticsSnapshot) {
    if let Some(upgrade) = snapshot.upgrade {
        log::info!(
            "playback diagnostics: sample_rate={sample_rate} render_lock_misses={} render_lock_missed_frames={} preview_wait_frames={} preview_upgrades={} playlist_index={} playhead={} preview_frames={} main_callback_frame={}",
            snapshot.render_lock_misses,
            snapshot.render_lock_missed_frames,
            snapshot.preview_wait_frames,
            upgrade.count,
            upgrade.playlist_index,
            upgrade.playhead,
            upgrade.preview_frames,
            upgrade.main_callback_frame,
        );
    } else {
        log::info!(
            "playback diagnostics: sample_rate={sample_rate} render_lock_misses={} render_lock_missed_frames={} preview_wait_frames={} preview_upgrades=0",
            snapshot.render_lock_misses,
            snapshot.render_lock_missed_frames,
            snapshot.preview_wait_frames,
        );
    }
}

fn output_buffer_sizes() -> &'static [cpal::BufferSize] {
    #[cfg(target_os = "android")]
    {
        &[cpal::BufferSize::Fixed(2048), cpal::BufferSize::Default]
    }
    #[cfg(not(target_os = "android"))]
    {
        &[cpal::BufferSize::Default]
    }
}

fn stream_error(kind: cpal::ErrorKind) -> StreamError {
    use cpal::ErrorKind;
    match kind {
        ErrorKind::Xrun => StreamError::Xrun,
        ErrorKind::DeviceChanged => StreamError::DeviceChanged,
        ErrorKind::RealtimeDenied => StreamError::RealtimeDenied,
        ErrorKind::StreamInvalidated => StreamError::StreamInvalidated,
        _ => StreamError::Other,
    }
}

impl funkot_player_core::ports::driven::core_engine::FutureUpdate for RenderState {
    type Token = funkot_core::engine::FutureUpdate;
    type Replacement = funkot_core::engine::PreparedSourceReplacement;
    type Retired = funkot_core::engine::RetiredFuture;
    type Error = funkot_core::engine::FutureUpdateBusy;
    fn begin(&mut self) -> Result<Self::Token, Self::Error> {
        self.engine.begin_future_update()
    }
    fn commit(&mut self, token: Self::Token, prepared: Self::Replacement) -> Self::Retired {
        self.engine.commit_future_update(token, prepared)
    }
    fn abort(&mut self, token: Self::Token) {
        self.engine.abort_future_update(token);
    }
}
impl CoreEngine for RenderState {
    type Events = Vec<EngineEvent>;
    fn current_index(&self) -> Option<usize> {
        self.engine.current_index()
    }
    fn next_ready(&self) -> bool {
        self.engine.next_track_path().is_some()
    }
    fn finished(&self) -> bool {
        self.engine.is_finished()
    }
    fn jump_paused(&mut self) {
        self.engine.request_nav(NavAction::JumpToNextIntro);
    }
    fn stop(&mut self) {
        self.engine.stop();
    }
    fn render(&mut self, out: &mut [f32]) -> usize {
        funkot_player_core::ports::driven::core_engine::active(&mut self.engine, &mut self.audition)
            .render(out)
    }
    fn poll_events(&mut self) -> Self::Events {
        funkot_player_core::ports::driven::core_engine::active(&mut self.engine, &mut self.audition)
            .poll_events()
    }
}

impl NextPlayback for Playback {
    type Render = RenderState;
    fn render(&self) -> &Mutex<RenderState> {
        &self.render
    }
    fn current(&self) -> Option<usize> {
        self.observation
            .read()
            .or_else(|| self.observation.read())
            .and_then(|s| s.current)
    }
    fn paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }
    fn paused_by_user(&self, r: &RenderState) -> bool {
        self.paused_by_user(r)
    }
    /// Stands in for the callback, which does not render while paused.
    fn publish_paused_engine(&self, render: &mut RenderState) {
        for event in render.engine.poll_events() {
            render.send_event(
                &self.event_tx,
                PlaybackEvent::Engine {
                    event,
                    audition: false,
                },
            );
        }
        publish_next_state(&render.engine);
        control().frames_until_transition.store(
            render.engine.frames_until_transition().unwrap_or(u64::MAX),
            Ordering::Relaxed,
        );
        self.publish_engine_observation(&render.engine);
    }

    fn end_transition(&self, r: &mut RenderState) {
        if std::mem::take(&mut r.was_in_transition) {
            r.send_event(
                &self.event_tx,
                PlaybackEvent::TransitionEnded { audition: false },
            );
        }
    }
    fn send_next(&self) -> Result<(), std::sync::mpsc::TrySendError<()>> {
        use std::sync::mpsc::TrySendError;
        self.nav_tx
            .try_send(NavAction::TransitionToNext)
            .map_err(|e| match e {
                TrySendError::Full(_) => TrySendError::Full(()),
                TrySendError::Disconnected(_) => TrySendError::Disconnected(()),
            })
    }
}
impl RenderSource for RenderState {
    type Events = Vec<EngineEvent>;

    fn poll_events(&mut self, frames: usize) -> Self::Events {
        let audition = self.audition.is_some();
        let engine = self.audition.as_mut().unwrap_or(&mut self.engine);
        if !audition {
            control()
                .main_frames
                .fetch_add(frames as u64, Ordering::Relaxed);
            let (next_ready, finished) = publish_next_state(engine);
            control()
                .yield_for_loader
                .store(!next_ready && !finished, Ordering::Relaxed);
            control().frames_until_transition.store(
                engine.frames_until_transition().unwrap_or(u64::MAX),
                Ordering::Relaxed,
            );
        }
        CoreEngine::poll_events(self)
    }

    fn position(&self) -> u64 {
        self.engine.render_frame()
    }

    fn render(&mut self, out: &mut [f32]) -> usize {
        CoreEngine::render(self, out)
    }

    fn main_snapshot(&self) -> Option<engine_observation::EngineSnapshot> {
        self.audition
            .is_none()
            .then(|| engine_observation::EngineSnapshot {
                current: self.engine.current_index(),
                finished: self.engine.is_finished(),
            })
    }
}

#[derive(Clone)]
struct OutputConfig {
    sample_rate: u32,
    render: Arc<Mutex<RenderState>>,
    paused: Arc<AtomicBool>,
    event_tx: SyncSender<PlaybackEvent>,
    observation: Arc<engine_observation::EngineObservation>,
    diagnostics: Arc<playback_diagnostics::PlaybackDiagnostics>,
    err_log: Sender<String>,
    capture: Option<navigation_capture::CaptureSink>,
}

struct CpalOutput {
    stream: cpal::Stream,
    state: audio_power::OutputStreamState,
}

impl AudioOut for CpalOutput {
    type Config = OutputConfig;
    type Error = String;

    fn state(&self) -> audio_power::OutputStreamState {
        self.state
    }

    fn play(&mut self) -> Result<(), String> {
        self.stream.play().map_err(|e| e.to_string())?;
        self.state = audio_power::OutputStreamState::Running;
        Ok(())
    }

    fn pause(&mut self) -> Result<(), String> {
        self.stream.pause().map_err(|e| e.to_string())?;
        self.state = audio_power::OutputStreamState::SuspendedPaused;
        Ok(())
    }

    fn open(config: OutputConfig) -> Result<Self, String> {
        let OutputConfig {
            sample_rate,
            render,
            paused,
            event_tx,
            observation,
            diagnostics,
            err_log,
            capture,
        } = config;
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| "no default output device".to_string())?;
        let supported = device
            .default_output_config()
            .map_err(|e| format!("default_output_config: {e}"))?;
        if supported.channels() != 2 {
            return Err(format!(
                "engine renders interleaved stereo; device wants {} ch",
                supported.channels()
            ));
        }
        if let Some(capture) = &capture {
            let endpoint_id = device
                .id()
                .map_err(|e| format!("output device id: {e}"))?
                .id()
                .to_owned();
            capture
                .open_output_stream(endpoint_id, sample_rate)
                .map_err(|e| format!("navigation capture output-stream receipt: {e}"))?;
        }
        let mut last_err = None;
        let mut opened = None;
        for &buffer_size in output_buffer_sizes() {
            let config = cpal::StreamConfig {
                channels: 2,
                sample_rate,
                buffer_size,
            };
            let render = Arc::clone(&render);
            let paused = Arc::clone(&paused);
            let event_tx = event_tx.clone();
            let observation = Arc::clone(&observation);
            let diagnostics = Arc::clone(&diagnostics);
            let err_log = err_log.clone();
            let capture = capture.clone();
            let mut step = RenderStep::new(
                sample_rate,
                &control().fade,
                Arc::clone(&paused),
                observation,
                Arc::clone(&diagnostics),
            );
            let mut recorder = RenderRecorder {
                core_diagnostics: playback_diagnostics::CoreDiagnosticsPublisher::new(&diagnostics),
                diagnostics,
                capture,
                event_tx,
                first_live_preparation_captured: false,
            };
            match device.build_output_stream(
                config,
                output_guard::guarded(
                    sample_rate,
                    move |out: &mut [f32], info: &cpal::OutputCallbackInfo| {
                        let tick = RenderStep::begin(
                            &control().stream_error_seen,
                            &control().callback_ticks,
                        );
                        recorder.pull_output(&mut step, &render, &paused, out, info, tick.0);
                    },
                ),
                move |e| {
                    let m = format!("stream error: {e}");
                    log::error!("{m}");
                    let _ = err_log.send(m);
                    control().report_stream_error(stream_error(e.kind()));
                },
                None,
            ) {
                Ok(stream) => {
                    log::info!("output stream opened: {sample_rate} Hz, buffer={buffer_size:?}");
                    opened = Some(stream);
                    break;
                }
                Err(e) => {
                    log::warn!("build_output_stream ({buffer_size:?}): {e}");
                    last_err = Some(e);
                }
            }
        }
        let stream = opened.ok_or_else(|| {
            format!(
                "build_output_stream: {}",
                last_err
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| "no supported buffer size".into())
            )
        })?;
        stream.play().map_err(|e| format!("stream.play: {e}"))?;
        Ok(Self {
            stream,
            state: audio_power::OutputStreamState::Running,
        })
    }
}

struct RenderRecorder {
    diagnostics: Arc<playback_diagnostics::PlaybackDiagnostics>,
    capture: Option<navigation_capture::CaptureSink>,
    event_tx: SyncSender<PlaybackEvent>,
    core_diagnostics: playback_diagnostics::CoreDiagnosticsPublisher,
    first_live_preparation_captured: bool,
}

impl RenderRecorder {
    fn pull_output(
        &mut self,
        step: &mut RenderStep<'_>,
        render: &Mutex<RenderState>,
        paused: &AtomicBool,
        out: &mut [f32],
        info: &cpal::OutputCallbackInfo,
        sequence: u64,
    ) {
        let Self {
            diagnostics,
            capture,
            event_tx,
            core_diagnostics,
            first_live_preparation_captured,
        } = self;
        let output_frames = (out.len() / 2) as u64;
        let timestamp = capture.as_ref().map(|_| info.timestamp());
        let record_capture =
            |engine_start, engine_end, paused, audition, render_lock_miss, trace_dropped| {
                if let (Some(capture), Some(timestamp)) = (capture.as_ref(), &timestamp) {
                    capture.record(navigation_capture::CallbackRecord {
                        sequence,
                        callback_qpc_100ns: (timestamp.callback.as_nanos() / 100) as u64,
                        playback_qpc_100ns: (timestamp.playback.as_nanos() / 100) as u64,
                        output_frames,
                        engine_start,
                        engine_end,
                        paused,
                        audition,
                        render_lock_miss,
                        trace_dropped,
                    });
                }
            };
        if navigation_capture::gate_output(capture.as_ref(), out) {
            record_capture(None, None, true, false, false, 0);
            return;
        }
        if !step.pull(render, out, |state, out, result| {
            let requested_pause = result.requested_pause;
            if result.already_silent {
                let frame = state.engine.render_frame();
                record_capture(
                    Some(frame),
                    Some(frame),
                    true,
                    state.audition.is_some(),
                    false,
                    state.engine.navigation_trace_dropped() as u64,
                );
                state.stall.reset_silence();
                control().set_phase(Phase::Paused);
                return;
            }
            let audition = state.audition.is_some();
            let engine_start = result.start;
            let (events, in_transition, render_diagnostics, rendered_silence) = {
                let engine = match state.audition.as_mut() {
                    Some(aud) => aud,
                    None => &mut state.engine,
                };
                let rendered_silence =
                    navigation_capture::finalize_rendered_output(capture.as_ref(), out);
                let events = result.events;
                if !audition {
                    if let Some(capture) = capture.as_ref() {
                        for event in &events {
                            if let EngineEvent::TrackStarted {
                                index,
                                entry_frame_out,
                                ..
                            } = event
                            {
                                capture.source_started(*index, *entry_frame_out, engine_start);
                            }
                        }
                    }
                }
                let in_transition = engine.transition_frames_into().is_some();
                let render_diagnostics = (!audition).then(|| engine.render_diagnostics());
                (events, in_transition, render_diagnostics, rendered_silence)
            };
            #[cfg(debug_assertions)]
            if !audition {
                if let Some(event) = state.next_ready_event() {
                    state.send_event(event_tx, event);
                }
            }
            if let Some(render_diagnostics) = render_diagnostics {
                if let Some(snapshot) = core_diagnostics.observe(
                    playback_diagnostics::RenderDiagnostics {
                        preview_wait_frames: render_diagnostics.preview_wait_frames,
                        preview_upgrades: render_diagnostics.preview_upgrades,
                        last_preview_upgrade: render_diagnostics.last_preview_upgrade.map(|u| {
                            playback_diagnostics::PreviewUpgrade {
                                playlist_index: u.playlist_index,
                                playhead: u.playhead,
                                preview_frames: u.preview_frames,
                            }
                        }),
                    },
                    || control().main_frames.load(Ordering::Relaxed),
                    diagnostics,
                ) {
                    if let (Some(capture), Some(adoption)) =
                        (capture.as_ref(), render_diagnostics.last_preview_upgrade)
                    {
                        capture.preview_upgrade(
                            navigation_capture::CapturedPreviewUpgrade { snapshot, adoption },
                            sequence,
                        );
                    }
                }
            }
            if !audition
                && !*first_live_preparation_captured
                && state.engine.is_first_live_full_ready()
            {
                control()
                    .first_track_preparing
                    .store(false, Ordering::Relaxed);
                if let Some(capture) = capture.as_ref() {
                    if let Some(observation) = state.engine.first_live_replay_observation() {
                        capture.first_live_preparation(observation, sequence);
                    }
                }
                *first_live_preparation_captured = true;
            }
            record_capture(
                Some(engine_start),
                Some(state.engine.render_frame()),
                requested_pause,
                audition,
                false,
                state.engine.navigation_trace_dropped() as u64,
            );
            let phase = if result.finished {
                Phase::Paused
            } else if requested_pause {
                state.stall.reset_silence();
                Phase::Paused
            } else {
                state.stall.observe(output_frames, rendered_silence)
            };
            control().publish_phase(phase, result.finished);

            for event in events {
                state.send_event(event_tx, PlaybackEvent::Engine { event, audition });
            }
            if state.was_in_transition && !in_transition {
                state.send_event(event_tx, PlaybackEvent::TransitionEnded { audition });
            }
            state.was_in_transition = in_transition;
        }) {
            record_capture(None, None, paused.load(Ordering::Relaxed), false, true, 0);
        }
    }
}

// Pass the audio thread its launch inputs and shared state explicitly.
#[allow(clippy::too_many_arguments)]
fn audio_thread(
    paths: Vec<PathBuf>,
    cache_dir: PathBuf,
    data_dir: PathBuf,
    log: Sender<String>,
    queue: SharedQueue,
    initial_paused: bool,
    folder_pos: usize,
    labeling_mode: bool,
) {
    macro_rules! say {
        ($($a:tt)*) => {{ let m = format!($($a)*); log::info!("{m}"); let _ = log.send(m); }};
    }

    let host = cpal::default_host();
    say!("host: {:?}", host.id());

    let device = match host.default_output_device() {
        Some(d) => d,
        None => {
            say!("FAIL: no default output device");
            control().set_phase(Phase::Failed);
            return;
        }
    };
    say!("device: {device}");

    let supported = match device.default_output_config() {
        Ok(c) => c,
        Err(e) => {
            say!("FAIL: default_output_config: {e}");
            control().set_phase(Phase::Failed);
            return;
        }
    };
    say!(
        "config: {} ch, {} Hz, {:?}",
        supported.channels(),
        supported.sample_rate(),
        supported.sample_format()
    );

    if supported.channels() != 2 {
        say!(
            "FAIL: engine renders interleaved stereo; device wants {} ch",
            supported.channels()
        );
        control().set_phase(Phase::Failed);
        return;
    }

    let sample_rate = supported.sample_rate();

    let cache_dir_for_log = cache_dir.clone();
    let playlist_cache = cache_dir_for_log.clone();
    let capture_requested = std::env::var_os("FUNKOT_NAVIGATION_CAPTURE_DIR").is_some();
    let options = EngineOptions {
        output_sample_rate: sample_rate,
        cache_dir,
        head_only_secs: labeling_mode.then_some(LABELING_HEAD_SECS),
        capture_first_live_provenance: capture_requested,
        ..Default::default()
    };

    let queue_for_priority = Arc::clone(&queue);
    let queue_for_reserved = Arc::clone(&queue);
    let reserved_dir = data_dir.clone();
    let folder_gate_cache = cache_dir_for_log.clone();
    let folder_gate_data = data_dir.clone();
    let capture_inputs: Vec<PathBuf> = if capture_requested {
        paths
            .iter()
            .cloned()
            .chain(queue::snapshot(&queue).into_iter().map(|item| item.path))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    } else {
        Vec::new()
    };
    let source = HostSource::new(
        queue,
        DrainPolicy::ContinueFolder {
            tracks: paths,
            pos: folder_pos,
        },
    )
    .skip_folder_entry(Box::new(move |path| {
        let mut audio = None;
        let admission = admit_playback_path(
            path,
            &folder_gate_cache,
            &folder_gate_data,
            ALLOW_NON_FUNKOT.load(Ordering::Relaxed),
            &mut audio,
        );
        (admission == PlaybackAdmission::Rejected, audio)
    }))
    .on_reserved(Box::new(move |item| {
        let analysis = store_cache::content_hash(&reserved_dir, &item.path)
            .ok()
            .and_then(|h| analyzed_cache_entry(&cache_dir_for_log, &h))
            .is_some();
        let analysis = if analysis { "cached" } else { "missing" };
        log::info!(
            "loader: preparing {} (analysis: {analysis})",
            item.path.display()
        );
        let _saving = SAVE_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut session = control()
            .session
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let pending: VecDeque<QueueItem> = queue::pending_snapshot(&queue_for_reserved)
            .into_iter()
            .collect();
        if queue::reserved_item(&queue_for_reserved)
            .is_some_and(|reserved| reserved.entry_id == item.entry_id)
        {
            session.in_flight.push(item.clone());
            if let Err(e) = store::save_queue_and_session(&reserved_dir, &pending, &session) {
                log::warn!("save_queue_and_session({}): {e}", reserved_dir.display());
            }
        } else if item.origin == QueueOrigin::Automatic {
            if let Err(e) = store::save_queue(&reserved_dir, &pending) {
                log::warn!("save_queue({}): {e}", reserved_dir.display());
            }
        }
    }))
    .on_folder_pos(Box::new(|pos| {
        control().folder_pos.store(pos, Ordering::Relaxed);
    }));
    let source_owner = playlist_service::get(&data_dir, &playlist_cache, &queue_for_priority);
    let source = playlist_service::configure(&source_owner, source).into_engine_source();
    let capture_options = options.clone();
    let create_engine = if labeling_mode || capture_requested {
        Engine::new_with_source
    } else {
        Engine::new_forward_only
    };
    let mut engine = match source
        .map_err(|e| format!("supply worker: {e}"))
        .and_then(|source| create_engine(options, Box::new(source)).map_err(|e| e.to_string()))
    {
        Ok(e) => e,
        Err(e) => {
            say!("FAIL: Engine::new_with_source: {e}");
            control().set_phase(Phase::Failed);
            return;
        }
    };
    engine.set_realtime(true);
    let capture = match navigation_capture::start(&mut engine, &capture_options, &capture_inputs) {
        Ok(capture) => capture,
        Err(error) => {
            say!("FAIL: navigation capture preflight: {error}");
            control().set_phase(Phase::Failed);
            return;
        }
    };
    say!("engine created");

    let paused = Arc::new(AtomicBool::new(initial_paused));
    if initial_paused {
        control().record_pause_change(true);
    }
    let nav_tx = engine.nav_sender();
    let observation = Arc::new(engine_observation::EngineObservation::new(
        engine.current_index(),
        engine.is_finished(),
    ));
    let render = Arc::new(Mutex::new(RenderState {
        engine,
        audition: None,
        stall: StallWatch::new(sample_rate),
        was_in_transition: false,
        overflow: Default::default(),
        #[cfg(debug_assertions)]
        ready_after: None,
    }));
    // Bounded, and drained on its own thread rather than by the caller of
    // `player_state` — see `events_thread`. 64 is generous for a channel
    // that only ever carries a handful of events per transition; a full
    // channel is reported via `control().events_dropped`, not blocked on, because this
    // sender lives in the cpal callback.
    //
    // `try_send` itself never blocks, but it is not lock-free either:
    // `events_thread` spends nearly all its time parked in `recv()`, and
    // waking a parked receiver is std's job, done by briefly taking an
    // internal `Mutex<Waker>` inside `sync_channel`. Uncontended (nothing
    // else is fighting over that mutex), that is a cheap userland
    // lock/unlock, and it only happens a few times per transition — a few
    // times a minute at most — which is judged cheap enough for this
    // callback. It is not the same "touches no lock at all" guarantee the
    // rest of the callback holds to; it is a bet that this particular,
    // rare, uncontended lock is fine.
    let (event_tx, event_rx) = mpsc::sync_channel::<PlaybackEvent>(64);
    let _ = runtime().playback.set(Playback {
        paused: Arc::clone(&paused),
        nav_tx,
        render: Arc::clone(&render),
        observation: Arc::clone(&observation),
        event_tx: event_tx.clone(),
        sample_rate,
    });

    let diagnostics = Arc::new(playback_diagnostics::PlaybackDiagnostics::new());
    let mut diagnostics_seen = playback_diagnostics::DiagnosticsSnapshot {
        render_lock_misses: 0,
        render_lock_missed_frames: 0,
        preview_wait_frames: 0,
        upgrade: None,
    };
    log_playback_diagnostics(sample_rate, diagnostics_seen);
    if let Err(e) = std::thread::Builder::new()
        .name("funkot-events".into())
        .spawn(move || events_thread(event_rx))
    {
        log::warn!("spawn funkot-events: {e}");
    }

    let output_config = OutputConfig {
        sample_rate,
        render: Arc::clone(&render),
        paused: Arc::clone(&paused),
        event_tx: event_tx.clone(),
        observation: Arc::clone(&observation),
        diagnostics: Arc::clone(&diagnostics),
        err_log: log.clone(),
        capture: capture.clone(),
    };
    let mut stream = match CpalOutput::open(output_config.clone()) {
        Ok(s) => Some(s),
        Err(e) => {
            say!("FAIL: {e}");
            control().set_phase(Phase::Failed);
            return;
        }
    };
    say!("PLAYING");

    let mut stalled_since: Option<Instant> = None;
    let mut events_dropped_seen = 0u64;
    let mut cb_watch = CallbackWatch::new(control().callback_ticks.load(Ordering::Relaxed));
    let mut reported_lost = false;
    let mut retry_after: Option<Instant> = None;
    let mut wake_seq = stream_wake().current();
    loop {
        let wait_dur = match stream
            .as_ref()
            .map_or(audio_power::OutputStreamState::Running, AudioOut::state)
        {
            audio_power::OutputStreamState::Running => Duration::from_secs(1),
            audio_power::OutputStreamState::SuspendedPaused => Duration::from_secs(60),
        };
        if !(control().dormant_error() || (stream.is_none() && retry_after.is_none())) {
            stream_wake().wait_since(wake_seq, wait_dur);
        }
        wake_seq = stream_wake().current();

        retry_session_save(control(), &data_dir);
        if let Some(service) = playlist_service::existing() {
            playlist_service::retry_progress(&service);
            playlist_service::retry_manual_priority(&service, runtime().playback.get());
        }

        if let Some(snapshot) = diagnostics.read() {
            if snapshot != diagnostics_seen {
                log_playback_diagnostics(sample_rate, snapshot);
                diagnostics_seen = snapshot;
            }
        }

        let disconnected = control().phase() == Phase::Disconnected;
        if disconnected != reported_lost {
            reported_lost = disconnected;
            service_sync_state();
            emit_playback_changed();
        }
        let Some(output) = stream.as_mut() else {
            let ready = retry_after.map(|t| Instant::now() >= t).unwrap_or(true);
            if ready {
                if let Ok(mut state) = render.lock() {
                    state.stall.reset_silence();
                }
                match control().reopen(|| CpalOutput::open(output_config.clone())) {
                    Ok(s) => {
                        cb_watch =
                            CallbackWatch::new(control().callback_ticks.load(Ordering::Relaxed));
                        stream = Some(s);
                        retry_after = None;
                        say!("output device reopened");
                    }
                    Err(e) => {
                        log::warn!("output device reopen failed: {e}");
                        if !reported_lost {
                            reported_lost = true;
                            service_sync_state();
                            emit_playback_changed();
                        }
                        retry_after = Some(Instant::now() + REOPEN_COOLDOWN);
                    }
                }
            }
            let dropped = control().events_dropped.load(Ordering::Relaxed);
            if dropped > events_dropped_seen {
                log::warn!(
                    "dropped {} playback event(s): the events channel (capacity 64) is full",
                    dropped - events_dropped_seen
                );
                events_dropped_seen = dropped;
            }
            continue;
        };

        let is_paused = paused.load(Ordering::Relaxed);
        let want_suspend = control().want_suspend(
            is_paused,
            is_paused && audio_power::fade_finished(&control().fade, &render),
            capture.is_some(),
        );
        let mut resume_failed = false;
        if output.state() == audio_power::OutputStreamState::Running && want_suspend {
            match output.pause() {
                Ok(()) => {
                    control().output_state(output.state());
                    stalled_since = None;
                    log::info!("output stream paused while idle");
                }
                Err(e) => log::warn!("stream.pause: {e}"),
            }
        } else if output.state() == audio_power::OutputStreamState::SuspendedPaused
            && !want_suspend
            && !control().dormant_error()
        {
            match output.play() {
                Ok(()) => {
                    cb_watch = CallbackWatch::new(control().callback_ticks.load(Ordering::Relaxed));
                    control().output_state(output.state());
                    stalled_since = None;
                    log::info!("output stream resumed");
                }
                Err(e) => {
                    log::warn!("stream.play (resume): {e}");
                    resume_failed = true;
                }
            }
        }

        let lost = resume_failed
            || output_lost(
                output.state(),
                &mut cb_watch,
                control().callback_ticks.load(Ordering::Relaxed),
                control().stream_error_seen.is_set(),
            );
        if !lost {
            match (control().phase() == Phase::Stalled, stalled_since) {
                (true, None) => {
                    log::warn!("output has gone silent: the engine has no prepared track ready");
                    stalled_since = Some(Instant::now());
                }
                (false, Some(since)) => {
                    log::info!(
                        "output resumed after {:.1}s of silence",
                        since.elapsed().as_secs_f64()
                    );
                    stalled_since = None;
                }
                _ => {}
            }
        }
        let dropped = control().events_dropped.load(Ordering::Relaxed);
        if dropped > events_dropped_seen {
            log::warn!(
                "dropped {} playback event(s): the events channel (capacity 64) is full",
                dropped - events_dropped_seen
            );
            events_dropped_seen = dropped;
        }
        if lost {
            log::warn!("output stream stopped: reopening");
            // Drop *before* clearing the flag: stream drop joins cpal's worker
            // so the error callback finishes first.
            if let Some(output) = stream.take() {
                output.close();
            }
            control().set_fade_silent(false);
            control().stream_error_seen.clear();
            stalled_since = None;
            // The first attempt is immediate. Only failed attempts cool down.
            retry_after = None;
        }
    }
}

fn is_supported_track(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .map(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "wav" | "mp3" | "flac" | "m4a" | "ogg"
            )
        })
        .unwrap_or(false)
}

#[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
#[derive(Debug, PartialEq, Eq)]
enum ImportDecision {
    Skip,
    CopyTo(PathBuf),
}

#[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
fn classify_import(
    candidate: &Path,
    music_dir: &Path,
    exists: impl Fn(&Path) -> bool,
) -> ImportDecision {
    if !is_supported_track(candidate) {
        return ImportDecision::Skip;
    }
    let Some(file_name) = candidate.file_name().and_then(|n| n.to_str()) else {
        return ImportDecision::Skip;
    };
    let stem = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let ext = Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    let visible_stem = stem.trim_start_matches('.');
    if visible_stem.is_empty() {
        return ImportDecision::Skip;
    }
    let mut n: u32 = 1;
    loop {
        let name = if n == 1 {
            format!("{visible_stem}.{ext}")
        } else {
            format!("{visible_stem} ({n}).{ext}")
        };
        let dest = music_dir.join(&name);
        if !exists(&dest) {
            return ImportDecision::CopyTo(dest);
        }
        n += 1;
    }
}

/// The temp file lives in `dest`'s own parent, not the staging dir:
/// `fs::rename` is only atomic within one filesystem, and `music_dir`
/// (external storage) and the staging dir (`getCacheDir()`, internal
/// storage) are different mounts on Android.
#[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
fn copy_atomic_with(
    src: &Path,
    dest: &Path,
    copy: impl FnOnce(&Path, &Path) -> std::io::Result<u64>,
    rename: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
    remove_tmp: impl FnOnce(&Path),
) -> std::io::Result<()> {
    let Some(parent) = dest.parent() else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "dest has no parent",
        ));
    };
    let tmp = parent.join(".funkot-import.part");
    let result = copy(src, &tmp).and_then(|_bytes| rename(&tmp, dest));
    if result.is_err() {
        remove_tmp(&tmp);
    }
    result
}

#[cfg(any(test, target_os = "android"))]
fn copy_atomic(src: &Path, dest: &Path) -> std::io::Result<()> {
    // Wrapped in closures rather than passed as `std::fs::copy` /
    // `std::fs::rename` directly: a bare generic fn item only monomorphizes
    // to one concrete lifetime, which fails `copy_atomic_with`'s `for<'a>
    // FnOnce(&'a Path, ...)` bound ("implementation of `FnOnce` is not
    // general enough"); a closure lets inference produce the higher-ranked
    // signature instead.
    copy_atomic_with(
        src,
        dest,
        |from, to| std::fs::copy(from, to),
        |from, to| std::fs::rename(from, to),
        |tmp| {
            let _ = std::fs::remove_file(tmp);
        },
    )
}

/// Imports and removes one entry of the staging directory.
///
/// `Import.kt` stages each file as `<id>/<display name>`, so the ID keeps equal
/// display names apart. A plain file is one that an app version before those
/// directories left behind, and its own name is the display name.
#[cfg(any(test, target_os = "android"))]
fn take_staged_import(
    staged: &Path,
    music_dir: &Path,
    has_in_flight: impl FnOnce() -> Result<bool, String>,
    result: &mut ImportResult,
) {
    if staged.extension().and_then(|e| e.to_str()) == Some("part") {
        // A share may have started after the caller's own check. Its copy is
        // counted before its `.part` exists and IDs are never reused, so a
        // zero count read here, after the `.part` was listed, means that
        // nothing will write to it again.
        if result.in_flight {
            return;
        }
        match has_in_flight() {
            Ok(true) => result.in_flight = true,
            Ok(false) => remove_staged_import(staged),
            Err(e) => log::warn!("keeping {}: {e}", staged.display()),
        }
        return;
    }
    let files = if staged.is_dir() {
        match std::fs::read_dir(staged)
            .and_then(|entries| entries.map(|e| e.map(|e| e.path())).collect())
        {
            Ok(files) => files,
            Err(e) => {
                result.failed += 1;
                log::warn!("cannot read staged import {}: {e}", staged.display());
                return;
            }
        }
    } else {
        vec![staged.to_path_buf()]
    };
    for file in files {
        match classify_import(&file, music_dir, |p| p.exists()) {
            ImportDecision::Skip => result.skipped += 1,
            ImportDecision::CopyTo(dest) => match copy_atomic(&file, &dest) {
                Ok(()) => result.tracks += 1,
                Err(e) => {
                    result.failed += 1;
                    log::warn!(
                        "cannot import {} to {}: {e}",
                        file.display(),
                        dest.display()
                    );
                }
            },
        }
    }
    remove_staged_import(staged);
}

#[cfg(any(test, target_os = "android"))]
fn remove_staged_import(staged: &Path) {
    let removed = if staged.is_dir() {
        std::fs::remove_dir_all(staged)
    } else {
        std::fs::remove_file(staged)
    };
    if let Err(e) = removed {
        if e.kind() != std::io::ErrorKind::NotFound {
            log::warn!("cannot remove staged import {}: {e}", staged.display());
        }
    }
}

#[cfg(test)]
mod import_tests {
    use super::*;

    fn stage(staging: &Path, id: &str, name: &str, bytes: &[u8]) -> PathBuf {
        let dir = staging.join(id);
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join(name), bytes).unwrap();
        dir
    }

    #[test]
    fn staged_files_with_the_same_display_name_are_all_imported() {
        let staging = tempfile::tempdir().unwrap();
        let music = tempfile::tempdir().unwrap();
        let first = stage(staging.path(), "id-1", "01.mp3", b"first");
        let second = stage(staging.path(), "id-2", "01.mp3", b"second");
        // Staged by an app version before per-file directories.
        let legacy = staging.path().join("01.mp3");
        std::fs::write(&legacy, b"legacy").unwrap();
        let photo = stage(staging.path(), "id-3", "photo.jpg", b"photo");

        let mut result = ImportResult::default();
        for staged in [&first, &second, &legacy, &photo] {
            take_staged_import(staged, music.path(), || Ok(false), &mut result);
        }

        assert_eq!((result.tracks, result.skipped, result.failed), (3, 1, 0));
        let read = |name: &str| std::fs::read(music.path().join(name)).unwrap();
        assert_eq!(read("01.mp3"), b"first");
        assert_eq!(read("01 (2).mp3"), b"second");
        assert_eq!(read("01 (3).mp3"), b"legacy");
        assert_eq!(std::fs::read_dir(staging.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_part_is_removed_only_when_no_copy_runs_after_it_was_listed() {
        let staging = tempfile::tempdir().unwrap();
        let music = tempfile::tempdir().unwrap();
        let part = stage(staging.path(), "id.part", "01.mp3", b"half");

        // The share started after the scan's own check said nothing runs.
        let mut result = ImportResult::default();
        take_staged_import(&part, music.path(), || Ok(true), &mut result);
        assert!(part.join("01.mp3").exists());
        assert!(result.in_flight, "the frontend must look again");

        take_staged_import(&part, music.path(), || Ok(false), &mut result);
        assert!(part.exists(), "a copy was running during this scan");

        let mut result = ImportResult::default();
        take_staged_import(&part, music.path(), || Err("jni".into()), &mut result);
        assert!(part.exists());

        let legacy = staging.path().join("02.mp3.part");
        std::fs::write(&legacy, b"half").unwrap();
        for abandoned in [&part, &legacy] {
            take_staged_import(abandoned, music.path(), || Ok(false), &mut result);
            assert!(!abandoned.exists());
        }
        assert_eq!((result.tracks, result.skipped, result.failed), (0, 0, 0));
        assert!(!result.in_flight);
    }

    #[test]
    fn classify_import_skips_an_unsupported_extension() {
        let music_dir = Path::new("/music");
        let decision = classify_import(Path::new("/cache/photo.jpg"), music_dir, |_| false);
        assert_eq!(decision, ImportDecision::Skip);
    }

    #[test]
    fn classify_import_avoids_overwriting_an_existing_file() {
        let music_dir = Path::new("/music");
        let decision = classify_import(Path::new("/cache/song.mp3"), music_dir, |p| {
            p == Path::new("/music/song.mp3")
        });
        assert_eq!(
            decision,
            ImportDecision::CopyTo(PathBuf::from("/music/song (2).mp3"))
        );
    }

    #[test]
    fn classify_import_keeps_counting_up_past_the_first_collision() {
        let music_dir = Path::new("/music");
        let decision = classify_import(Path::new("/cache/song.mp3"), music_dir, |p| {
            p == Path::new("/music/song.mp3") || p == Path::new("/music/song (2).mp3")
        });
        assert_eq!(
            decision,
            ImportDecision::CopyTo(PathBuf::from("/music/song (3).mp3"))
        );
    }

    #[test]
    fn classify_import_keeps_the_destination_inside_music_dir() {
        let music_dir = Path::new("/music");
        let decision = classify_import(Path::new("../../etc/song.mp3"), music_dir, |_| false);
        assert_eq!(
            decision,
            ImportDecision::CopyTo(PathBuf::from("/music/song.mp3"))
        );
    }

    #[test]
    fn classify_import_strips_a_leading_dot() {
        let music_dir = Path::new("/music");
        let decision = classify_import(Path::new("/cache/.hidden.mp3"), music_dir, |_| false);
        assert_eq!(
            decision,
            ImportDecision::CopyTo(PathBuf::from("/music/hidden.mp3"))
        );
    }

    #[test]
    fn classify_import_accepts_an_uppercase_extension() {
        let music_dir = Path::new("/music");
        let decision = classify_import(Path::new("/cache/SONG.MP3"), music_dir, |_| false);
        assert_eq!(
            decision,
            ImportDecision::CopyTo(PathBuf::from("/music/SONG.MP3"))
        );
    }

    #[test]
    fn classify_import_skips_a_bare_dotfile_extension() {
        let music_dir = Path::new("/music");
        let decision = classify_import(Path::new("/cache/.mp3"), music_dir, |_| false);
        assert_eq!(decision, ImportDecision::Skip);
    }

    #[test]
    fn classify_import_skips_paths_with_no_file_name() {
        let music_dir = Path::new("/music");
        assert_eq!(
            classify_import(Path::new("/"), music_dir, |_| false),
            ImportDecision::Skip
        );
        assert_eq!(
            classify_import(Path::new(".."), music_dir, |_| false),
            ImportDecision::Skip
        );
    }

    #[test]
    fn copy_atomic_with_removes_the_temp_file_on_copy_failure() {
        let removed = std::cell::Cell::new(None);
        let result = copy_atomic_with(
            Path::new("/staging/song.mp3"),
            Path::new("/music/song.mp3"),
            |_from, _to| Err(std::io::Error::other("boom")),
            |_from, _to| Ok(()),
            |tmp| removed.set(Some(tmp.to_path_buf())),
        );
        assert!(result.is_err());
        assert_eq!(
            removed.into_inner(),
            Some(PathBuf::from("/music/.funkot-import.part"))
        );
    }

    #[test]
    fn copy_atomic_with_removes_the_temp_file_on_rename_failure() {
        let removed = std::cell::Cell::new(None);
        let result = copy_atomic_with(
            Path::new("/staging/song.mp3"),
            Path::new("/music/song.mp3"),
            |_from, _to| Ok(0),
            |_from, _to| Err(std::io::Error::other("boom")),
            |tmp| removed.set(Some(tmp.to_path_buf())),
        );
        assert!(result.is_err());
        assert_eq!(
            removed.into_inner(),
            Some(PathBuf::from("/music/.funkot-import.part"))
        );
    }

    #[test]
    fn copy_atomic_with_leaves_the_temp_file_alone_on_success() {
        let removed = std::cell::Cell::new(false);
        let result = copy_atomic_with(
            Path::new("/staging/song.mp3"),
            Path::new("/music/song.mp3"),
            |_from, _to| Ok(0),
            |_from, _to| Ok(()),
            |_tmp| removed.set(true),
        );
        assert!(result.is_ok());
        assert!(!removed.get());
    }
}

/// Symlinks are never followed: `DirEntry::file_type()` reports the link
/// itself rather than its target, so symlink cycles cannot occur.
struct NativeMedia;
impl CoreMedia for NativeMedia {
    type Audio = funkot_core::decode::AudioBuffer;
    type Analysis = funkot_core::TrackAnalysis;
    type Error = funkot_core::Error;
    fn content_hash(&self, path: &Path) -> funkot_core::Result<String> {
        funkot_core::cache::content_hash(path)
    }
    fn decode_file(&self, path: &Path) -> funkot_core::Result<Self::Audio> {
        funkot_core::decode::decode_file(path)
    }
    fn decode_file_unless(
        &self,
        path: &Path,
        cancel: &dyn Fn() -> bool,
    ) -> funkot_core::Result<Option<Self::Audio>> {
        funkot_core::decode::decode_file_unless(path, cancel)
    }
    fn purge_auto(&self, cache: &Path) -> funkot_core::Result<()> {
        funkot_core::cache::purge_auto(cache).map(|_| ())
    }
    fn fill_missing(
        &self,
        path: &Path,
        cache: &Path,
        audio: &Self::Audio,
    ) -> funkot_core::Result<(Self::Analysis, bool)> {
        funkot_core::cache::fill_missing(path, cache, audio)
    }
    fn edit_bars(
        &self,
        cache: &Path,
        hash: &str,
        intro: Option<u32>,
        outro: Option<u32>,
        manual: bool,
    ) -> funkot_core::Result<Self::Analysis> {
        funkot_core::cache::edit_bars(cache, hash, intro, outro, manual)
    }
}
impl MediaFiles for NativeMedia {
    fn list(&self, dir: &Path) -> std::io::Result<Listing> {
        let mut files = Vec::new();
        let mut complete = true;
        scan_tracks_into(std::fs::read_dir(dir)?, &mut files, &mut complete);
        files.sort();
        Ok(Listing { files, complete })
    }
    fn is_file(&self, path: &Path) -> std::io::Result<bool> {
        Ok(path.metadata()?.is_file())
    }
    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        std::fs::read(path)
    }
}
fn scan_tracks(dir: &Path) -> Result<(Vec<PathBuf>, bool), String> {
    let listing = funkot_player_core::library_core::scan_tracks(&runtime().media, dir)?;
    Ok((listing.files, listing.complete))
}

fn scan_tracks_into(entries: std::fs::ReadDir, paths: &mut Vec<PathBuf>, complete: &mut bool) {
    for entry_result in entries {
        let entry = match entry_result {
            Ok(e) => e,
            Err(_) => {
                *complete = false;
                continue;
            }
        };
        let is_dotted = entry
            .file_name()
            .to_str()
            .map(|s| s.starts_with('.'))
            .unwrap_or(false);
        if is_dotted {
            continue;
        }
        let file_type = match entry.file_type() {
            Ok(ft) => ft,
            Err(_) => {
                *complete = false;
                continue;
            }
        };
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        if file_type.is_dir() {
            match std::fs::read_dir(&path) {
                Ok(sub_entries) => scan_tracks_into(sub_entries, paths, complete),
                Err(e) => {
                    log::warn!("cannot read {}: {e}", path.display());
                    *complete = false;
                }
            }
        } else if file_type.is_file() && is_supported_track(&path) {
            paths.push(path);
        }
    }
}

fn ensure_tracks_available(paths: &[PathBuf], dir: &Path) -> Result<(), String> {
    if paths.is_empty() {
        return Err(format!("need >= 1 track in {}, found 0", dir.display()));
    }
    Ok(())
}

fn start_impl(
    music_dir: &str,
    cache_dir: &str,
    app: &tauri::AppHandle,
    state: &AppState,
    initial_paused: bool,
) -> Result<String, String> {
    let mut started = control().begin_start()?;

    if resolve_dirs(app)?.music_dir_needed {
        return Err("music_dir_needed".into());
    }

    let dir = PathBuf::from(music_dir);
    let (paths, _complete): (Vec<PathBuf>, bool) = scan_tracks(&dir)?;

    if !playlist_service::existing()
        .is_some_and(|s| s.lock().unwrap_or_else(|e| e.into_inner()).has_playlist())
    {
        ensure_tracks_available(&paths, &dir)?;
    }

    let (tx, rx) = mpsc::channel();
    *state.log_rx.lock().unwrap() = Some(rx);
    let found = format!("{} tracks", paths.len());
    let cache = PathBuf::from(cache_dir);
    let data = PathBuf::from(resolve_dirs(app)?.data_dir);
    let _ = runtime().data_dir.set(data.clone());
    let _prestart = playlist_service::lock_prestart_queue();
    let source_owner = playlist_service::get(&data, &cache, &state.queue);
    let restored = source_owner
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .restore_saved_queue()
        .map_err(|error| error.message)?;
    drop(_prestart);
    ALLOW_NON_FUNKOT.store(restored.settings.allow_non_funkot, Ordering::Relaxed);
    let labeling_mode = effective_labeling_mode(restored.settings.labeling_mode);
    let session = restored.session;
    let folder_pos = restored.folder_pos.unwrap_or_else(|| {
        store::restored_folder_pos(
            &paths,
            session
                .in_flight
                .iter()
                .rev()
                .find(|item| item.origin == QueueOrigin::Automatic)
                .map(|item| item.path.as_path()),
        )
    });
    let queue = Arc::clone(&state.queue);

    control()
        .first_track_preparing
        .store(!labeling_mode, Ordering::Relaxed);
    control().set_phase(Phase::Starting);
    control().yield_for_loader.store(true, Ordering::Relaxed);

    control().folder_len.store(paths.len(), Ordering::Relaxed);
    control().folder_pos.store(folder_pos, Ordering::Relaxed);
    if let Err(e) = std::thread::Builder::new()
        .name("funkot-audio".into())
        .spawn(move || {
            audio_thread(
                paths,
                cache,
                data,
                tx,
                queue,
                initial_paused,
                folder_pos,
                labeling_mode,
            )
        })
    {
        control().set_phase(Phase::Idle);
        control().yield_for_loader.store(false, Ordering::Relaxed);
        return Err(format!("spawn audio thread: {e}"));
    }

    service_set_running(true);
    stream_wake().notify();
    emit_playback_changed();

    *started = true;
    Ok(found)
}

#[tauri::command]
fn start(
    music_dir: String,
    cache_dir: String,
    app: tauri::AppHandle,
    state: tauri::State<AppState>,
) -> Result<String, String> {
    start_impl(&music_dir, &cache_dir, &app, &state, false)
}

const PLAYBACK_READY_TIMEOUT: Duration = Duration::from_secs(30);

fn wait_for_playback() -> Result<&'static Playback, String> {
    let deadline = Instant::now() + PLAYBACK_READY_TIMEOUT;
    loop {
        if let Some(p) = runtime().playback.get() {
            return Ok(p);
        }
        if Instant::now() >= deadline {
            return Err("timed out waiting for playback to become ready".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn fast_forward_audition(engine: &mut Engine, from: &PreparedTrack, bar_frames: f64) {
    let preroll = (8.0 * bar_frames).round() as u64;
    let target = from.outro_start_out.saturating_sub(preroll);
    let start_ph = from.first_downbeat_out.min(target);
    let mut remaining = target.saturating_sub(start_ph);
    let mut buf = vec![0.0f32; 65_536 * 2];
    while remaining > 0 {
        let chunk_frames = remaining.min(65_536) as usize;
        let written = engine.render(&mut buf[..chunk_frames * 2]);
        let _ = engine.poll_events();
        if written == 0 {
            break;
        }
        remaining = remaining.saturating_sub(written as u64);
    }
}

fn build_audition_engine(
    from_path: &Path,
    to_path: &Path,
    cache_dir: &Path,
    sample_rate: u32,
) -> Result<Engine, String> {
    let options = EngineOptions {
        output_sample_rate: sample_rate,
        cache_dir: cache_dir.to_path_buf(),
        ..Default::default()
    };

    let paths = vec![from_path.to_path_buf(), to_path.to_path_buf()];
    let prepared = prepare_tracks_parallel(&options, &paths, 0)
        .map_err(|e| format!("prepare audition tracks: {e}"))?;
    if prepared.len() != 2 {
        return Err(format!(
            "expected 2 prepared tracks, got {}",
            prepared.len()
        ));
    }
    let from = prepared[0].clone();
    let bar_frames = options.bar_frames();

    let mut engine = Engine::from_prepared(options, prepared)
        .map_err(|e| format!("audition Engine::from_prepared: {e}"))?;
    engine.set_realtime(false);
    fast_forward_audition(&mut engine, &from, bar_frames);
    engine.set_realtime(true);
    Ok(engine)
}

fn install_audition(engine: Engine) -> Result<(), String> {
    let playback = runtime().playback.get().ok_or("not playing")?;
    control().park_audition();
    let in_transition = engine.transition_frames_into().is_some();
    let previous = {
        let mut state = playback
            .render
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let previous = state.audition.take();
        state.audition = Some(engine);
        state.was_in_transition = in_transition;
        state.stall.reset_silence();
        previous
    };
    drop(previous);
    playback.paused.store(false, Ordering::Relaxed);
    service_sync_state();
    stream_wake().notify();
    emit_playback_changed();
    Ok(())
}

#[tauri::command]
fn audition_transition(
    from_path: String,
    to_path: String,
    music_dir: String,
    cache_dir: String,
    app: tauri::AppHandle,
    state: tauri::State<AppState>,
) -> Result<(), String> {
    runtime().audition_transition(from_path, to_path, music_dir, cache_dir, app, state)
}

impl AppRuntime {
    fn audition_transition(
        &self,
        from_path: String,
        to_path: String,
        music_dir: String,
        cache_dir: String,
        app: tauri::AppHandle,
        state: tauri::State<AppState>,
    ) -> Result<(), String> {
        let from = PathBuf::from(&from_path);
        let to = PathBuf::from(&to_path);
        if !self.media.is_file(&from).unwrap_or(false) {
            return Err(format!("from track not found: {from_path}"));
        }
        if !self.media.is_file(&to).unwrap_or(false) {
            return Err(format!("to track not found: {to_path}"));
        }
        let transport = self.core.try_audition_lock()?;

        let cold_start = self.playback.get().is_none();
        if cold_start {
            match start_impl(&music_dir, &cache_dir, &app, &state, true) {
                Ok(_) => {}
                Err(e) if e == ALREADY_STARTED => {}
                Err(e) => return Err(e),
            }
            wait_for_playback()?;
        }
        let playback = self.playback.get().ok_or("not playing")?;
        {
            let mut session = self
                .core
                .audition_session
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            session.pair = Some((from.clone(), to.clone()));
        }
        let sample_rate = playback.sample_rate;
        self.core.prepare_audition(
            transport,
            &playback.paused,
            || build_audition_engine(&from, &to, Path::new(&cache_dir), sample_rate),
            install_audition,
        )
    }
}

#[tauri::command]
fn resume_autodj() -> Result<(), String> {
    runtime().resume_autodj()
}

impl AppRuntime {
    fn resume_autodj(&self) -> Result<(), String> {
        let _audition = self.core.try_audition_lock()?;
        let playback = self.playback.get().ok_or("not playing")?;
        if !self.core.auditioning() {
            return Err("no audition".into());
        }
        self.core.resume_autodj(
            &playback.paused,
            || {
                let previous = {
                    let mut state = playback
                        .render
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    let previous = state.audition.take();
                    state.was_in_transition = state.engine.transition_frames_into().is_some();
                    state.stall.reset_silence();
                    previous
                };
                drop(previous);
            },
            || {
                service_sync_state();
                emit_playback_changed();
            },
        );
        persist_session();
        Ok(())
    }
}

#[tauri::command]
fn audition_again(
    music_dir: String,
    cache_dir: String,
    app: tauri::AppHandle,
    state: tauri::State<AppState>,
) -> Result<(), String> {
    runtime().audition_again(music_dir, cache_dir, app, state)
}

impl AppRuntime {
    fn audition_again(
        &self,
        music_dir: String,
        cache_dir: String,
        app: tauri::AppHandle,
        state: tauri::State<AppState>,
    ) -> Result<(), String> {
        let (from, to) = {
            let session = self
                .core
                .audition_session
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            session
                .pair
                .clone()
                .ok_or_else(|| "no audition pair to replay".to_string())?
        };
        self.audition_transition(
            from.to_string_lossy().into_owned(),
            to.to_string_lossy().into_owned(),
            music_dir,
            cache_dir,
            app,
            state,
        )
    }
}

#[tauri::command]
fn poll_log(state: tauri::State<AppState>) -> Vec<String> {
    let mut lines = state.lines.lock().unwrap();
    if let Some(rx) = state.log_rx.lock().unwrap().as_ref() {
        while let Ok(line) = rx.try_recv() {
            lines.push(line);
        }
    }
    lines.clone()
}

#[tauri::command]
fn toggle_pause() -> Result<bool, String> {
    runtime().toggle_pause()
}

impl AppRuntime {
    fn toggle_pause(&self) -> Result<bool, String> {
        let _audition = self.core.try_audition_lock()?;
        ensure_pause_allowed(
            self.core.auditioning(),
            self.core.audition_preparing.load(Ordering::Relaxed),
        )?;
        let playback = self.playback.get().ok_or("not playing")?;
        let now_paused = flip_paused(&playback.paused);
        service_sync_state();
        emit_playback_changed();
        Ok(now_paused)
    }
}

#[tauri::command]
fn skip_next() -> Result<(), String> {
    request_skip_next()
}

#[tauri::command]
fn is_paused() -> bool {
    runtime()
        .playback
        .get()
        .is_some_and(|p| control().listener_paused(&p.paused))
}

#[derive(serde::Serialize, Clone)]
struct TransitionInfo {
    from: String,
    to: String,
    automatic: bool,
    seconds_ago: f64,
}

#[derive(serde::Serialize, Clone)]
struct PlayerState {
    phase: &'static str,
    save_error: Option<String>,
    paused: bool,
    now_playing: Option<String>,
    previous: Option<String>,
    last_transition: Option<TransitionInfo>,
    auditioning: bool,
    audition_from: Option<String>,
    audition_to: Option<String>,
    position_secs: Option<f64>,
    duration_secs: Option<f64>,
    history_revision: u64,
    playback_started_frames: Option<u64>,
}

fn audition_display_title(path: &Path) -> String {
    let tags = cached_tags_for(path);
    session_metadata_for(Some(path), &tags).0
}

fn played_duration_for(app: &tauri::AppHandle, now: &Path) -> Option<f64> {
    {
        let memo = runtime().played_duration.lock().unwrap();
        if let Some((path, secs)) = memo.as_ref() {
            if path == now {
                return *secs;
            }
        }
    }
    let dirs = resolve_dirs(app).ok()?;
    let cache_dir = PathBuf::from(dirs.cache_dir);
    let secs = store_cache::content_hash(Path::new(&dirs.data_dir), now)
        .ok()
        .and_then(|h| analyzed_cache_entry(&cache_dir, &h))
        .and_then(|a| mix_duration::TrackTiming::from_analysis(&a, &EngineOptions::default()))
        .map(|timing| timing.full);
    *runtime().played_duration.lock().unwrap() = Some((now.to_path_buf(), secs));
    secs
}

fn track_position_secs(rendered: u64, started: u64, entry: u64, sample_rate: u32) -> Option<f64> {
    if sample_rate == 0 {
        return None;
    }
    Some((entry as f64 + rendered.saturating_sub(started) as f64) / sample_rate as f64)
}

#[tauri::command]
fn player_state(app: tauri::AppHandle) -> PlayerState {
    runtime().player_state(app)
}

impl AppRuntime {
    fn player_state(&self, app: tauri::AppHandle) -> PlayerState {
        let (now_playing, previous, last_transition, now_started_frames, now_entry_frame_out) = {
            let now = self.core.now.lock().unwrap();
            (
                now.now.clone(),
                now.previous.clone(),
                now.last_transition.as_ref().map(|t| TransitionInfo {
                    from: path_str(&t.from),
                    to: path_str(&t.to),
                    automatic: t.origin == Origin::Automatic,
                    seconds_ago: t.at.elapsed().as_secs_f64(),
                }),
                now.now_started_frames,
                now.now_entry_frame_out,
            )
        };
        let pair = {
            let session = self
                .core
                .audition_session
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            session.pair.clone()
        };
        let (audition_from, audition_to) = match pair.as_ref() {
            Some((from, to)) => (
                Some(audition_display_title(from)),
                Some(audition_display_title(to)),
            ),
            None => (None, None),
        };
        let auditioning =
            self.core.auditioning() || self.core.audition_preparing.load(Ordering::Relaxed);
        let (position_secs, duration_secs) = if auditioning {
            (None, None)
        } else {
            match (now_playing.as_ref(), now_started_frames) {
                (Some(path), Some(started)) => {
                    let position = self.playback.get().and_then(|p| {
                        track_position_secs(
                            self.core.main_frames.load(Ordering::Relaxed),
                            started,
                            now_entry_frame_out,
                            p.sample_rate,
                        )
                    });
                    let duration = played_duration_for(&app, path);
                    (position, duration)
                }
                _ => (None, None),
            }
        };
        PlayerState {
            phase: self.core.phase().as_str(),
            save_error: self.core.progress_save().failure,
            paused: is_paused(),
            now_playing: now_playing.as_deref().map(path_str),
            previous: previous.as_deref().map(path_str),
            last_transition,
            auditioning,
            audition_from,
            audition_to,
            position_secs,
            duration_secs,
            history_revision: HISTORY_REVISION.load(Ordering::Relaxed),
            playback_started_frames: now_started_frames,
        }
    }
}

#[derive(serde::Serialize, Clone)]
struct FlagResult {
    from_title: String,
    to_title: String,
    count: u32,
}

/// Record `NowTracker::last_transition` into `flags.json`. Playback is
/// untouched: no nav, pause, or engine call.
///
/// `record_undo` is true for the in-app button (toast 取消). The notification
/// path passes false so a background ⚑ cannot steal the toast's undo target.
fn flag_last_transition_impl(data_dir: &Path, record_undo: bool) -> Result<FlagResult, String> {
    let (from, to) = {
        let now = control().now.lock().unwrap();
        let t = now
            .last_transition
            .as_ref()
            .ok_or_else(|| "no transition to flag".to_string())?;
        (t.from.clone(), t.to.clone())
    };

    let from_hash = store_cache::content_hash(data_dir, &from)
        .map_err(|e| format!("cannot hash {}: {e}", from.display()))?;
    let to_hash = store_cache::content_hash(data_dir, &to)
        .map_err(|e| format!("cannot hash {}: {e}", to.display()))?;

    let from_title = {
        let tags = cached_tags_for(&from);
        session_metadata_for(Some(from.as_path()), &tags).0
    };
    let to_title = {
        let tags = cached_tags_for(&to);
        session_metadata_for(Some(to.as_path()), &tags).0
    };

    let key = store::flag_key(&from_hash, &to_hash);

    let count = {
        let _saving = SAVE_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // Read both stores before changing either, so an unreadable one
        // leaves the other as it was.
        let mut flags =
            store::try_load_flags(data_dir).map_err(|e| format!("cannot read flags: {e}"))?;
        let mut dismissed = store::try_load_dismissed(data_dir)
            .map_err(|e| format!("cannot read dismissed: {e}"))?;
        let entry = flags.entry(key.clone()).or_insert(store::TransitionFlag {
            count: 0,
            last_flagged_ms: 0,
        });
        entry.count = entry.count.saturating_add(1);
        entry.last_flagged_ms = now_ms();
        let count = entry.count;
        store::save_flags(data_dir, &flags).map_err(|e| format!("cannot persist flags: {e}"))?;
        dismissed.remove(&store::dismiss_key(&from_hash, "outgoing"));
        dismissed.remove(&store::dismiss_key(&to_hash, "incoming"));
        store::save_dismissed(data_dir, &dismissed)
            .map_err(|e| format!("cannot persist dismissed: {e}"))?;
        if record_undo {
            *LAST_FLAG_UNDO
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(key);
        }
        count
    };

    Ok(FlagResult {
        from_title,
        to_title,
        count,
    })
}

#[tauri::command]
fn flag_last_transition(app: tauri::AppHandle) -> Result<FlagResult, String> {
    let dirs = resolve_dirs(&app)?;
    flag_last_transition_impl(Path::new(&dirs.data_dir), true)
}

#[tauri::command]
fn list_flagged_tracks(app: tauri::AppHandle) -> Result<Vec<store::FlaggedTrackRow>, String> {
    let dirs = resolve_dirs(&app)?;
    let data_dir = PathBuf::from(&dirs.data_dir);
    let music_dir = PathBuf::from(&dirs.music_dir);
    let cache_dir = PathBuf::from(&dirs.cache_dir);

    let (flags, dismissed) = {
        let _saving = SAVE_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        (
            store::try_load_flags(&data_dir).map_err(|e| format!("cannot read flags: {e}"))?,
            store::try_load_dismissed(&data_dir)
                .map_err(|e| format!("cannot read dismissed: {e}"))?,
        )
    };

    let paths: Vec<PathBuf> = if dirs.music_dir_needed {
        Vec::new()
    } else {
        scan_tracks(&music_dir)?.0
    };
    let overrides = store::load_overrides(&data_dir);
    let labels = store::load_labels(&data_dir);
    let history = store::load_history(&data_dir);

    let mut meta_by_hash = std::collections::BTreeMap::new();
    for path in &paths {
        let Ok(hash) = store_cache::content_hash(&data_dir, path) else {
            continue;
        };
        let row = track_row(
            path,
            &cache_dir,
            &overrides,
            &labels,
            &history,
            Some(&hash),
            None,
        );
        meta_by_hash.insert(
            hash,
            store::FlagTrackMeta {
                title: row.title,
                artist: row.artist,
                intro_low_confidence: row.intro_low_confidence,
                outro_low_confidence: row.outro_low_confidence,
                path: Some(row.path),
                intro_bars: row.intro_bars,
                outro_structure_bars: row.outro_structure_bars,
                outro_bars: row.outro_bars,
                intro_manual: row.intro_manual,
                outro_manual: row.outro_manual,
                analyzed: row.analyzed,
            },
        );
    }

    Ok(store::aggregate_flags(&flags, &meta_by_hash, &dismissed))
}

#[tauri::command]
fn dismiss_flags(app: tauri::AppHandle, track_hash: String, role: String) -> Result<u32, String> {
    let dirs = resolve_dirs(&app)?;
    let data_dir = PathBuf::from(&dirs.data_dir);

    if role != "outgoing" && role != "incoming" {
        return Ok(0);
    }

    let _saving = SAVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut dismissed =
        store::try_load_dismissed(&data_dir).map_err(|e| format!("cannot read dismissed: {e}"))?;
    let key = store::dismiss_key(&track_hash, &role);
    if !dismissed.insert(key.clone()) {
        return Ok(0);
    }
    store::save_dismissed(&data_dir, &dismissed)
        .map_err(|e| format!("cannot persist dismissed: {e}"))?;
    *LAST_DISMISS_UNDO
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(key);
    Ok(1)
}

#[tauri::command]
fn undo_last_dismiss(app: tauri::AppHandle) -> Result<(), String> {
    let dirs = resolve_dirs(&app)?;
    let data_dir = PathBuf::from(&dirs.data_dir);

    let _saving = SAVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let key = {
        let slot = LAST_DISMISS_UNDO
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        slot.clone().ok_or_else(|| "nothing to undo".to_string())?
    };

    let mut dismissed =
        store::try_load_dismissed(&data_dir).map_err(|e| format!("cannot read dismissed: {e}"))?;
    dismissed.remove(&key);
    store::save_dismissed(&data_dir, &dismissed)
        .map_err(|e| format!("cannot persist dismissed: {e}"))?;
    *LAST_DISMISS_UNDO
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    Ok(())
}

#[tauri::command]
fn undo_last_flag(app: tauri::AppHandle) -> Result<(), String> {
    let dirs = resolve_dirs(&app)?;
    let data_dir = PathBuf::from(&dirs.data_dir);

    let _saving = SAVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let key = {
        let slot = LAST_FLAG_UNDO
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        slot.clone().ok_or_else(|| "nothing to undo".to_string())?
    };

    let mut flags =
        store::try_load_flags(&data_dir).map_err(|e| format!("cannot read flags: {e}"))?;
    match flags.get(&key).map(|e| e.count) {
        Some(0 | 1) => {
            flags.remove(&key);
        }
        Some(_) => {
            flags.get_mut(&key).expect("key present").count -= 1;
        }
        None => {}
    }
    store::save_flags(&data_dir, &flags).map_err(|e| format!("cannot persist flags: {e}"))?;
    *LAST_FLAG_UNDO
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    Ok(())
}

const SWAP_DEADLINE_SECS: f64 = 30.0;

#[cfg(test)]
mod manual_next_discard_tests {
    use super::*;
    use funkot_core::engine::{PreparedSourceReplacement, PreparedTrack, TrackSource};

    const RATE: u32 = 8_000;

    struct Exhausted;
    impl TrackSource for Exhausted {
        fn next(&mut self) -> Option<(usize, PathBuf)> {
            None
        }
    }

    fn track(index: usize) -> PreparedTrack {
        // Long enough that the 30 s manual-priority runway is never short and
        // no track ends on its own during a test.
        let frames = RATE as u64 * 120;
        PreparedTrack {
            path: PathBuf::from(format!("synthetic-{index}.wav")),
            playlist_index: index,
            samples: Arc::new(vec![0.25; frames as usize * 2].into()),
            frames,
            first_downbeat_out: 0,
            outro_start_out: frames - RATE as u64 * 16,
            outro_end_anchored_out: frames,
            intro_bars: 0,
            outro_bars: 0,
            gain_linear: 1.0,
            preview: false,
            head_only: false,
        }
    }

    fn playback(tracks: usize) -> Playback {
        playback_with_events(tracks).0
    }

    fn playback_with_events(tracks: usize) -> (Playback, Receiver<PlaybackEvent>) {
        let (event_tx, events) = mpsc::sync_channel(64);
        let options = EngineOptions {
            output_sample_rate: RATE,
            ..EngineOptions::default()
        };
        let engine = Engine::from_prepared(options, (0..tracks).map(track).collect()).unwrap();
        let playback = Playback {
            event_tx,
            paused: Arc::new(AtomicBool::new(false)),
            nav_tx: engine.nav_sender(),
            observation: Arc::new(engine_observation::EngineObservation::new(
                engine.current_index(),
                engine.is_finished(),
            )),
            render: Arc::new(Mutex::new(RenderState {
                engine,
                audition: None,
                stall: StallWatch::new(RATE),
                was_in_transition: false,
                overflow: Default::default(),
                #[cfg(debug_assertions)]
                ready_after: None,
            })),
            sample_rate: RATE,
        };
        (playback, events)
    }

    #[test]
    fn focus_interrupts_the_installed_engine_and_cancels_resume() {
        let core = ControlCore::new();
        let (playback, _) = playback_with_events(2);
        core.set_phase(Phase::Playing);
        core.park_audition();
        playback.render.lock().unwrap().audition = Some(
            Engine::from_prepared(
                EngineOptions {
                    output_sample_rate: RATE,
                    ..Default::default()
                },
                vec![track(0), track(1)],
            )
            .unwrap(),
        );
        assert!(apply_focus(&core, &playback, focus_event(6).unwrap()));
        assert!(playback.render.lock().unwrap().audition.is_none());
        assert!(!apply_focus(&core, &playback, focus_event(7).unwrap()));
        assert!(playback.paused.load(Ordering::Acquire));
        assert_eq!(core.phase(), Phase::Paused);
    }

    #[cfg(debug_assertions)]
    #[test]
    fn reports_next_render_once_when_the_second_track_is_available() {
        let single = playback(1);
        assert!(single.render.lock().unwrap().next_ready_event().is_none());
        let pair = playback(2);
        let mut state = pair.render.lock().unwrap();
        let expected = state.engine.next_track_path().unwrap().to_owned();
        let before = now_ms();
        let Some(PlaybackEvent::NextRenderReady {
            unix_ms,
            current_index,
            path,
        }) = state.next_ready_event()
        else {
            panic!("missing next render timestamp")
        };
        assert_eq!(current_index, 0);
        assert_eq!(path, expected);
        assert!((before..=now_ms()).contains(&unix_ms));
        assert!(state.next_ready_event().is_none());
    }

    /// The main branch of the audio callback, without the device.
    fn callback(playback: &Playback) {
        let mut out = vec![0.0; 512];
        let mut state = playback.render.lock().unwrap();
        state.engine.render(&mut out);
        publish_next_state(&state.engine);
        playback.publish_engine_observation(&state.engine);
    }

    fn callbacks_until(playback: &Playback, mut done: impl FnMut() -> bool) {
        for _ in 0..20_000 {
            if done() {
                return;
            }
            callback(playback);
            std::thread::sleep(Duration::from_micros(50));
        }
        panic!("callbacks did not reach the expected state");
    }

    fn current(playback: &Playback) -> Option<usize> {
        playback
            .observation
            .read()
            .and_then(|snapshot| snapshot.current)
    }

    fn reset() -> std::sync::MutexGuard<'static, ()> {
        static SERIAL: Mutex<()> = Mutex::new(());
        let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        reset_flags();
        guard
    }

    fn reset_flags() {
        control().manual_next_pending.store(false, Ordering::SeqCst);
        control()
            .manual_next_in_flight
            .store(false, Ordering::SeqCst);
        control().next_prepared.store(false, Ordering::SeqCst);
        control().library_analysis_busy.store(0, Ordering::SeqCst);
    }

    #[test]
    fn next_waits_for_every_analysis_claim() {
        let _serial = reset();
        control().next_prepared.store(true, Ordering::SeqCst);
        let first = claim_analysis().expect("no Next is waiting");
        let second = claim_analysis().expect("no Next is waiting");
        drop(first);
        assert!(
            !control().next_dispatch_ready(),
            "one worker is still decoding"
        );
        drop(second);
        assert!(control().next_dispatch_ready());

        control().manual_next_pending.store(true, Ordering::SeqCst);
        assert!(claim_analysis().is_none());
        assert!(
            control().next_dispatch_ready(),
            "a refused claim is released"
        );
        reset_flags();
    }

    #[test]
    fn next_interrupts_a_running_analysis_decode_which_then_starts_over() {
        let _serial = reset();
        const FRAMES: u32 = 44_100 * 180;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("long.wav");
        let bytes = FRAMES * 4;
        let mut wav = Vec::with_capacity(bytes as usize + 44);
        wav.extend(b"RIFF");
        wav.extend((bytes + 36).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        for v in [1u16, 2] {
            wav.extend(v.to_le_bytes());
        }
        for v in [44_100u32, 44_100 * 4] {
            wav.extend(v.to_le_bytes());
        }
        for v in [4u16, 16] {
            wav.extend(v.to_le_bytes());
        }
        wav.extend(b"data");
        wav.extend(bytes.to_le_bytes());
        wav.resize(bytes as usize + 44, 0);
        std::fs::write(&path, wav).unwrap();

        let until = |what: &str, met: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while !met() {
                assert!(Instant::now() < deadline, "{what}");
                std::thread::yield_now();
            }
        };
        let busy = || control().library_analysis_busy.load(Ordering::SeqCst);
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| decode_for_analysis(&path));
            until("the decode starts", &|| busy() == 1);
            control().manual_next_pending.store(true, Ordering::SeqCst);
            // A decode that ran to its end would keep its claim.
            until("the decode gives up", &|| busy() == 0);
            assert!(!worker.is_finished());
            control().manual_next_pending.store(false, Ordering::SeqCst);
            let (_claim, decoded) = worker.join().unwrap();
            assert_eq!(decoded.unwrap().frames, u64::from(FRAMES));
        });
        reset_flags();
    }

    #[test]
    fn analysis_leaves_most_of_the_cpu_free() {
        let counts = [1, 2, 4, 8, 12, 16, 32, 128].map(analysis_worker_count);
        if cfg!(any(windows, target_os = "linux")) {
            assert_eq!(counts, [1, 1, 1, 2, 3, 4, 8, 8]);
        } else {
            assert_eq!(counts, [1; 8]);
        }
    }

    #[test]
    fn next_works_again_after_a_saved_change_discards_the_sent_one() {
        let _serial = reset();
        let playback = playback(2);
        callbacks_until(&playback, || control().next_prepared.load(Ordering::SeqCst));
        let token = playback
            .render
            .lock()
            .unwrap()
            .engine
            .begin_future_update()
            .unwrap();

        assert_eq!(
            control().press_manual_next(&playback).unwrap(),
            ManualNextPress::Sent,
            "Next is still sent while the change is being saved"
        );
        callback(&playback);
        let replacement = PreparedSourceReplacement::new(Box::new(Exhausted)).unwrap();
        drop(commit_future_update_on(&playback, token, replacement));
        callback(&playback);
        assert_eq!(
            current(&playback),
            Some(0),
            "the commit discarded the sent Next"
        );

        assert_eq!(
            control().press_manual_next(&playback).unwrap(),
            ManualNextPress::Waiting,
            "the next press is accepted, not swallowed by the discarded one"
        );
        assert!(!control().manual_next_in_flight.load(Ordering::SeqCst));
    }

    fn next_transition_origin(playback: &Playback) -> Origin {
        // Rendering outruns the loader, and a track that ends alone starts no transition.
        callbacks_until(playback, || {
            let render = playback.render.lock().unwrap();
            render.engine.next_track_path().is_some()
        });
        let mut out = vec![0.0; 512];
        for _ in 0..200_000 {
            let mut state = playback.render.lock().unwrap();
            state.engine.render(&mut out);
            publish_next_state(&state.engine);
            for event in state.engine.poll_events() {
                if let EngineEvent::TransitionStarted { navigation, .. } = event {
                    return transition_origin(false, navigation);
                }
            }
        }
        panic!("no transition started");
    }

    #[test]
    fn only_the_transition_a_next_started_is_manual() {
        let _serial = reset();
        let playback = playback(4);
        callbacks_until(&playback, || control().next_prepared.load(Ordering::SeqCst));
        assert_eq!(
            control().press_manual_next(&playback).unwrap(),
            ManualNextPress::Sent
        );
        assert_eq!(next_transition_origin(&playback), Origin::Manual);
        assert_eq!(next_transition_origin(&playback), Origin::Automatic);
        reset_flags();
    }

    fn pause_at_rest(playback: &Playback) {
        playback.paused.store(true, Ordering::SeqCst);
        control().set_fade_silent(true);
    }

    fn event_names(events: &Receiver<PlaybackEvent>) -> Vec<String> {
        events
            .try_iter()
            .map(|event| match event {
                PlaybackEvent::Engine {
                    event: EngineEvent::TrackStarted { index, .. },
                    audition: false,
                } => format!("track {index}"),
                PlaybackEvent::Engine { event, .. } => format!("{event:?}"),
                PlaybackEvent::TransitionEnded { .. } => "transition ended".into(),
                #[cfg(debug_assertions)]
                PlaybackEvent::NextRenderReady { .. } => "ready".into(),
            })
            .collect()
    }

    /// Presses Next and lets the wait thread's loop send it once it can.
    fn press_until_sent(playback: &Playback) {
        if control().press_manual_next(playback).unwrap() == ManualNextPress::Sent {
            return;
        }
        let deadline = Instant::now() + Duration::from_secs(20);
        while !control().dispatch_manual_next(playback).unwrap() {
            assert!(Instant::now() < deadline, "Next was never sent");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    // Temporary CT (W1-04): retire when W1-05 drives request_skip_next through switch_while_paused.
    fn repeated_next_while_fading_only_switches_once() {
        let _serial = reset();
        let (p, _events) = playback_with_events(4);
        callbacks_until(&p, || control().next_prepared.load(Ordering::SeqCst));
        p.paused.store(true, Ordering::Release);
        control().set_fade_silent(false);
        let before = p.render.lock().unwrap().engine.current_index();
        assert_eq!(
            control().request_skip_next(&p).unwrap(),
            ManualNextPress::Waiting
        );
        assert_eq!(
            control().request_skip_next(&p).unwrap(),
            ManualNextPress::Ignored
        );
        control().set_fade_silent(true);
        assert!(control().dispatch_manual_next(&p).unwrap());
        assert_ne!(p.render.lock().unwrap().engine.current_index(), before);
        assert!(p.paused.load(Ordering::Acquire));
        assert!(!control().dispatch_manual_next(&p).unwrap());
        control().set_fade_silent(false);
    }
    #[test]
    fn next_while_paused_switches_at_once_without_a_transition() {
        let _serial = reset();
        let (playback, events) = playback_with_events(4);
        callbacks_until(&playback, || control().next_prepared.load(Ordering::SeqCst));
        playback.render.lock().unwrap().engine.poll_events();
        pause_at_rest(&playback);
        let rendered = playback.render.lock().unwrap().engine.render_frame();
        let stamp = control().main_frames.load(Ordering::SeqCst);

        press_until_sent(&playback);
        assert_eq!(current(&playback), Some(1));
        assert_eq!(event_names(&events), ["track 1"]);
        assert!(!manual_next_owns_analysis(
            control().manual_next_pending.load(Ordering::SeqCst),
            control().manual_next_in_flight.load(Ordering::SeqCst)
        ));
        let second_stamp = control().main_frames.load(Ordering::SeqCst);
        assert!(second_stamp > stamp);

        press_until_sent(&playback);
        assert_eq!(current(&playback), Some(2));
        assert_eq!(event_names(&events), ["track 2"]);
        assert!(control().main_frames.load(Ordering::SeqCst) > second_stamp);

        assert!(playback.paused.load(Ordering::SeqCst), "still paused");
        assert_eq!(
            playback.render.lock().unwrap().engine.render_frame(),
            rendered,
            "nothing was rendered"
        );
        playback.paused.store(false, Ordering::SeqCst);
        assert_eq!(next_transition_origin(&playback), Origin::Automatic);
        control().set_fade_silent(false);
        reset_flags();
    }

    #[test]
    fn next_while_paused_waits_for_the_fade_and_leaves_an_audition_alone() {
        let _serial = reset();
        let playback = playback(3);
        callbacks_until(&playback, || control().next_prepared.load(Ordering::SeqCst));
        playback.paused.store(true, Ordering::SeqCst);
        control().set_fade_silent(false);
        assert_eq!(
            control().press_manual_next(&playback).unwrap(),
            ManualNextPress::Waiting
        );
        assert_eq!(current(&playback), Some(0));

        control().set_fade_silent(true);
        control().audition_preparing.store(true, Ordering::SeqCst);
        assert!(!playback.paused_by_user(&playback.render.lock().unwrap()));
        control().audition_preparing.store(false, Ordering::SeqCst);

        assert!(control().dispatch_manual_next(&playback).unwrap());
        assert_eq!(current(&playback), Some(1));
        control().set_fade_silent(false);
        reset_flags();
    }

    #[test]
    fn next_while_paused_in_a_transition_ends_it_first() {
        let _serial = reset();
        let (playback, events) = playback_with_events(4);
        callbacks_until(&playback, || control().next_prepared.load(Ordering::SeqCst));
        assert_eq!(
            control().press_manual_next(&playback).unwrap(),
            ManualNextPress::Sent
        );
        assert_eq!(next_transition_origin(&playback), Origin::Manual);
        {
            let mut render = playback.render.lock().unwrap();
            render.was_in_transition = true;
            playback.publish_engine_observation(&render.engine);
        }
        pause_at_rest(&playback);

        press_until_sent(&playback);
        assert_eq!(current(&playback), Some(2));
        assert_eq!(event_names(&events), ["transition ended", "track 2"]);
        let render = playback.render.lock().unwrap();
        assert!(render.engine.transition_frames_into().is_none());
        assert!(!render.was_in_transition);
        drop(render);
        control().set_fade_silent(false);
        reset_flags();
    }

    #[test]
    fn a_discarded_next_leaves_the_following_transition_automatic() {
        let _serial = reset();
        let playback = playback(3);
        callbacks_until(&playback, || control().next_prepared.load(Ordering::SeqCst));
        assert_eq!(
            control().press_manual_next(&playback).unwrap(),
            ManualNextPress::Sent
        );
        callback(&playback);
        assert_eq!(
            current(&playback),
            Some(0),
            "the skip was accepted, not started"
        );
        assert!(playback
            .render
            .lock()
            .unwrap()
            .engine
            .revoke_next()
            .is_some());
        control().forget_discarded_manual_next();
        assert_eq!(next_transition_origin(&playback), Origin::Automatic);
        reset_flags();
    }

    #[test]
    fn an_audition_is_never_a_manual_or_automatic_transition() {
        for navigation in [None, Some(NavAction::TransitionToNext)] {
            assert_eq!(transition_origin(true, navigation), Origin::Audition);
        }
    }
}

#[derive(serde::Serialize, Clone)]
struct QueueSnapshot {
    source: playlist_service::SourceTarget,
    playlist: Option<playlist_service::Details>,
    catalog_revision: u64,
    playlist_store_status: String,
    reserved: Option<QueueItem>,
    pending: Vec<QueueItem>,
    in_flight: Vec<QueueItem>,
    reserved_swappable: bool,
    /// Whether the engine has actually finished preparing `reserved` for
    /// playback. `false` right after a transition or right after `reserved`
    /// is replaced (decode/time-stretch is still running) — the UI shows
    /// "準備中" during that window.
    ///
    /// Distinct from `reserved_swappable`: that one is "would an edit be
    /// accepted right now", which also folds in the swap deadline. This one
    /// is only about preparation having completed.
    ///
    /// Also distinct in how it behaves during an audition: `control().next_prepared`
    /// (see its doc comment) freezes at whatever it last held, since the branch
    /// that updates it does not run then. Reporting that frozen value verbatim
    /// here would leave "準備中" stuck on screen for the whole audition, so this
    /// field reads as prepared (`true`) instead. While paused,
    /// `refresh_next_while_paused` keeps the real value current.
    reserved_prepared: bool,
    transition_in_secs: Option<f64>,
    folder_pos: usize,
    folder_len: usize,
}

#[tauri::command]
fn get_allow_non_funkot(app: tauri::AppHandle) -> Result<bool, String> {
    let dirs = resolve_dirs(&app)?;
    let _saving = SAVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let allow = store::load_settings(Path::new(&dirs.data_dir)).allow_non_funkot;
    ALLOW_NON_FUNKOT.store(allow, Ordering::Relaxed);
    Ok(allow)
}

#[tauri::command]
fn set_allow_non_funkot(
    app: tauri::AppHandle,
    allow: bool,
    state: tauri::State<AppState>,
) -> Result<bool, String> {
    let _prestart = playlist_service::lock_prestart_queue();
    let dirs = resolve_dirs(&app)?;
    let data = Path::new(&dirs.data_dir);
    let service = playlist_service::existing()
        .unwrap_or_else(|| playlist_service::get(data, Path::new(&dirs.cache_dir), &state.queue));
    playlist_service::reconfigure_admission(
        &service,
        allow,
        runtime().playback.get(),
        |settings| {
            settings.allow_non_funkot = allow;
            Ok(())
        },
    )
    .map_err(|error| error.message)?;
    Ok(allow)
}

#[tauri::command]
fn get_labeling_mode(app: tauri::AppHandle) -> Result<bool, String> {
    let dirs = resolve_dirs(&app)?;
    Ok(store::load_settings(Path::new(&dirs.data_dir)).labeling_mode)
}

#[tauri::command]
fn set_labeling_mode(app: tauri::AppHandle, on: bool) -> Result<bool, String> {
    let dirs = resolve_dirs(&app)?;
    let data = Path::new(&dirs.data_dir);
    with_settings_rmw(data, |settings| {
        settings.labeling_mode = on;
    })?;
    Ok(on)
}

#[tauri::command]
fn get_locale(app: tauri::AppHandle) -> Result<Option<String>, String> {
    let dirs = resolve_dirs(&app)?;
    let locale = store::load_settings(Path::new(&dirs.data_dir)).locale;
    *LOCALE_TAG.lock().unwrap() = locale.clone().unwrap_or_default();
    Ok(locale)
}

#[tauri::command]
fn set_locale(app: tauri::AppHandle, locale: String) -> Result<String, String> {
    let dirs = resolve_dirs(&app)?;
    let data = Path::new(&dirs.data_dir);
    let saved = with_settings_rmw_then(
        data,
        |settings| {
            settings.locale = Some(locale.clone());
        },
        |_| {
            *LOCALE_TAG.lock().unwrap() = locale.clone();
            locale.clone()
        },
    )?;
    service_sync_state();
    Ok(saved)
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn notification_locale_tag() -> String {
    LOCALE_TAG.lock().unwrap().clone()
}

fn with_settings_rmw(data: &Path, mutate: impl FnOnce(&mut store::Settings)) -> Result<(), String> {
    with_settings_rmw_then(data, mutate, |_| ())
}

fn with_settings_rmw_then<R>(
    data: &Path,
    mutate: impl FnOnce(&mut store::Settings),
    after_save: impl FnOnce(&store::Settings) -> R,
) -> Result<R, String> {
    let _saving = SAVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut settings = store::load_settings(data);
    mutate(&mut settings);
    store::save_settings(data, &settings).map_err(|e| format!("cannot save settings: {e}"))?;
    Ok(after_save(&settings))
}

#[tauri::command]
fn queue_state(
    app: tauri::AppHandle,
    state: tauri::State<AppState>,
) -> Result<QueueSnapshot, String> {
    refresh_next_while_paused();
    let _prestart = playlist_service::lock_prestart_queue();
    let service = match playlist_service::existing() {
        Some(service) => service,
        None => {
            let dirs = resolve_dirs(&app)?;
            playlist_service::get(
                Path::new(&dirs.data_dir),
                Path::new(&dirs.cache_dir),
                &state.queue,
            )
        }
    };
    let mut owner = service.lock().unwrap_or_else(|e| e.into_inner());
    owner.reconcile();
    let source = owner.target();
    let catalog_revision = source.revision;
    let playlist_store_status = owner.store_status();
    let playlist = owner
        .active()
        .map(|id| owner.details(id, false))
        .transpose()
        .map_err(|e| e.code)?;
    let (reserved, pending, in_flight) = owner.queue_view();
    drop(owner);
    let auditioning =
        control().auditioning() || control().audition_preparing.load(Ordering::Relaxed);
    let frames = control().frames_until_transition.load(Ordering::Relaxed);
    let transition_in_secs = if auditioning || frames == u64::MAX {
        None
    } else {
        runtime().playback.get().and_then(|p| {
            if p.sample_rate == 0 {
                return None;
            }
            Some(frames as f64 / p.sample_rate as f64)
        })
    };
    let reserved_swappable = reserved.is_some()
        && !auditioning
        && control().next_prepared.load(Ordering::Relaxed)
        && transition_in_secs.is_some_and(|s| s > SWAP_DEADLINE_SECS);
    let reserved_prepared =
        reserved.is_some() && (auditioning || control().next_prepared.load(Ordering::Relaxed));
    Ok(QueueSnapshot {
        source,
        playlist,
        catalog_revision,
        playlist_store_status,
        reserved,
        pending,
        in_flight,
        reserved_swappable,
        reserved_prepared,
        transition_in_secs,
        folder_pos: control().folder_pos.load(Ordering::Relaxed),
        folder_len: control().folder_len.load(Ordering::Relaxed),
    })
}

#[derive(serde::Serialize, Clone)]
struct TrackRow {
    revision: u64,
    analysis_failed: bool,
    content_hash: Option<String>,
    path: String,
    title: String,
    artist: String,
    duration_secs: Option<u32>,
    analyzed: bool,
    is_funkot: bool,
    label: Option<bool>,
    intro_bars: Option<u32>,
    outro_structure_bars: Option<u32>,
    outro_bars: Option<u32>,
    intro_manual: bool,
    outro_manual: bool,
    intro_low_confidence: bool,
    outro_low_confidence: bool,
    played_at_ms: Option<u64>,
    added_order: Option<u64>,
}

#[derive(serde::Serialize, Clone)]
struct LabelStats {
    labeled: usize,
    total: usize,
    funkot: usize,
    not_funkot: usize,
}

// Consume the request before queue restoration, with no playback or analysis writers.
use funkot_player_core::ports::driven::persistence::FilePersistence;
#[cfg(test)]
use funkot_player_core::ports::driven::persistence::RESET_ANALYSIS;

#[tauri::command]
fn reset_analysis(app: tauri::AppHandle) -> Result<(), String> {
    let dirs = resolve_dirs(&app)?;
    library().reset_analysis(&FilePersistence, Path::new(&dirs.data_dir))?;
    app.exit(0);
    Ok(())
}

fn startup_analysis(core: &mut LibraryCore, data: &Path, cache: &Path) {
    core.startup(&FilePersistence, data, || {
        runtime().media.purge_auto(cache).map_err(|e| e.to_string())
    });
}

fn analyzed_cache_entry(
    cache_dir: &std::path::Path,
    hash: &str,
) -> Option<funkot_core::TrackAnalysis> {
    funkot_core::cache::load(cache_dir, hash).filter(|a| !a.needs_reanalysis)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlaybackAdmission {
    Accepted,
    Rejected,
    Unavailable,
}

pub(crate) fn admit_playback_path(
    path: &std::path::Path,
    cache_dir: &std::path::Path,
    data_dir: &std::path::Path,
    allow_non_funkot: bool,
    decoded: &mut Option<funkot_core::decode::AudioBuffer>,
) -> PlaybackAdmission {
    if allow_non_funkot {
        return PlaybackAdmission::Accepted;
    }
    let Ok(hash) = store_cache::content_hash(data_dir, path) else {
        return PlaybackAdmission::Unavailable;
    };
    if analyzed_cache_entry(cache_dir, &hash).is_none() {
        let Ok(buffer) = runtime().media.decode_file(path) else {
            return PlaybackAdmission::Unavailable;
        };
        if runtime()
            .media
            .fill_missing(path, cache_dir, &buffer)
            .is_err()
        {
            return PlaybackAdmission::Unavailable;
        }
        reapply_overrides(path, cache_dir, data_dir);
        *decoded = Some(buffer);
    }
    let Some(analysis) = analyzed_cache_entry(cache_dir, &hash) else {
        return PlaybackAdmission::Unavailable;
    };
    let override_funkot = store::load_overrides(data_dir)
        .get(&hash)
        .and_then(|override_| override_.funkot);
    if store::effective_is_funkot(analysis.is_funkot, override_funkot) {
        PlaybackAdmission::Accepted
    } else {
        PlaybackAdmission::Rejected
    }
}
#[cfg(test)]
fn gated_non_funkot(
    path: &std::path::Path,
    cache_dir: &std::path::Path,
    data_dir: &std::path::Path,
) -> bool {
    gated_with_overrides(path, cache_dir, data_dir, &store::load_overrides(data_dir))
}

fn gated_with_overrides(
    path: &Path,
    cache_dir: &Path,
    data_dir: &Path,
    overrides: &store::Overrides,
) -> bool {
    let Ok(hash) = store_cache::content_hash(data_dir, path) else {
        return false;
    };
    let Some(analysis) = analyzed_cache_entry(cache_dir, &hash) else {
        return false;
    };
    let override_funkot = overrides.get(&hash).and_then(|entry| entry.funkot);
    !store::effective_is_funkot(analysis.is_funkot, override_funkot)
}

#[cfg(test)]
fn apply_non_funkot_gate(
    paths: Vec<PathBuf>,
    cache_dir: &std::path::Path,
    data_dir: &std::path::Path,
    allow: bool,
) -> Vec<PathBuf> {
    if allow {
        return paths;
    }
    paths
        .into_iter()
        .filter(|p| !gated_non_funkot(p, cache_dir, data_dir))
        .collect()
}

#[cfg(test)]
fn gated_non_funkot_from_index(
    path: &std::path::Path,
    cache_dir: &std::path::Path,
    index: &store::HashIndex,
    overrides: &store::Overrides,
) -> bool {
    let Some(entry) = index.get(path.to_string_lossy().as_ref()) else {
        return false;
    };
    let Some(a) = analyzed_cache_entry(cache_dir, &entry.hash) else {
        return false;
    };
    let override_funkot = overrides.get(&entry.hash).and_then(|o| o.funkot);
    !store::effective_is_funkot(a.is_funkot, override_funkot)
}

#[cfg(test)]
fn apply_non_funkot_gate_from_index(
    paths: Vec<PathBuf>,
    cache_dir: &std::path::Path,
    data_dir: &std::path::Path,
    allow: bool,
) -> Vec<PathBuf> {
    if allow {
        return paths;
    }
    let index = store::load_hash_index(data_dir).index;
    let overrides = store::load_overrides(data_dir);
    paths
        .into_iter()
        .filter(|p| !gated_non_funkot_from_index(p, cache_dir, &index, &overrides))
        .collect()
}

fn preload_queue_tab(app: &tauri::AppHandle, data: PathBuf, cache_dir: &Path) {
    use tauri::Manager;
    startup_analysis(&mut library(), &data, cache_dir);
    let _ = runtime().data_dir.set(data.clone());
    let state = app.state::<AppState>();
    let _prestart = playlist_service::lock_prestart_queue();
    let service = playlist_service::get(&data, cache_dir, &state.queue);
    let restored = match service
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .restore_saved_queue()
    {
        Ok(restored) => restored,
        Err(error) => {
            log::warn!(
                "setup: cannot safely recover saved playback state: {}",
                error.message
            );
            return;
        }
    };
    drop(_prestart);
    ALLOW_NON_FUNKOT.store(restored.settings.allow_non_funkot, Ordering::Relaxed);
    *LOCALE_TAG.lock().unwrap() = restored.settings.locale.unwrap_or_default();
}

fn track_row(
    path: &std::path::Path,
    cache_dir: &std::path::Path,
    overrides: &store::Overrides,
    labels: &store::Labels,
    history: &store::History,
    hash: Option<&str>,
    tags: Option<CachedTags>,
) -> TrackRow {
    let tags = match tags {
        Some(t) => t,
        None => cached_tags_for(path),
    };
    let (title, artist) = session_metadata_for(Some(path), &tags);
    let hash_revision = hash.map_or(0, |h| library().revision(h));
    let label = hash.and_then(|h| labels.get(h).map(|l| l.verdict));
    let played_at_ms = hash.and_then(|h| history.get(h).map(|r| r.last_played_ms));
    match hash.and_then(|h| analyzed_cache_entry(cache_dir, h).map(|a| (h, a))) {
        Some((hash, a)) => {
            let override_funkot = overrides.get(hash).and_then(|o| o.funkot);
            TrackRow {
                revision: hash_revision,
                analysis_failed: false,
                content_hash: Some(hash.to_owned()),
                path: path.to_string_lossy().into_owned(),
                title,
                artist,
                duration_secs: if a.sample_rate == 0 {
                    None
                } else {
                    Some(((a.total_frames as f64) / (a.sample_rate as f64)).round() as u32)
                },
                analyzed: true,
                is_funkot: store::effective_is_funkot(a.is_funkot, override_funkot),
                label,
                intro_bars: Some(a.intro_bars),
                outro_structure_bars: Some(a.outro_structure_bars),
                outro_bars: Some(a.outro_bars),
                intro_manual: a.intro_bars_manual,
                outro_manual: a.outro_structure_bars_manual || a.outro_bars_manual,
                intro_low_confidence: a.intro_bars_low_confidence,
                outro_low_confidence: a.outro_bars_low_confidence,
                played_at_ms,
                added_order: None,
            }
        }
        None => TrackRow {
            revision: hash_revision,
            analysis_failed: ANALYSIS_QUEUE
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .failed(path),
            content_hash: hash.map(str::to_owned),
            path: path.to_string_lossy().into_owned(),
            title,
            artist,
            duration_secs: None,
            analyzed: false,
            is_funkot: true,
            label,
            intro_bars: None,
            outro_structure_bars: None,
            outro_bars: None,
            intro_manual: false,
            outro_manual: false,
            intro_low_confidence: false,
            outro_low_confidence: false,
            played_at_ms,
            added_order: None,
        },
    }
}

#[cfg(test)]
mod cache_state_tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "funkot-player-cache-test-{name}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn track_with_analysis(dir: &Path) -> (PathBuf, funkot_core::TrackAnalysis) {
        let track = dir.join("track.wav");
        std::fs::write(&track, vec![0u8; 4096]).unwrap();
        let buffer = funkot_core::decode::AudioBuffer {
            sample_rate: 48_000,
            frames: 48_000 * 200,
            samples: Vec::new(),
        };
        let mut analysis = funkot_core::cache::provisional(&buffer, "track.wav");
        analysis.needs_reanalysis = false;
        (track, analysis)
    }

    fn store_for(track: &Path, cache_dir: &Path, analysis: &funkot_core::TrackAnalysis) {
        let hash = funkot_core::cache::content_hash(track).unwrap();
        funkot_core::cache::store(cache_dir, &hash, analysis).unwrap();
    }

    fn block_store_replacement(data_dir: &Path, name: &str) -> PathBuf {
        let destination = data_dir.join(name);
        std::fs::create_dir(&destination).unwrap();
        std::fs::write(destination.join("sentinel"), b"old user data").unwrap();
        destination
    }

    fn assert_store_blocker_intact(destination: &Path) {
        assert!(destination.is_dir());
        assert_eq!(
            std::fs::read(destination.join("sentinel")).unwrap(),
            b"old user data"
        );
    }

    #[test]
    fn reset_is_consumed_once_and_keeps_manual_edits() {
        let data = TempDir::new("reset-data");
        let cache = TempDir::new("reset-cache");
        let (track, mut analysis) = track_with_analysis(&data.0);
        store_for(&track, &cache.0, &analysis);
        let hash = funkot_core::cache::content_hash(&track).unwrap();
        let manual = data.0.join("manual.wav");
        std::fs::write(&manual, b"manual").unwrap();
        analysis.intro_bars_manual = true;
        analysis.intro_bars = 16;
        store_for(&manual, &cache.0, &analysis);
        let manual_hash = funkot_core::cache::content_hash(&manual).unwrap();
        let mut core = LibraryCore::new();
        startup_analysis(&mut core, &data.0, &cache.0);
        assert!(core.start_analysis().unwrap());
        assert!(analyzed_cache_entry(&cache.0, &hash).is_some());
        std::fs::write(data.0.join(RESET_ANALYSIS), b"").unwrap();
        startup_analysis(&mut core, &data.0, &cache.0);
        assert!(!core.start_analysis().unwrap());
        assert!(core.start_analysis().unwrap());
        assert!(!cache.0.join(format!("{hash}.json")).exists());
        let saved: funkot_core::TrackAnalysis = serde_json::from_slice(
            &std::fs::read(cache.0.join(format!("{manual_hash}.json"))).unwrap(),
        )
        .unwrap();
        assert!(saved.needs_reanalysis && saved.intro_bars_manual);
        assert_eq!(saved.intro_bars, 16);
        let mut core = LibraryCore::new();
        startup_analysis(&mut core, &data.0, &cache.0);
        assert!(core.start_analysis().unwrap());
    }

    #[test]
    fn no_cache_entry_reads_as_unanalyzed() {
        let dir = TempDir::new("none");
        let (track, _) = track_with_analysis(&dir.0);
        let hash = funkot_core::cache::content_hash(&track).unwrap();
        assert!(analyzed_cache_entry(&dir.0, &hash).is_none());
        assert!(
            !track_row(
                &track,
                &dir.0,
                &store::Overrides::new(),
                &store::Labels::new(),
                &store::History::new(),
                Some(&hash),
                None
            )
            .analyzed
        );
    }

    #[test]
    fn a_complete_entry_reads_as_analyzed() {
        let dir = TempDir::new("complete");
        let (track, analysis) = track_with_analysis(&dir.0);
        store_for(&track, &dir.0, &analysis);
        let hash = funkot_core::cache::content_hash(&track).unwrap();

        assert!(analyzed_cache_entry(&dir.0, &hash).is_some());
        let row = track_row(
            &track,
            &dir.0,
            &store::Overrides::new(),
            &store::Labels::new(),
            &store::History::new(),
            Some(&hash),
            None,
        );
        assert!(row.analyzed);
        assert_eq!(row.intro_bars, Some(analysis.intro_bars));
        assert_eq!(row.title, file_name_str(&track));
        assert_eq!(row.artist, "");
        assert_eq!(row.duration_secs, Some(200));
        assert_eq!(row.is_funkot, analysis.is_funkot);
    }

    #[test]
    fn an_entry_needing_reanalysis_reads_as_unanalyzed() {
        let dir = TempDir::new("stale");
        let (track, mut analysis) = track_with_analysis(&dir.0);
        analysis.needs_reanalysis = true;
        store_for(&track, &dir.0, &analysis);
        let hash = funkot_core::cache::content_hash(&track).unwrap();

        assert!(analyzed_cache_entry(&dir.0, &hash).is_none());
        let row = track_row(
            &track,
            &dir.0,
            &store::Overrides::new(),
            &store::Labels::new(),
            &store::History::new(),
            Some(&hash),
            None,
        );
        assert!(!row.analyzed);
        assert_eq!(row.intro_bars, None);
        assert_eq!(row.outro_structure_bars, None);
        assert!(row.is_funkot);
    }

    #[test]
    fn a_missing_hash_reads_as_unanalyzed_rather_than_erroring() {
        let dir = TempDir::new("missing-hash");
        let track = dir.0.join("nope.wav");
        assert!(analyzed_cache_entry(&dir.0, "deadbeef").is_none());
        assert!(
            !track_row(
                &track,
                &dir.0,
                &store::Overrides::new(),
                &store::Labels::new(),
                &store::History::new(),
                None,
                None
            )
            .analyzed
        );
    }

    #[test]
    fn track_row_uses_passed_hash_for_override_without_rehash() {
        let cache = TempDir::new("row-hash-cache");
        let (track, mut analysis) = track_with_analysis(&cache.0);
        analysis.is_funkot = false;
        store_for(&track, &cache.0, &analysis);
        let hash = funkot_core::cache::content_hash(&track).unwrap();

        let mut overrides = store::Overrides::new();
        overrides.insert(
            hash.clone(),
            store::BarOverride {
                funkot: Some(true),
                ..Default::default()
            },
        );
        let row = track_row(
            &track,
            &cache.0,
            &overrides,
            &store::Labels::new(),
            &store::History::new(),
            Some(&hash),
            None,
        );
        assert!(row.analyzed);
        assert!(row.is_funkot);
    }

    #[test]
    fn track_row_uses_passed_tags_without_probe() {
        let dir = TempDir::new("row-tags");
        let track = dir.0.join("does-not-exist.wav");
        let tags = CachedTags {
            title: Some("From Index".into()),
            artist: Some("Cached Artist".into()),
        };
        let row = track_row(
            &track,
            &dir.0,
            &store::Overrides::new(),
            &store::Labels::new(),
            &store::History::new(),
            None,
            Some(tags),
        );
        assert_eq!(row.title, "From Index");
        assert_eq!(row.artist, "Cached Artist");
        assert!(!row.analyzed);
    }

    #[test]
    fn track_row_maps_history_last_played_ms_to_played_at_ms() {
        let dir = TempDir::new("row-history");
        let (track, _) = track_with_analysis(&dir.0);
        let hash = funkot_core::cache::content_hash(&track).unwrap();

        let row_absent = track_row(
            &track,
            &dir.0,
            &store::Overrides::new(),
            &store::Labels::new(),
            &store::History::new(),
            Some(&hash),
            None,
        );
        assert_eq!(row_absent.played_at_ms, None);

        let mut history = store::History::new();
        history.insert(
            hash.clone(),
            store::PlayRecord {
                count: 2,
                last_played_ms: 1_700_000_000_123,
            },
        );
        let row_present = track_row(
            &track,
            &dir.0,
            &store::Overrides::new(),
            &store::Labels::new(),
            &history,
            Some(&hash),
            None,
        );
        assert_eq!(row_present.played_at_ms, Some(1_700_000_000_123));
    }

    #[test]
    fn gated_non_funkot_skips_only_analysed_non_funkot() {
        let cache = TempDir::new("gate-cache");
        let data = TempDir::new("gate-data");
        let (track, mut analysis) = track_with_analysis(&cache.0);
        analysis.is_funkot = false;
        store_for(&track, &cache.0, &analysis);

        assert!(gated_non_funkot(&track, &cache.0, &data.0));
        assert!(!gated_non_funkot(
            &cache.0.join("missing.wav"),
            &cache.0,
            &data.0
        ));

        let hash = funkot_core::cache::content_hash(&track).unwrap();
        let mut overrides = store::Overrides::new();
        overrides.insert(
            hash,
            store::BarOverride {
                funkot: Some(true),
                ..Default::default()
            },
        );
        store::save_overrides(&data.0, &overrides).unwrap();
        assert!(!gated_non_funkot(&track, &cache.0, &data.0));
    }

    #[test]
    fn apply_non_funkot_gate_keeps_analysed_non_funkot_when_allow() {
        let cache = TempDir::new("gate-pending-allow-cache");
        let data = TempDir::new("gate-pending-allow-data");
        let (track, mut analysis) = track_with_analysis(&cache.0);
        analysis.is_funkot = false;
        store_for(&track, &cache.0, &analysis);

        let out = apply_non_funkot_gate(vec![track.clone()], &cache.0, &data.0, true);
        assert_eq!(out, vec![track]);
    }

    #[test]
    fn apply_non_funkot_gate_drops_analysed_non_funkot_keeps_unanalysed() {
        let cache = TempDir::new("gate-pending-deny-cache");
        let data = TempDir::new("gate-pending-deny-data");
        let (non_funkot, mut analysis) = track_with_analysis(&cache.0);
        analysis.is_funkot = false;
        store_for(&non_funkot, &cache.0, &analysis);

        let unanalysed = cache.0.join("unanalysed.wav");
        std::fs::write(&unanalysed, vec![1u8; 4096]).unwrap();

        let out = apply_non_funkot_gate(
            vec![non_funkot.clone(), unanalysed.clone()],
            &cache.0,
            &data.0,
            false,
        );
        assert_eq!(out, vec![unanalysed]);
    }

    #[test]
    fn apply_non_funkot_gate_honours_override_funkot_true() {
        let cache = TempDir::new("gate-pending-override-cache");
        let data = TempDir::new("gate-pending-override-data");
        let (track, mut analysis) = track_with_analysis(&cache.0);
        analysis.is_funkot = false;
        store_for(&track, &cache.0, &analysis);

        let hash = funkot_core::cache::content_hash(&track).unwrap();
        let mut overrides = store::Overrides::new();
        overrides.insert(
            hash,
            store::BarOverride {
                funkot: Some(true),
                ..Default::default()
            },
        );
        store::save_overrides(&data.0, &overrides).unwrap();

        let out = apply_non_funkot_gate(vec![track.clone()], &cache.0, &data.0, false);
        assert_eq!(out, vec![track]);
    }

    #[test]
    fn apply_non_funkot_gate_from_index_drops_without_file_on_disk() {
        let cache = TempDir::new("gate-index-no-file-cache");
        let data = TempDir::new("gate-index-no-file-data");
        let (track, mut analysis) = track_with_analysis(&cache.0);
        analysis.is_funkot = false;
        store_for(&track, &cache.0, &analysis);
        let hash = funkot_core::cache::content_hash(&track).unwrap();
        let mut index = store::HashIndex::new();
        index.insert(
            track.to_string_lossy().into_owned(),
            store::HashIndexEntry {
                metadata_version: 0,
                embedded_metadata: None,
                metadata_error: None,
                mtime_ms: 0,
                len: 0,
                hash,
                tags_cached: false,
                title: None,
                artist: None,
                first_seen: None,
                added_order: None,
            },
        );
        store::save_hash_index(&data.0, &index).unwrap();
        std::fs::remove_file(&track).unwrap();
        assert!(!track.exists());

        let out = apply_non_funkot_gate_from_index(vec![track.clone()], &cache.0, &data.0, false);
        assert!(out.is_empty());
    }

    #[test]
    fn apply_non_funkot_gate_from_index_keeps_path_absent_from_index() {
        let cache = TempDir::new("gate-index-miss-cache");
        let data = TempDir::new("gate-index-miss-data");
        let missing = cache.0.join("not-in-index.wav");

        let out = apply_non_funkot_gate_from_index(vec![missing.clone()], &cache.0, &data.0, false);
        assert_eq!(out, vec![missing]);
    }

    #[test]
    fn apply_non_funkot_gate_from_index_keeps_analysed_non_funkot_when_allow() {
        let cache = TempDir::new("gate-index-allow-cache");
        let data = TempDir::new("gate-index-allow-data");
        let (track, mut analysis) = track_with_analysis(&cache.0);
        analysis.is_funkot = false;
        store_for(&track, &cache.0, &analysis);
        let hash = funkot_core::cache::content_hash(&track).unwrap();
        let mut index = store::HashIndex::new();
        index.insert(
            track.to_string_lossy().into_owned(),
            store::HashIndexEntry {
                metadata_version: 0,
                embedded_metadata: None,
                metadata_error: None,
                mtime_ms: 0,
                len: 0,
                hash,
                tags_cached: false,
                title: None,
                artist: None,
                first_seen: None,
                added_order: None,
            },
        );
        store::save_hash_index(&data.0, &index).unwrap();

        let out = apply_non_funkot_gate_from_index(vec![track.clone()], &cache.0, &data.0, true);
        assert_eq!(out, vec![track]);
    }

    #[test]
    fn adopted_core_reanalyzes_previous_version_without_losing_player_manual_edits_or_undo() {
        let cache = TempDir::new("previous-version-player-cache");
        let data = TempDir::new("previous-version-player-data");
        let (track, mut old) = track_with_analysis(&cache.0);
        let hash = funkot_core::cache::content_hash(&track).unwrap();
        let cache_file = cache.0.join(format!("{hash}.json"));
        old.version = funkot_core::cache::CACHE_VERSION - 1;
        old.intro_bars = 8;
        old.outro_structure_bars = 8;
        std::fs::write(&cache_file, serde_json::to_vec(&old).unwrap()).unwrap();
        assert!(analyzed_cache_entry(&cache.0, &hash).is_none());
        set_bars_impl(&cache.0, &data.0, &track, Some(8), Some(8), true).unwrap();
        let sample_rate = 8_000;
        let frames = sample_rate * 64;
        let mut samples = vec![0.0f32; frames * 2];
        for beat in 0..192 {
            let start = (beat as f64 * sample_rate as f64 / 3.0).round() as usize;
            for offset in 0..(sample_rate * 80 / 1000).min(frames - start) {
                let time = offset as f64 / sample_rate as f64;
                let value =
                    (0.8 * (-time / 0.03).exp() * (2.0 * std::f64::consts::PI * 60.0 * time).sin())
                        as f32;
                samples[(start + offset) * 2] = value;
                samples[(start + offset) * 2 + 1] = value;
            }
        }
        let buffer = funkot_core::decode::AudioBuffer {
            sample_rate: sample_rate as u32,
            frames: frames as u64,
            samples,
        };
        let fresh = funkot_core::cache::get_or_analyze(&track, &cache.0, &buffer).unwrap();
        assert_eq!(fresh.version, funkot_core::cache::CACHE_VERSION);
        assert_eq!(
            (
                fresh.intro_bars,
                fresh.outro_structure_bars,
                fresh.outro_bars
            ),
            (8, 8, 24)
        );
        std::fs::remove_file(&cache_file).unwrap();
        let rebuilt = funkot_core::cache::get_or_analyze(&track, &cache.0, &buffer).unwrap();
        assert!(!rebuilt.intro_bars_manual && !rebuilt.outro_structure_bars_manual);
        reapply_overrides(&track, &cache.0, &data.0);
        let restarted = funkot_core::cache::load(&cache.0, &hash).unwrap();
        assert!(restarted.intro_bars_manual && restarted.outro_structure_bars_manual);
        assert!(!restarted.outro_bars_manual);
        assert_eq!(
            (
                restarted.intro_bars,
                restarted.outro_structure_bars,
                restarted.outro_bars
            ),
            (8, 8, 24)
        );
        assert_eq!(
            store::load_overrides(&data.0)
                .get(&hash)
                .unwrap()
                .intro_bars,
            Some(8)
        );
        set_bars_impl(&cache.0, &data.0, &track, Some(16), Some(16), false).unwrap();
        funkot_core::cache::purge_auto(&cache.0).unwrap();
        let automatic = funkot_core::cache::get_or_analyze(&track, &cache.0, &buffer).unwrap();
        reapply_overrides(&track, &cache.0, &data.0);
        let restarted = funkot_core::cache::load(&cache.0, &hash).unwrap();
        assert!(
            !restarted.intro_bars_manual
                && !restarted.outro_structure_bars_manual
                && !restarted.outro_bars_manual
        );
        assert!(automatic.intro_bars >= 16 && automatic.outro_structure_bars >= 16);
        assert!(!store::load_overrides(&data.0).contains_key(&hash));
    }

    #[test]
    fn set_bars_mark_manual_false_clears_flag_and_override() {
        let cache = TempDir::new("set-bars-cache");
        let data = TempDir::new("set-bars-data");
        let (track, analysis) = track_with_analysis(&cache.0);
        assert!(!analysis.intro_bars_manual);
        store_for(&track, &cache.0, &analysis);
        let baseline = analysis.intro_bars;

        let pinned =
            set_bars_impl(&cache.0, &data.0, &track, Some(baseline + 8), None, true).unwrap();
        assert!(pinned.intro_manual);
        assert_eq!(pinned.intro_bars, Some(baseline + 8));
        let hash = funkot_core::cache::content_hash(&track).unwrap();
        let overrides = store::load_overrides(&data.0);
        assert_eq!(
            overrides.get(&hash).and_then(|e| e.intro_bars),
            Some(baseline + 8)
        );

        let restored =
            set_bars_impl(&cache.0, &data.0, &track, Some(baseline), None, false).unwrap();
        assert!(!restored.intro_manual);
        assert_eq!(restored.intro_bars, Some(baseline));
        let overrides = store::load_overrides(&data.0);
        assert!(!overrides.contains_key(&hash));
    }

    #[test]
    fn set_bars_mark_manual_true_persists_across_reloads() {
        let cache = TempDir::new("set-bars-keep-cache");
        let data = TempDir::new("set-bars-keep-data");
        let (track, analysis) = track_with_analysis(&cache.0);
        store_for(&track, &cache.0, &analysis);

        let row = set_bars_impl(
            &cache.0,
            &data.0,
            &track,
            Some(analysis.intro_bars + 4),
            None,
            true,
        )
        .unwrap();
        assert!(row.intro_manual);
        let hash = funkot_core::cache::content_hash(&track).unwrap();
        assert_eq!(
            store::load_overrides(&data.0)
                .get(&hash)
                .and_then(|e| e.intro_bars),
            Some(analysis.intro_bars + 4)
        );
        let reloaded = funkot_core::cache::load(&cache.0, &hash)
            .expect("manual edit must persist in the cache entry");
        assert_eq!(reloaded.intro_bars, analysis.intro_bars + 4);
        assert!(reloaded.intro_bars_manual);
    }

    #[test]
    fn set_bars_impl_returns_error_when_library_replacement_fails() {
        let cache = TempDir::new("set-bars-persist-failure-cache");
        let data = TempDir::new("set-bars-persist-failure-data");
        let (track, analysis) = track_with_analysis(&cache.0);
        store_for(&track, &cache.0, &analysis);
        let mut history = store::History::new();
        history.insert(
            "unrelated".into(),
            store::PlayRecord {
                count: 1,
                last_played_ms: 2,
            },
        );
        store::save_history(&data.0, &history).unwrap();
        let library = block_store_replacement(&data.0, "library.json");

        assert!(set_bars_impl(
            &cache.0,
            &data.0,
            &track,
            Some(analysis.intro_bars + 4),
            None,
            true,
        )
        .is_err());

        assert_store_blocker_intact(&library);
        assert_eq!(store::load_history(&data.0), history);
        let hash = funkot_core::cache::content_hash(&track).unwrap();
        let edited = funkot_core::cache::load(&cache.0, &hash).unwrap();
        assert_eq!(edited.intro_bars, analysis.intro_bars);
        assert_eq!(edited.intro_bars_manual, analysis.intro_bars_manual);
        let disk_overrides = store::load_overrides(&data.0);
        let disk_labels = store::load_labels(&data.0);
        let disk_history = store::load_history(&data.0);
        assert!(disk_overrides.is_empty());
        let row = track_row(
            &track,
            &cache.0,
            &disk_overrides,
            &disk_labels,
            &disk_history,
            Some(&hash),
            None,
        );
        assert_eq!(row.intro_bars, Some(analysis.intro_bars));
        assert_eq!(row.intro_manual, analysis.intro_bars_manual);
    }

    #[test]
    fn reapply_overrides_does_not_resurrect_a_worker_start_override_after_undo() {
        let cache = TempDir::new("reapply-undo-cache");
        let data = TempDir::new("reapply-undo-data");
        let (track, analysis) = track_with_analysis(&cache.0);
        store_for(&track, &cache.0, &analysis);

        set_bars_impl(
            &cache.0,
            &data.0,
            &track,
            Some(analysis.intro_bars + 4),
            None,
            true,
        )
        .unwrap();
        let _worker_start_snapshot = store::load_overrides(&data.0);
        set_bars_impl(
            &cache.0,
            &data.0,
            &track,
            Some(analysis.intro_bars),
            None,
            false,
        )
        .unwrap();

        store_for(&track, &cache.0, &analysis);
        reapply_overrides(&track, &cache.0, &data.0);

        let hash = funkot_core::cache::content_hash(&track).unwrap();
        let reloaded = funkot_core::cache::load(&cache.0, &hash).unwrap();
        assert_eq!(reloaded.intro_bars, analysis.intro_bars);
        assert!(!reloaded.intro_bars_manual);
        assert!(!store::load_overrides(&data.0).contains_key(&hash));
    }

    #[test]
    fn reapply_overrides_uses_the_latest_manual_edit_after_worker_start() {
        let cache = TempDir::new("reapply-latest-cache");
        let data = TempDir::new("reapply-latest-data");
        let (track, analysis) = track_with_analysis(&cache.0);
        store_for(&track, &cache.0, &analysis);

        set_bars_impl(
            &cache.0,
            &data.0,
            &track,
            Some(analysis.intro_bars + 4),
            None,
            true,
        )
        .unwrap();
        let _worker_start_snapshot = store::load_overrides(&data.0);
        let current_intro = analysis.intro_bars + 12;
        set_bars_impl(&cache.0, &data.0, &track, Some(current_intro), None, true).unwrap();

        store_for(&track, &cache.0, &analysis);
        reapply_overrides(&track, &cache.0, &data.0);

        let hash = funkot_core::cache::content_hash(&track).unwrap();
        let reloaded = funkot_core::cache::load(&cache.0, &hash).unwrap();
        assert_eq!(reloaded.intro_bars, current_intro);
        assert!(reloaded.intro_bars_manual);
        assert_eq!(
            store::load_overrides(&data.0)
                .get(&hash)
                .and_then(|entry| entry.intro_bars),
            Some(current_intro)
        );
    }

    #[test]
    fn path_str_matches_track_row_path() {
        let cache = TempDir::new("path-str-cache");
        let (track, _) = track_with_analysis(&cache.0);
        let hash = funkot_core::cache::content_hash(&track).unwrap();
        assert_eq!(
            path_str(&track),
            track_row(
                &track,
                &cache.0,
                &store::Overrides::new(),
                &store::Labels::new(),
                &store::History::new(),
                Some(&hash),
                None,
            )
            .path
        );
    }

    #[test]
    fn failed_cached_edit_restores_exact_override_bytes() {
        let cache = TempDir::new("missing-analysis");
        let data = TempDir::new("rollback-bars");
        let (track, _) = track_with_analysis(&cache.0);
        let library = data.0.join(store::LIBRARY_FILE);
        let original = br#"{ "other": { "intro_bars": 8 } }"#;
        std::fs::write(&library, original).unwrap();
        let error = set_bars_impl(&cache.0, &data.0, &track, Some(16), None, true)
            .err()
            .unwrap();
        assert!(error.contains("cannot edit cached bars"));
        assert_eq!(std::fs::read(library).unwrap(), original);
    }

    #[test]
    fn set_label_impl_true_writes_labels_and_mirrors_override() {
        let cache = TempDir::new("label-true-cache");
        let data = TempDir::new("label-true-data");
        let (track, analysis) = track_with_analysis(&cache.0);
        store_for(&track, &cache.0, &analysis);

        let row = set_label_impl(&cache.0, &data.0, &track, Some(true)).unwrap();
        assert_eq!(row.label, Some(true));

        let hash = funkot_core::cache::content_hash(&track).unwrap();
        let labels = store::load_labels(&data.0);
        let entry = labels.get(&hash).expect("label present");
        assert!(entry.verdict);
        assert!(entry.labeled_at_ms > 0);
        assert_eq!(
            store::load_overrides(&data.0)
                .get(&hash)
                .and_then(|o| o.funkot),
            Some(true)
        );
    }

    #[test]
    fn set_label_impl_returns_error_when_label_and_library_replacements_fail() {
        let cache = TempDir::new("label-persist-failure-cache");
        let data = TempDir::new("label-persist-failure-data");
        let (track, analysis) = track_with_analysis(&cache.0);
        store_for(&track, &cache.0, &analysis);
        let mut history = store::History::new();
        history.insert(
            "unrelated".into(),
            store::PlayRecord {
                count: 1,
                last_played_ms: 2,
            },
        );
        store::save_history(&data.0, &history).unwrap();
        let labels = block_store_replacement(&data.0, "labels.json");
        let library = block_store_replacement(&data.0, "library.json");

        assert!(set_label_impl(&cache.0, &data.0, &track, Some(true)).is_err());

        assert_store_blocker_intact(&labels);
        assert_store_blocker_intact(&library);
        assert_eq!(store::load_history(&data.0), history);
    }

    #[test]
    fn set_label_impl_returns_error_when_label_replacement_fails_without_mirror_write() {
        let cache = TempDir::new("label-only-persist-failure-cache");
        let data = TempDir::new("label-only-persist-failure-data");
        let (track, analysis) = track_with_analysis(&cache.0);
        store_for(&track, &cache.0, &analysis);
        let hash = funkot_core::cache::content_hash(&track).unwrap();
        let mut overrides = store::Overrides::new();
        overrides.insert(
            hash.clone(),
            store::BarOverride {
                intro_bars: Some(8),
                funkot: Some(true),
                ..Default::default()
            },
        );
        store::save_overrides(&data.0, &overrides).unwrap();
        let library_before = std::fs::read(data.0.join("library.json")).unwrap();
        let labels = block_store_replacement(&data.0, "labels.json");

        let error = set_label_impl(&cache.0, &data.0, &track, Some(false))
            .err()
            .expect("failed label replacement must reject");

        assert!(error.contains("cannot persist labels"));
        assert_store_blocker_intact(&labels);
        assert_eq!(
            std::fs::read(data.0.join("library.json")).unwrap(),
            library_before
        );
        assert_eq!(
            store::load_overrides(&data.0)
                .get(&hash)
                .and_then(|entry| entry.intro_bars),
            Some(8)
        );
    }

    #[test]
    fn set_label_impl_keeps_label_when_mirror_is_unreadable() {
        let cache = TempDir::new("label-mirror-persist-failure-cache");
        let data = TempDir::new("label-mirror-persist-failure-data");
        let (track, analysis) = track_with_analysis(&cache.0);
        store_for(&track, &cache.0, &analysis);
        let hash = funkot_core::cache::content_hash(&track).unwrap();
        let mut labels = store::Labels::new();
        labels.insert(
            hash.clone(),
            store::TrackLabel {
                verdict: true,
                labeled_at_ms: 1,
            },
        );
        store::save_labels(&data.0, &labels).unwrap();
        let library = block_store_replacement(&data.0, "library.json");

        let error = set_label_impl(&cache.0, &data.0, &track, None)
            .err()
            .expect("failed mirror replacement must reject");

        assert!(error.contains("library.json"));
        assert_eq!(store::load_labels(&data.0), labels);
        assert_store_blocker_intact(&library);
    }

    #[test]
    fn set_label_impl_false_is_distinct_from_unlabeled() {
        let cache = TempDir::new("label-false-cache");
        let data = TempDir::new("label-false-data");
        let (track, analysis) = track_with_analysis(&cache.0);
        store_for(&track, &cache.0, &analysis);

        set_label_impl(&cache.0, &data.0, &track, Some(false)).unwrap();
        let hash = funkot_core::cache::content_hash(&track).unwrap();
        let labels = store::load_labels(&data.0);
        assert_eq!(labels.get(&hash).map(|l| l.verdict), Some(false));
        assert!(!labels.contains_key("never-labeled"));
    }

    #[test]
    fn set_label_impl_none_clears_label_and_removes_empty_override() {
        let cache = TempDir::new("label-clear-cache");
        let data = TempDir::new("label-clear-data");
        let (track, analysis) = track_with_analysis(&cache.0);
        store_for(&track, &cache.0, &analysis);

        set_label_impl(&cache.0, &data.0, &track, Some(true)).unwrap();
        let row = set_label_impl(&cache.0, &data.0, &track, None).unwrap();
        assert_eq!(row.label, None);

        let hash = funkot_core::cache::content_hash(&track).unwrap();
        assert!(!store::load_labels(&data.0).contains_key(&hash));
        assert!(!store::load_overrides(&data.0).contains_key(&hash));
    }

    #[test]
    fn set_label_impl_none_keeps_override_when_intro_bars_remain() {
        let cache = TempDir::new("label-keep-intro-cache");
        let data = TempDir::new("label-keep-intro-data");
        let (track, analysis) = track_with_analysis(&cache.0);
        store_for(&track, &cache.0, &analysis);
        let hash = funkot_core::cache::content_hash(&track).unwrap();

        let mut overrides = store::Overrides::new();
        overrides.insert(
            hash.clone(),
            store::BarOverride {
                intro_bars: Some(8),
                ..Default::default()
            },
        );
        store::save_overrides(&data.0, &overrides).unwrap();

        set_label_impl(&cache.0, &data.0, &track, Some(false)).unwrap();
        set_label_impl(&cache.0, &data.0, &track, None).unwrap();

        let entry = store::load_overrides(&data.0)
            .get(&hash)
            .cloned()
            .expect("override entry kept");
        assert_eq!(entry.intro_bars, Some(8));
        assert_eq!(entry.funkot, None);
        assert!(!store::load_labels(&data.0).contains_key(&hash));
    }

    #[test]
    fn clear_labels_impl_empties_labels_and_keeps_history_and_play_log() {
        let data = TempDir::new("clear-labels-data");
        let mut labels = store::Labels::new();
        labels.insert(
            "hash-a".into(),
            store::TrackLabel {
                verdict: true,
                labeled_at_ms: 1,
            },
        );
        store::save_labels(&data.0, &labels).unwrap();
        let mut history = store::History::new();
        history.insert(
            "hash-a".into(),
            store::PlayRecord {
                count: 3,
                last_played_ms: 99,
            },
        );
        store::save_history(&data.0, &history).unwrap();
        store::append_play_log(
            &data.0,
            &store::PlayLogEntry {
                at_ms: 99,
                hash: "hash-a".into(),
                origin: None,
            },
        )
        .unwrap();

        clear_labels_impl(&data.0).unwrap();

        assert!(store::load_labels(&data.0).is_empty());
        assert!(!store::load_history(&data.0).is_empty());
        assert_eq!(store::try_load_play_log(&data.0).unwrap().len(), 1);
    }

    #[test]
    fn clear_labels_impl_keeps_intro_bars() {
        let data = TempDir::new("clear-lh-keep-intro");
        let mut overrides = store::Overrides::new();
        overrides.insert(
            "hash-b".into(),
            store::BarOverride {
                intro_bars: Some(8),
                funkot: Some(false),
                ..Default::default()
            },
        );
        store::save_overrides(&data.0, &overrides).unwrap();

        clear_labels_impl(&data.0).unwrap();

        let entry = store::load_overrides(&data.0)
            .get("hash-b")
            .cloned()
            .expect("override kept");
        assert_eq!(entry.intro_bars, Some(8));
        assert_eq!(entry.funkot, None);
    }

    #[test]
    fn clear_labels_impl_removes_funkot_only_override() {
        let data = TempDir::new("clear-lh-funkot-only");
        let mut overrides = store::Overrides::new();
        overrides.insert(
            "hash-c".into(),
            store::BarOverride {
                funkot: Some(false),
                ..Default::default()
            },
        );
        store::save_overrides(&data.0, &overrides).unwrap();

        clear_labels_impl(&data.0).unwrap();

        assert!(!store::load_overrides(&data.0).contains_key("hash-c"));
    }

    #[test]
    fn clear_play_log_impl_clears_log_keeps_labels_and_history() {
        let data = TempDir::new("clear-playlog-data");
        let mut labels = store::Labels::new();
        labels.insert(
            "hash-a".into(),
            store::TrackLabel {
                verdict: true,
                labeled_at_ms: 1,
            },
        );
        store::save_labels(&data.0, &labels).unwrap();
        let mut history = store::History::new();
        history.insert(
            "hash-a".into(),
            store::PlayRecord {
                count: 3,
                last_played_ms: 99,
            },
        );
        store::save_history(&data.0, &history).unwrap();
        store::append_play_log(
            &data.0,
            &store::PlayLogEntry {
                at_ms: 99,
                hash: "hash-a".into(),
                origin: None,
            },
        )
        .unwrap();

        clear_play_log_impl(&data.0).unwrap();

        assert!(store::try_load_play_log(&data.0).unwrap().is_empty());
        assert!(!store::load_labels(&data.0).is_empty());
        assert!(!store::load_history(&data.0).is_empty());
    }

    fn arrivals_entry(hash: &str, first_seen: Option<&str>) -> store::HashIndexEntry {
        store::HashIndexEntry {
            metadata_version: 0,
            embedded_metadata: None,
            metadata_error: None,
            mtime_ms: 0,
            len: 0,
            hash: hash.into(),
            tags_cached: false,
            title: None,
            artist: None,
            first_seen: first_seen.map(str::to_string),
            added_order: None,
        }
    }

    #[test]
    fn clear_play_counts_folds_played_keeps_unplayed_stamp_and_keeps_play_log() {
        let data = TempDir::new("clear-lh-fold-ab");
        let mut index = store::HashIndex::new();
        index.insert(
            "/music/a.flac".into(),
            arrivals_entry("hash-a", Some("2026-01-01T00:00:00Z")),
        );
        index.insert(
            "/music/b.flac".into(),
            arrivals_entry("hash-b", Some("2026-01-02T00:00:00Z")),
        );
        store::save_hash_index(&data.0, &index).unwrap();
        let mut history = store::History::new();
        history.insert(
            "hash-a".into(),
            store::PlayRecord {
                count: 1,
                last_played_ms: 1,
            },
        );
        store::save_history(&data.0, &history).unwrap();
        store::append_play_log(
            &data.0,
            &store::PlayLogEntry {
                at_ms: 1,
                hash: "hash-a".into(),
                origin: None,
            },
        )
        .unwrap();

        clear_play_counts_impl(&data.0).unwrap();

        let loaded = store::load_hash_index(&data.0).index;
        assert!(loaded["/music/a.flac"].first_seen.is_none());
        assert_eq!(
            loaded["/music/b.flac"].first_seen.as_deref(),
            Some("2026-01-02T00:00:00Z")
        );
        assert!(store::load_history(&data.0).is_empty());
        assert_eq!(store::try_load_play_log(&data.0).unwrap().len(), 1);

        let settings = store::Settings {
            arrivals_baseline_done: true,
            ..Default::default()
        };
        store::save_settings(&data.0, &settings).unwrap();
        let after = list_new_arrivals_impl(&data.0).unwrap();
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].path, "/music/b.flac");
    }

    #[test]
    fn clear_play_counts_keeps_history_when_index_save_fails() {
        let data = TempDir::new("clear-lh-index-fail");
        let mut index = store::HashIndex::new();
        index.insert(
            "/music/a.flac".into(),
            arrivals_entry("hash-a", Some("2026-01-01T00:00:00Z")),
        );
        store::save_hash_index(&data.0, &index).unwrap();
        let mut history = store::History::new();
        history.insert(
            "hash-a".into(),
            store::PlayRecord {
                count: 1,
                last_played_ms: 1,
            },
        );
        store::save_history(&data.0, &history).unwrap();

        let err = clear_play_counts_with_index_save(
            &data.0,
            |_dir, _idx| Err(std::io::Error::other("injected index save failure")),
            &HISTORY_REVISION,
        )
        .unwrap_err();
        assert!(err.contains("hash-index"), "{err}");
        assert!(store::load_history(&data.0).contains_key("hash-a"));
        assert_eq!(
            store::load_hash_index(&data.0).index["/music/a.flac"]
                .first_seen
                .as_deref(),
            Some("2026-01-01T00:00:00Z")
        );
    }

    #[test]
    fn clear_play_counts_bumps_history_revision_on_success() {
        let data = TempDir::new("clear-lh-rev");
        let revision = AtomicU64::new(7);
        clear_play_counts_with_index_save(&data.0, store::save_hash_index, &revision).unwrap();
        assert_eq!(revision.load(Ordering::Relaxed), 8);
    }

    #[test]
    fn clear_track_play_count_clears_only_target_track_and_folds_arrival() {
        let data = TempDir::new("clear-track-count");
        let mut index = store::HashIndex::new();
        index.insert(
            "/music/a.flac".into(),
            arrivals_entry("hash-a", Some("2026-01-01T00:00:00Z")),
        );
        index.insert(
            "/music/b.flac".into(),
            arrivals_entry("hash-b", Some("2026-01-02T00:00:00Z")),
        );
        store::save_hash_index(&data.0, &index).unwrap();

        let mut history = store::History::new();
        history.insert(
            "hash-a".into(),
            store::PlayRecord {
                count: 5,
                last_played_ms: 10,
            },
        );
        history.insert(
            "hash-b".into(),
            store::PlayRecord {
                count: 3,
                last_played_ms: 20,
            },
        );
        store::save_history(&data.0, &history).unwrap();

        store::append_play_log(
            &data.0,
            &store::PlayLogEntry {
                at_ms: 10,
                hash: "hash-a".into(),
                origin: None,
            },
        )
        .unwrap();

        clear_track_play_count_impl(&data.0, "hash-a").unwrap();

        let loaded_history = store::load_history(&data.0);
        assert!(!loaded_history.contains_key("hash-a"));
        assert_eq!(loaded_history["hash-b"].count, 3);

        let loaded_index = store::load_hash_index(&data.0).index;
        assert!(loaded_index["/music/a.flac"].first_seen.is_none());
        assert_eq!(
            loaded_index["/music/b.flac"].first_seen.as_deref(),
            Some("2026-01-02T00:00:00Z")
        );

        assert_eq!(store::try_load_play_log(&data.0).unwrap().len(), 1);
    }

    #[test]
    fn clearing_play_counts_refuses_an_unreadable_history() {
        let data = TempDir::new("play-counts-unreadable-history");
        let path = data.0.join("history.json");
        std::fs::write(&path, b"{broken").unwrap();
        assert!(clear_play_counts_impl(&data.0).is_err());
        assert!(clear_track_play_count_impl(&data.0, "hash-a").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"{broken");
        let mut files: Vec<_> = std::fs::read_dir(&data.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        files.sort();
        assert_eq!(files, ["history.json", "history.lock"]);
    }

    #[test]
    fn record_heard_advances_revision_when_only_the_log_saves() {
        let data = TempDir::new("record-heard-partial");
        let path = data.0.join("history.json");
        std::fs::write(&path, b"{broken").unwrap();
        let revision = AtomicU64::new(3);
        let outcome = record_heard_in(&data.0, "hash-a", 10, None, &revision);
        assert!(outcome.log.saved);
        assert!(!outcome.counts.saved);
        assert!(outcome.counts.error.unwrap().contains("history.json"));
        assert_eq!(revision.load(Ordering::Relaxed), 4);
        assert_eq!(std::fs::read(&path).unwrap(), b"{broken");
        assert_eq!(store::try_load_play_log(&data.0).unwrap().len(), 1);
    }

    #[test]
    fn remove_play_log_entry_removes_only_target_row_keeps_history() {
        let data = TempDir::new("remove-log-entry");
        store::append_play_log(
            &data.0,
            &store::PlayLogEntry {
                at_ms: 100,
                hash: "hash-a".into(),
                origin: None,
            },
        )
        .unwrap();
        store::append_play_log(
            &data.0,
            &store::PlayLogEntry {
                at_ms: 200,
                hash: "hash-a".into(),
                origin: None,
            },
        )
        .unwrap();

        let mut history = store::History::new();
        history.insert(
            "hash-a".into(),
            store::PlayRecord {
                count: 2,
                last_played_ms: 200,
            },
        );
        store::save_history(&data.0, &history).unwrap();

        remove_play_log_entry_impl(&data.0, 100).unwrap();

        let log = store::try_load_play_log(&data.0).unwrap();
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].at_ms, 200);

        assert_eq!(store::load_history(&data.0)["hash-a"].count, 2);
    }

    #[test]
    fn list_new_arrivals_impl_folds_and_returns_unplayed() {
        let data = TempDir::new("list-arrivals");
        store::save_settings(
            &data.0,
            &store::Settings {
                arrivals_baseline_done: true,
                ..Default::default()
            },
        )
        .unwrap();
        let mut index = store::HashIndex::new();
        index.insert(
            "/music/a.flac".into(),
            arrivals_entry("hash-a", Some("2026-01-02T00:00:00Z")),
        );
        index.insert(
            "/music/b.flac".into(),
            arrivals_entry("hash-b", Some("2026-01-01T00:00:00Z")),
        );
        store::save_hash_index(&data.0, &index).unwrap();
        let mut history = store::History::new();
        history.insert(
            "hash-a".into(),
            store::PlayRecord {
                count: 1,
                last_played_ms: 1,
            },
        );
        store::save_history(&data.0, &history).unwrap();

        let got = list_new_arrivals_impl(&data.0).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].path, "/music/b.flac");
        assert!(store::load_hash_index(&data.0).index["/music/a.flac"]
            .first_seen
            .is_none());
    }

    #[test]
    fn list_new_arrivals_impl_errs_when_index_missing() {
        let data = TempDir::new("list-arrivals-missing");
        store::save_settings(
            &data.0,
            &store::Settings {
                arrivals_baseline_done: true,
                ..Default::default()
            },
        )
        .unwrap();
        let err = list_new_arrivals_impl(&data.0).unwrap_err();
        assert!(err.contains("arrivals_index_unavailable"), "{err}");
    }

    #[test]
    fn list_new_arrivals_impl_errs_when_baseline_not_done() {
        let data = TempDir::new("list-arrivals-no-baseline");
        store::save_settings(
            &data.0,
            &store::Settings {
                arrivals_baseline_done: false,
                ..Default::default()
            },
        )
        .unwrap();
        let mut index = store::HashIndex::new();
        index.insert(
            "/music/a.flac".into(),
            arrivals_entry("hash-a", Some("2026-01-01T00:00:00Z")),
        );
        store::save_hash_index(&data.0, &index).unwrap();

        let err = list_new_arrivals_impl(&data.0).unwrap_err();
        assert!(err.contains("arrivals_index_unavailable"), "{err}");
    }

    #[test]
    fn list_new_arrivals_impl_ok_empty_when_no_stamps() {
        let data = TempDir::new("list-arrivals-empty");
        store::save_settings(
            &data.0,
            &store::Settings {
                arrivals_baseline_done: true,
                ..Default::default()
            },
        )
        .unwrap();
        let mut index = store::HashIndex::new();
        index.insert("/music/a.flac".into(), arrivals_entry("hash-a", None));
        store::save_hash_index(&data.0, &index).unwrap();

        let got = list_new_arrivals_impl(&data.0).unwrap();
        assert!(got.is_empty());
    }

    #[test]
    fn queue_new_arrivals_with_orders_and_releases_save_lock() {
        let data = TempDir::new("queue-arrivals-order-data");
        let cache = TempDir::new("queue-arrivals-order-cache");
        store::save_settings(
            &data.0,
            &store::Settings {
                arrivals_baseline_done: true,
                ..Default::default()
            },
        )
        .unwrap();
        let mut index = store::HashIndex::new();
        index.insert(
            "/music/z.flac".into(),
            arrivals_entry("hz", Some("2026-01-01T00:00:00Z")),
        );
        index.insert(
            "/music/a.flac".into(),
            arrivals_entry("ha", Some("2026-01-01T00:00:00Z")),
        );
        index.insert(
            "/music/m.flac".into(),
            arrivals_entry("hm", Some("2026-01-02T00:00:00Z")),
        );
        index.insert(
            "/music/r.flac".into(),
            arrivals_entry("hr", Some("2026-01-01T00:00:00Z")),
        );
        store::save_hash_index(&data.0, &index).unwrap();

        let q = queue::new_shared_queue();
        queue::enqueue(&q, PathBuf::from("/music/r.flac"));
        queue::enqueue(&q, PathBuf::from("/music/old.flac"));
        let mut source = HostSource::new(
            Arc::clone(&q),
            queue::DrainPolicy::ContinueFolder {
                tracks: Vec::new(),
                pos: 0,
            },
        );
        assert_eq!(source.next(), Some((0, PathBuf::from("/music/r.flac"))));

        let in_flight = vec![QueueItem::manual(PathBuf::from("/music/z.flac"))];
        let added = queue_new_arrivals_with(&data.0, &cache.0, &q, true, &in_flight).unwrap();
        assert_eq!(added, 2);

        let (reserved, pending) = queue::state_snapshot(&q);
        assert_eq!(reserved, None);
        assert_eq!(
            queue::reserved_track(&q),
            Some(PathBuf::from("/music/r.flac"))
        );
        assert_eq!(
            pending
                .iter()
                .map(|item| item.path.clone())
                .collect::<Vec<_>>(),
            vec![
                PathBuf::from("/music/r.flac"),
                PathBuf::from("/music/old.flac"),
                PathBuf::from("/music/a.flac"),
                PathBuf::from("/music/m.flac"),
            ]
        );
        assert_eq!(
            queue_new_arrivals_with(&data.0, &cache.0, &q, true, &in_flight).unwrap(),
            0
        );
    }

    #[test]
    fn enqueue_many_with_keeps_the_given_order_after_the_manual_block() {
        let data = TempDir::new("enqueue-many-order-data");
        let cache = TempDir::new("enqueue-many-order-cache");
        let q = queue::new_shared_queue();
        queue::enqueue(&q, PathBuf::from("/music/already.flac"));

        let result = enqueue_many_with(
            &data.0,
            &cache.0,
            &q,
            true,
            &[],
            &[
                "/music/c.flac".to_string(),
                "/music/a.flac".to_string(),
                "/music/b.flac".to_string(),
            ],
        );

        assert_eq!(
            result,
            EnqueueManyResult {
                added: 3,
                rejected: 0,
                skipped: 0,
            }
        );
        assert_eq!(
            queue::snapshot(&q),
            vec![
                PathBuf::from("/music/already.flac"),
                PathBuf::from("/music/c.flac"),
                PathBuf::from("/music/a.flac"),
                PathBuf::from("/music/b.flac"),
            ]
        );
    }

    #[test]
    fn enqueue_many_with_counts_already_queued_as_skipped() {
        let data = TempDir::new("enqueue-many-skip-data");
        let cache = TempDir::new("enqueue-many-skip-cache");
        let q = queue::new_shared_queue();
        queue::enqueue(&q, PathBuf::from("/music/a.flac"));
        let in_flight = vec![QueueItem::manual(PathBuf::from("/music/b.flac"))];

        let result = enqueue_many_with(
            &data.0,
            &cache.0,
            &q,
            true,
            &in_flight,
            &[
                "/music/a.flac".to_string(),
                "/music/b.flac".to_string(),
                "/music/c.flac".to_string(),
                "/music/c.flac".to_string(),
            ],
        );

        assert_eq!(
            result,
            EnqueueManyResult {
                added: 1,
                rejected: 0,
                skipped: 3,
            }
        );
        assert_eq!(
            queue::snapshot(&q),
            vec![
                PathBuf::from("/music/a.flac"),
                PathBuf::from("/music/c.flac"),
            ]
        );
    }

    #[test]
    fn enqueue_many_with_counts_the_non_funkot_gate_instead_of_failing() {
        let data = TempDir::new("enqueue-many-gate-data");
        let cache = TempDir::new("enqueue-many-gate-cache");

        let (non_funkot, mut analysis) = track_with_analysis(&cache.0);
        analysis.is_funkot = false;
        store_for(&non_funkot, &cache.0, &analysis);
        let nf_hash = funkot_core::cache::content_hash(&non_funkot).unwrap();
        let nf_path = non_funkot.to_string_lossy().into_owned();

        let unanalysed = cache.0.join("unanalysed.wav");
        std::fs::write(&unanalysed, vec![9u8; 4096]).unwrap();
        let ua_path = unanalysed.to_string_lossy().into_owned();

        let mut index = store::HashIndex::new();
        index.insert(nf_path.clone(), arrivals_entry(&nf_hash, None));
        index.insert(ua_path.clone(), arrivals_entry("hash-unanalysed", None));
        store::save_hash_index(&data.0, &index).unwrap();

        let q = queue::new_shared_queue();
        let result = enqueue_many_with(
            &data.0,
            &cache.0,
            &q,
            false,
            &[],
            &[nf_path.clone(), ua_path.clone()],
        );

        assert_eq!(
            result,
            EnqueueManyResult {
                added: 1,
                rejected: 1,
                skipped: 0,
            }
        );
        assert_eq!(queue::snapshot(&q), vec![PathBuf::from(&ua_path)]);
    }

    #[test]
    fn enqueue_many_with_nothing_selected_is_all_zeros() {
        let data = TempDir::new("enqueue-many-empty-data");
        let cache = TempDir::new("enqueue-many-empty-cache");
        let q = queue::new_shared_queue();
        assert_eq!(
            enqueue_many_with(&data.0, &cache.0, &q, true, &[], &[]),
            EnqueueManyResult {
                added: 0,
                rejected: 0,
                skipped: 0,
            }
        );
        assert!(queue::snapshot(&q).is_empty());
    }

    #[test]
    fn queue_new_arrivals_with_applies_non_funkot_gate() {
        let data = TempDir::new("queue-arrivals-gate-data");
        let cache = TempDir::new("queue-arrivals-gate-cache");
        store::save_settings(
            &data.0,
            &store::Settings {
                arrivals_baseline_done: true,
                ..Default::default()
            },
        )
        .unwrap();

        let (non_funkot, mut analysis) = track_with_analysis(&cache.0);
        analysis.is_funkot = false;
        store_for(&non_funkot, &cache.0, &analysis);
        let nf_hash = funkot_core::cache::content_hash(&non_funkot).unwrap();
        let nf_path = non_funkot.to_string_lossy().into_owned();

        let unanalysed = cache.0.join("unanalysed.wav");
        std::fs::write(&unanalysed, vec![9u8; 4096]).unwrap();
        let ua_path = unanalysed.to_string_lossy().into_owned();

        let mut index = store::HashIndex::new();
        index.insert(
            nf_path.clone(),
            arrivals_entry(&nf_hash, Some("2026-01-01T00:00:00Z")),
        );
        index.insert(
            ua_path.clone(),
            arrivals_entry("hash-unanalysed", Some("2026-01-02T00:00:00Z")),
        );
        store::save_hash_index(&data.0, &index).unwrap();

        let q = queue::new_shared_queue();
        let added = queue_new_arrivals_with(&data.0, &cache.0, &q, false, &[]).unwrap();
        assert_eq!(added, 1);
        assert_eq!(queue::snapshot(&q), vec![PathBuf::from(&ua_path)]);
    }

    #[test]
    fn queue_new_arrivals_with_excludes_now_playing() {
        let data = TempDir::new("queue-arrivals-now-data");
        let cache = TempDir::new("queue-arrivals-now-cache");
        store::save_settings(
            &data.0,
            &store::Settings {
                arrivals_baseline_done: true,
                ..Default::default()
            },
        )
        .unwrap();
        let mut index = store::HashIndex::new();
        index.insert(
            "/music/now.flac".into(),
            arrivals_entry("hn", Some("2026-01-01T00:00:00Z")),
        );
        index.insert(
            "/music/new.flac".into(),
            arrivals_entry("hx", Some("2026-01-02T00:00:00Z")),
        );
        store::save_hash_index(&data.0, &index).unwrap();

        {
            let mut now = control().now.lock().unwrap();
            now.now = Some(PathBuf::from("/music/now.flac"));
        }
        let q = queue::new_shared_queue();
        let added = queue_new_arrivals_with(&data.0, &cache.0, &q, true, &[]).unwrap();
        assert_eq!(added, 1);
        assert_eq!(queue::snapshot(&q), vec![PathBuf::from("/music/new.flac")]);
        control().now.lock().unwrap().now = None;
    }

    #[test]
    fn set_folder_label_impl_recurses_and_skips_non_audio() {
        let data = TempDir::new("folder-label-data");
        let music = TempDir::new("folder-label-music");
        std::fs::write(music.0.join("a.wav"), vec![1u8; 4096]).unwrap();
        std::fs::create_dir_all(music.0.join("sub").join("nested")).unwrap();
        std::fs::write(music.0.join("sub").join("b.wav"), vec![2u8; 4096]).unwrap();
        std::fs::write(
            music.0.join("sub").join("nested").join("c.mp3"),
            vec![3u8; 4096],
        )
        .unwrap();
        std::fs::write(music.0.join("readme.txt"), b"not audio").unwrap();
        std::fs::write(music.0.join("sub").join("notes.md"), b"skip").unwrap();

        let (scanned, _) = scan_tracks(&music.0).unwrap();
        assert_eq!(scanned.len(), 3, "scan_tracks paths: {scanned:?}");
        let (count, undo) = set_folder_label_impl(&data.0, &music.0, true).unwrap();
        assert_eq!(count, 3);
        assert_eq!(undo.len(), 3);
        assert_eq!(store::load_labels(&data.0).len(), 3);
        assert!(store::load_labels(&data.0).values().all(|l| l.verdict));
    }

    #[test]
    fn set_folder_label_impl_returns_error_when_label_and_library_replacements_fail() {
        let data = TempDir::new("folder-label-persist-failure-data");
        let music = TempDir::new("folder-label-persist-failure-music");
        std::fs::write(music.0.join("track.wav"), vec![0u8; 4096]).unwrap();
        let mut history = store::History::new();
        history.insert(
            "unrelated".into(),
            store::PlayRecord {
                count: 1,
                last_played_ms: 2,
            },
        );
        store::save_history(&data.0, &history).unwrap();
        let labels = block_store_replacement(&data.0, "labels.json");
        let library = block_store_replacement(&data.0, "library.json");

        assert!(set_folder_label_impl(&data.0, &music.0, true).is_err());

        assert_store_blocker_intact(&labels);
        assert_store_blocker_intact(&library);
        assert_eq!(store::load_history(&data.0), history);
    }

    #[test]
    fn set_folder_label_impl_returns_error_when_label_replacement_fails_without_mirror_write() {
        let data = TempDir::new("folder-label-only-persist-failure-data");
        let music = TempDir::new("folder-label-only-persist-failure-music");
        let track = music.0.join("track.wav");
        std::fs::write(&track, vec![0u8; 4096]).unwrap();
        let hash = store::resolve_content_hash(&track, &mut store::HashIndex::new()).unwrap();
        let mut overrides = store::Overrides::new();
        overrides.insert(
            hash.clone(),
            store::BarOverride {
                intro_bars: Some(8),
                funkot: Some(true),
                ..Default::default()
            },
        );
        store::save_overrides(&data.0, &overrides).unwrap();
        let library_before = std::fs::read(data.0.join("library.json")).unwrap();
        let labels = block_store_replacement(&data.0, "labels.json");

        let error = set_folder_label_impl(&data.0, &music.0, false).unwrap_err();

        assert!(error.contains("cannot persist labels"));
        assert_store_blocker_intact(&labels);
        assert_eq!(
            std::fs::read(data.0.join("library.json")).unwrap(),
            library_before
        );
        assert_eq!(
            store::load_overrides(&data.0)
                .get(&hash)
                .and_then(|entry| entry.intro_bars),
            Some(8)
        );
    }

    #[test]
    fn set_folder_label_impl_keeps_labels_when_mirror_is_unreadable() {
        let data = TempDir::new("folder-label-mirror-persist-failure-data");
        let music = TempDir::new("folder-label-mirror-persist-failure-music");
        let track = music.0.join("track.wav");
        std::fs::write(&track, vec![0u8; 4096]).unwrap();
        let hash = store::resolve_content_hash(&track, &mut store::HashIndex::new()).unwrap();
        let mut labels = store::Labels::new();
        labels.insert(
            hash.clone(),
            store::TrackLabel {
                verdict: true,
                labeled_at_ms: 1,
            },
        );
        store::save_labels(&data.0, &labels).unwrap();
        let library = block_store_replacement(&data.0, "library.json");

        let error = set_folder_label_impl(&data.0, &music.0, false).unwrap_err();

        assert!(error.contains("library.json"));
        assert_eq!(store::load_labels(&data.0), labels);
        assert_store_blocker_intact(&library);
    }

    #[test]
    fn undo_folder_label_restores_previous_state() {
        let cache = TempDir::new("folder-undo-cache");
        let data = TempDir::new("folder-undo-data");
        let music = TempDir::new("folder-undo-music");
        std::fs::write(music.0.join("a.wav"), vec![1u8; 4096]).unwrap();
        std::fs::write(music.0.join("b.wav"), vec![2u8; 4096]).unwrap();
        std::fs::write(music.0.join("c.mp3"), vec![3u8; 4096]).unwrap();

        let a = music.0.join("a.wav");
        set_label_impl(&cache.0, &data.0, &a, Some(false)).unwrap();
        let before = store::load_labels(&data.0);
        assert_eq!(before.len(), 1);

        let (count, undo) = set_folder_label_impl(&data.0, &music.0, true).unwrap();
        assert_eq!(count, 3);
        assert_eq!(store::load_labels(&data.0).len(), 3);

        assert_eq!(undo_folder_label_impl(&data.0, &undo).unwrap(), 3);
        let after = store::load_labels(&data.0);
        assert_eq!(after.len(), 1, "b and c must go back to unlabeled");
        let hash =
            store::resolve_content_hash(&a, &mut store::load_hash_index(&data.0).index).unwrap();
        assert_eq!(after.get(&hash).map(|l| l.verdict), Some(false));
        assert_eq!(
            store::load_overrides(&data.0)
                .get(&hash)
                .and_then(|o| o.funkot),
            Some(false),
            "the library.json mirror must follow the label back"
        );
    }

    #[test]
    fn undo_folder_label_keeps_manual_bars() {
        let data = TempDir::new("folder-undo-bars-data");
        let music = TempDir::new("folder-undo-bars-music");
        std::fs::write(music.0.join("a.wav"), vec![7u8; 4096]).unwrap();

        let (_, undo) = set_folder_label_impl(&data.0, &music.0, true).unwrap();
        assert_eq!(undo.len(), 1);

        let mut overrides = store::load_overrides(&data.0);
        overrides.get_mut(&undo[0].hash).unwrap().intro_bars = Some(32);
        store::save_overrides(&data.0, &overrides).unwrap();

        undo_folder_label_impl(&data.0, &undo).unwrap();
        let after = store::load_overrides(&data.0);
        let entry = after.get(&undo[0].hash).expect("entry kept for the bars");
        assert_eq!(entry.intro_bars, Some(32));
        assert_eq!(entry.funkot, None);
        assert!(store::load_labels(&data.0).is_empty());
    }

    #[test]
    fn label_stats_impl_matches_music_dir_and_verdicts() {
        let data = TempDir::new("label-stats-data");
        let music = TempDir::new("label-stats-music");
        std::fs::write(music.0.join("a.wav"), vec![10u8; 4096]).unwrap();
        std::fs::write(music.0.join("b.wav"), vec![20u8; 4096]).unwrap();
        std::fs::write(music.0.join("c.mp3"), vec![30u8; 4096]).unwrap();

        set_folder_label_impl(&data.0, &music.0, true).unwrap();
        let a = music.0.join("a.wav");
        let cache = TempDir::new("label-stats-cache");
        set_label_impl(&cache.0, &data.0, &a, Some(false)).unwrap();

        let stats = label_stats_impl(&data.0, Some(music.0.as_path()));
        let expected_total = scan_tracks(&music.0).unwrap().0.len();
        assert_eq!(stats.total, expected_total);
        assert_eq!(stats.labeled, 3);
        assert_eq!(stats.funkot, 2);
        assert_eq!(stats.not_funkot, 1);
        assert_eq!(label_stats_impl(&data.0, None).total, 0);
    }

    #[test]
    fn set_label_survives_reload() {
        let cache = TempDir::new("label-reload-cache");
        let data = TempDir::new("label-reload-data");
        let (track, analysis) = track_with_analysis(&cache.0);
        store_for(&track, &cache.0, &analysis);

        set_label_impl(&cache.0, &data.0, &track, Some(false)).unwrap();
        let hash = funkot_core::cache::content_hash(&track).unwrap();
        let reloaded = store::load_labels(&data.0);
        assert_eq!(reloaded.get(&hash).map(|l| l.verdict), Some(false));
        assert!(reloaded[&hash].labeled_at_ms > 0);
        assert_eq!(
            store::load_overrides(&data.0)
                .get(&hash)
                .and_then(|o| o.funkot),
            Some(false)
        );
    }
}

#[cfg(test)]
mod scan_tracks_tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "funkot-player-scan-tracks-test-{name}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn touch(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"x").unwrap();
    }

    #[test]
    fn finds_tracks_in_nested_subdirectories() {
        let dir = TempDir::new("nested");
        touch(&dir.0.join("top.wav"));
        touch(&dir.0.join("a").join("mid.mp3"));
        touch(&dir.0.join("a").join("b").join("deep.flac"));

        let (found, _) = scan_tracks(&dir.0).unwrap();
        assert_eq!(
            found,
            vec![
                dir.0.join("a").join("b").join("deep.flac"),
                dir.0.join("a").join("mid.mp3"),
                dir.0.join("top.wav"),
            ]
        );
    }

    #[test]
    fn ignores_dot_prefixed_directories() {
        let dir = TempDir::new("dot-dir");
        touch(&dir.0.join(".hidden").join("track.wav"));
        touch(&dir.0.join("visible.wav"));

        let (found, _) = scan_tracks(&dir.0).unwrap();
        assert_eq!(found, vec![dir.0.join("visible.wav")]);
    }

    #[test]
    fn ignores_dot_prefixed_files() {
        let dir = TempDir::new("dot-file");
        touch(&dir.0.join(".track.wav"));
        touch(&dir.0.join("track.wav"));

        let (found, _) = scan_tracks(&dir.0).unwrap();
        assert_eq!(found, vec![dir.0.join("track.wav")]);
    }

    #[test]
    fn ignores_unsupported_extensions() {
        let dir = TempDir::new("unsupported");
        touch(&dir.0.join("notes.txt"));
        touch(&dir.0.join("track.wav"));

        let (found, _) = scan_tracks(&dir.0).unwrap();
        assert_eq!(found, vec![dir.0.join("track.wav")]);
    }

    #[test]
    fn result_is_sorted() {
        let dir = TempDir::new("sorted");
        touch(&dir.0.join("z.wav"));
        touch(&dir.0.join("m.wav"));
        touch(&dir.0.join("a.wav"));

        let (found, _) = scan_tracks(&dir.0).unwrap();
        let mut expected = found.clone();
        expected.sort();
        assert_eq!(found, expected);
        assert_eq!(
            found,
            vec![
                dir.0.join("a.wav"),
                dir.0.join("m.wav"),
                dir.0.join("z.wav"),
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn does_not_follow_symlinked_directories() {
        let dir = TempDir::new("symlink");
        let real = TempDir::new("symlink-target");
        touch(&real.0.join("outside.wav"));
        touch(&dir.0.join("inside.wav"));

        std::os::unix::fs::symlink(&real.0, dir.0.join("linked")).unwrap();

        let (found, _) = scan_tracks(&dir.0).unwrap();
        assert_eq!(found, vec![dir.0.join("inside.wav")]);
    }

    #[test]
    fn same_basename_in_different_subdirs_both_survive() {
        let dir = TempDir::new("same-basename");
        touch(&dir.0.join("a").join("01.mp3"));
        touch(&dir.0.join("b").join("01.mp3"));

        let (found, _) = scan_tracks(&dir.0).unwrap();
        assert_eq!(
            found,
            vec![
                dir.0.join("a").join("01.mp3"),
                dir.0.join("b").join("01.mp3"),
            ]
        );
        assert_eq!(
            file_name_str(&found[0]),
            file_name_str(&found[1]),
            "file names collide, which is exactly why PlayerState must key on path_str instead"
        );
    }

    #[test]
    fn playback_track_count_accepts_one_track() {
        let dir = Path::new("/music");
        assert_eq!(
            ensure_tracks_available(&[dir.join("only.mp3")], dir),
            Ok(())
        );
    }

    #[test]
    fn playback_track_count_rejects_an_empty_library() {
        let dir = Path::new("/music");
        assert_eq!(
            ensure_tracks_available(&[], dir),
            Err("need >= 1 track in /music, found 0".into())
        );
    }
}

#[cfg(test)]
mod arrivals_settings_rmw_tests {
    use super::*;
    use std::sync::{Arc, Barrier, Mutex, MutexGuard};

    pub(crate) static ALLOW_NON_FUNKOT_LOCK: Mutex<()> = Mutex::new(());

    fn lock_allow_non_funkot() -> MutexGuard<'static, ()> {
        ALLOW_NON_FUNKOT_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "funkot-player-arrivals-rmw-{name}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn refresh_baseline_commit_and_allow_false_both_orders() {
        let _allow = lock_allow_non_funkot();
        for setter_first in [true, false] {
            let dir = TempDir::new(&format!("baseline-allow-{setter_first}"));
            let settings = store::Settings {
                arrivals_baseline_done: false,
                allow_non_funkot: true,
                ..Default::default()
            };
            store::save_settings(&dir.0, &settings).unwrap();

            let barrier = Arc::new(Barrier::new(2));
            let data_a = dir.0.clone();
            let data_b = dir.0.clone();
            let b1 = barrier.clone();
            let b2 = barrier.clone();

            let commit = std::thread::spawn(move || {
                if setter_first {
                    b1.wait();
                }
                mark_arrivals_baseline_done(&data_a).unwrap();
                if !setter_first {
                    b1.wait();
                }
            });
            let setter = std::thread::spawn(move || {
                if !setter_first {
                    b2.wait();
                }
                with_settings_rmw_then(
                    &data_b,
                    |s| s.allow_non_funkot = false,
                    |_| {
                        ALLOW_NON_FUNKOT.store(false, Ordering::Relaxed);
                    },
                )
                .unwrap();
                if setter_first {
                    b2.wait();
                }
            });
            commit.join().unwrap();
            setter.join().unwrap();

            let final_s = store::load_settings(&dir.0);
            assert!(
                final_s.arrivals_baseline_done,
                "setter_first={setter_first}"
            );
            assert!(!final_s.allow_non_funkot, "setter_first={setter_first}");
        }
    }

    #[test]
    fn refresh_baseline_commit_and_labeling_mode_both_kept() {
        let dir = TempDir::new("baseline-labeling");
        let settings = store::Settings {
            arrivals_baseline_done: false,
            labeling_mode: false,
            ..Default::default()
        };
        store::save_settings(&dir.0, &settings).unwrap();

        let barrier = Arc::new(Barrier::new(2));
        let data_a = dir.0.clone();
        let data_b = dir.0.clone();
        let b1 = barrier.clone();
        let b2 = barrier.clone();

        let commit = std::thread::spawn(move || {
            b1.wait();
            mark_arrivals_baseline_done(&data_a).unwrap();
        });
        let setter = std::thread::spawn(move || {
            b2.wait();
            with_settings_rmw(&data_b, |s| s.labeling_mode = true).unwrap();
        });
        commit.join().unwrap();
        setter.join().unwrap();

        let final_s = store::load_settings(&dir.0);
        assert!(final_s.arrivals_baseline_done);
        assert!(final_s.labeling_mode);
    }

    #[test]
    fn consecutive_allow_setters_match_disk_and_atomic() {
        let _allow = lock_allow_non_funkot();
        let dir = TempDir::new("allow-consecutive");
        store::save_settings(&dir.0, &store::Settings::default()).unwrap();
        for allow in [false, true, false, true, false] {
            with_settings_rmw_then(
                &dir.0,
                |s| s.allow_non_funkot = allow,
                |_| {
                    ALLOW_NON_FUNKOT.store(allow, Ordering::Relaxed);
                },
            )
            .unwrap();
            assert_eq!(store::load_settings(&dir.0).allow_non_funkot, allow);
            assert_eq!(ALLOW_NON_FUNKOT.load(Ordering::Relaxed), allow);
        }
    }

    #[test]
    fn legacy_queue_conflict_keeps_library_commit_available_and_baseline_pending() {
        let dir = TempDir::new("library-legacy-conflict");
        let queue = vec![QueueItem::manual(PathBuf::from("/synthetic/player.flac"))];
        let catalog = playlists::Catalog {
            normal: Some(playlists::NormalResume {
                items: vec![QueueItem::manual(PathBuf::from("/synthetic/playlist.flac"))],
                folder_pos: None,
            }),
            ..Default::default()
        };
        let originals = [
            ("queue.json", serde_json::to_vec(&queue).unwrap()),
            ("playlists.json", serde_json::to_vec(&catalog).unwrap()),
        ];
        for (name, bytes) in &originals {
            std::fs::write(dir.0.join(name), bytes).unwrap();
        }
        assert!(playback_state::PlaybackStore::open(&dir.0)
            .snapshot()
            .is_err());
        commit_arrivals_after_scan(
            &dir.0,
            &store::HashIndex::new(),
            store::ArrivalsCommitPlan {
                save_index: true,
                mark_baseline_done: true,
            },
            store::save_hash_index,
            mark_arrivals_baseline_done,
        )
        .expect("detected tracks must remain available during queue recovery");
        assert_eq!(
            store::load_hash_index(&dir.0).provenance,
            store::HashIndexProvenance::Loaded
        );
        assert!(!store::load_settings(&dir.0).arrivals_baseline_done);
        assert!(!dir.0.join("playback-state.json").exists());
        for (name, bytes) in originals {
            assert_eq!(std::fs::read(dir.0.join(name)).unwrap(), bytes);
        }
    }

    #[test]
    fn baseline_flag_save_failure_makes_commit_fail() {
        let dir = TempDir::new("baseline-save-fail");
        let index = store::HashIndex::new();
        let plan = store::ArrivalsCommitPlan {
            save_index: true,
            mark_baseline_done: true,
        };
        let err =
            commit_arrivals_after_scan(&dir.0, &index, plan, store::save_hash_index, |_data| {
                Err("injected baseline save failure".into())
            });
        assert!(err.is_err());
        assert!(store::load_hash_index(&dir.0).provenance == store::HashIndexProvenance::Loaded);
        assert!(!store::load_settings(&dir.0).arrivals_baseline_done);
    }

    #[test]
    fn incomplete_recovery_commit_does_not_save_index() {
        let dir = TempDir::new("incomplete-no-save");
        let mut index = store::HashIndex::new();
        index.insert(
            "/music/partial.flac".into(),
            store::HashIndexEntry {
                metadata_version: 0,
                embedded_metadata: None,
                metadata_error: None,
                mtime_ms: 1,
                len: 1,
                hash: "p".into(),
                tags_cached: false,
                title: None,
                artist: None,
                first_seen: None,
                added_order: None,
            },
        );
        let plan = store::arrivals_commit_plan(store::ArrivalsKind::Recovery, false);
        commit_arrivals_after_scan(
            &dir.0,
            &index,
            plan,
            store::save_hash_index,
            mark_arrivals_baseline_done,
        )
        .unwrap();
        assert_eq!(
            store::load_hash_index(&dir.0).provenance,
            store::HashIndexProvenance::Missing
        );
        assert!(!store::load_settings(&dir.0).arrivals_baseline_done);
    }
}

fn analyze_these(app: &tauri::AppHandle, pending: Vec<PathBuf>, cache_dir: &Path, data_dir: &Path) {
    if pending.is_empty() {
        return;
    }
    log::info!("{} track(s) need analysis", pending.len());
    spawn_analysis_workers(app, pending, cache_dir, data_dir);
}

#[derive(serde::Serialize, Clone)]
struct LibraryScanProgress {
    #[serde(rename = "scanId")]
    scan_id: u64,
    phase: String,
    found: usize,
    done: usize,
}

#[derive(serde::Serialize)]
struct LibraryScanResult {
    #[serde(rename = "scanId")]
    scan_id: u64,
    rows: Vec<TrackRow>,
    persistence_error: Option<String>,
}

struct ScannedLibrary {
    reply: LibraryScanResult,
    pending_analysis: Vec<PathBuf>,
}

#[tauri::command]
fn refresh_library(
    app: tauri::AppHandle,
    kick_analysis: bool,
) -> Result<LibraryScanResult, String> {
    use tauri::Emitter;
    let _index_guard = INDEX_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let dirs = resolve_dirs(&app)?;
    if dirs.music_dir_needed {
        tag_service::publish(Path::new(&dirs.data_dir), Default::default());
        return Ok(LibraryScanResult {
            scan_id: library().scan().id,
            rows: Vec::new(),
            persistence_error: None,
        });
    }
    let music_dir = PathBuf::from(&dirs.music_dir);
    let cache_dir = PathBuf::from(&dirs.cache_dir);
    let data_dir = PathBuf::from(&dirs.data_dir);
    let result = scan_library_under_index_lock(&music_dir, &cache_dir, &data_dir, |progress| {
        let _ = app.emit("library-scan", progress);
    })?;
    if kick_analysis && library().start_analysis()? {
        analyze_these(&app, result.pending_analysis, &cache_dir, &data_dir);
    }
    Ok(result.reply)
}

fn scan_library_under_index_lock(
    music_dir: &Path,
    cache_dir: &Path,
    data_dir: &Path,
    mut progress: impl FnMut(LibraryScanProgress),
) -> Result<ScannedLibrary, String> {
    let scan = library().scan();
    let baseline_done = store::load_settings(data_dir).arrivals_baseline_done;

    progress(LibraryScanProgress {
        scan_id: scan.id,
        phase: "walking".into(),
        found: 0,
        done: 0,
    });

    let listing = funkot_player_core::library_core::scan_tracks(&runtime().media, music_dir)?;
    let mut errors = Vec::new();
    let _saving = SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let overrides = store::try_load_overrides(data_dir).unwrap_or_else(|e| {
        errors.push(e.to_string());
        store::Overrides::new()
    });
    let labels = store::try_load_labels(data_dir).unwrap_or_else(|e| {
        errors.push(e.to_string());
        store::Labels::new()
    });
    drop(_saving);
    let history = store::load_history(data_dir);
    let loaded_index = store::load_hash_index(data_dir);
    let provenance = loaded_index.provenance;
    let mut hash_index = loaded_index.index;
    let original_index =
        (provenance == store::HashIndexProvenance::Loaded).then(|| hash_index.clone());
    let scan_now = store::utc_rfc3339_now();
    let found = listing.files.len();

    progress(LibraryScanProgress {
        scan_id: scan.id,
        phase: "hashing".into(),
        found,
        done: 0,
    });

    let mut rows: Vec<TrackRow> = Vec::with_capacity(found);
    let mut last_progress = Instant::now();
    let kind = store::arrivals_kind(baseline_done, provenance);
    let indexed = funkot_player_core::library_core::arrivals::index_listing(
        &mut hash_index,
        &listing,
        kind,
        &scan_now,
        |path, hash_index| {
            let (hash, tags) = match store::resolve_library_file(path, hash_index) {
                Ok(resolved) => {
                    let tags = CachedTags {
                        title: resolved.title,
                        artist: resolved.artist,
                    };
                    if hash_index
                        .get(path.to_string_lossy().as_ref())
                        .is_some_and(|e| e.tags_cached)
                    {
                        TAG_CACHE
                            .lock()
                            .unwrap()
                            .insert(path.to_path_buf(), tags.clone());
                    }
                    (Some(resolved.hash), Some(tags))
                }
                Err(_) => (None, None),
            };
            rows.push(track_row(
                path,
                cache_dir,
                &overrides,
                &labels,
                &history,
                hash.as_deref(),
                tags,
            ));
            if rows.len() == found || last_progress.elapsed() >= Duration::from_millis(100) {
                progress(LibraryScanProgress {
                    scan_id: scan.id,
                    phase: "hashing".into(),
                    found,
                    done: rows.len(),
                });
                last_progress = Instant::now();
            }
            hash.is_some()
        },
    );
    let paths = listing.files;
    if !indexed.complete {
        errors.push("cannot read all library folders or tracks".to_owned());
    }
    let plan = indexed.commit;
    let mut index_saved = false;
    let commit_result = if indexed.ordering_ready {
        commit_arrivals_after_scan(
            data_dir,
            &hash_index,
            plan,
            |dir, index| {
                if kind == store::ArrivalsKind::Normal
                    && original_index.as_ref().is_some_and(|orig| orig == index)
                {
                    store_cache::cache_in_memory(dir, index);
                    index_saved = true;
                    return Ok(());
                }
                store_cache::save_hash_index(dir, index)?;
                index_saved = true;
                Ok(())
            },
            mark_arrivals_baseline_done,
        )
    } else {
        Err("library addition order exhausted".into())
    };

    store_cache::with_index(data_dir, |index| {
        for row in &mut rows {
            row.added_order = index
                .get(&row.path)
                .filter(|entry| Some(&entry.hash) == row.content_hash.as_ref())
                .and_then(|entry| entry.added_order);
        }
    });

    if index_saved || !plan.save_index {
        let committed = store_cache::with_index(data_dir, |index| {
            rows.iter()
                .map(|row| {
                    let entry = index
                        .get(&row.path)
                        .filter(|entry| Some(&entry.hash) == row.content_hash.as_ref())
                        .cloned();
                    (row.path.clone(), entry)
                })
                .collect()
        });
        tag_service::publish(data_dir, committed);
    }
    // Editors may have committed while the scanner was hashing. Rebuild only
    // affected rows under the same lock as the durable edit and revision bump.
    {
        let _saving = SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut latest = None;
        for (row, path) in rows.iter_mut().zip(&paths) {
            let Some(hash) = row.content_hash.as_deref() else {
                continue;
            };
            if !library().accepts(&scan, hash) {
                let (overrides, labels) = latest.get_or_insert_with(|| {
                    (
                        store::load_overrides(data_dir),
                        store::load_labels(data_dir),
                    )
                });
                let mut fresh = track_row(
                    path,
                    cache_dir,
                    overrides,
                    labels,
                    &history,
                    Some(hash),
                    None,
                );
                fresh.added_order = row.added_order;
                *row = fresh;
            }
        }
    }
    errors.extend(commit_result.err());
    let persistence_error = (!errors.is_empty()).then(|| errors.join("; "));
    if let Some(error) = &persistence_error {
        log::warn!("library persistence: {error}");
    }
    let pending_analysis = paths
        .into_iter()
        .zip(&rows)
        .filter(|(_, row)| !row.analyzed)
        .map(|(path, _)| path)
        .collect();
    Ok(ScannedLibrary {
        reply: LibraryScanResult {
            scan_id: scan.id,
            rows,
            persistence_error,
        },
        pending_analysis,
    })
}

#[tauri::command]
fn list_track_tags(
    app: tauri::AppHandle,
) -> Result<tag_service::Snapshot, tag_service::CommandError> {
    let dirs = resolve_dirs(&app).map_err(|_| tag_service::CommandError {
        code: "store_read_only",
        message: "data directory unavailable".into(),
    })?;
    Ok(tag_service::list(Path::new(&dirs.data_dir)))
}

#[tauri::command]
fn playback_recovery_status(
    app: tauri::AppHandle,
    state: tauri::State<AppState>,
) -> Result<playback_state::PlaybackRecoveryStatus, playlist_service::CommandError> {
    let dirs = resolve_dirs(&app).map_err(|message| playlist_service::CommandError {
        code: "store_read_only".into(),
        message,
    })?;
    let service = playlist_service::get(
        Path::new(&dirs.data_dir),
        Path::new(&dirs.cache_dir),
        &state.queue,
    );
    let owner = service.lock().unwrap_or_else(|error| error.into_inner());
    Ok(owner.recovery_status())
}

#[derive(serde::Deserialize)]
struct PlaybackRecoveryRequest {
    token: u64,
    choice: playback_state::LegacyNormalChoice,
}

#[tauri::command]
fn resolve_playback_recovery(
    request: PlaybackRecoveryRequest,
    app: tauri::AppHandle,
    state: tauri::State<AppState>,
) -> Result<playback_state::PlaybackRecoveryStatus, playlist_service::CommandError> {
    let started = control()
        .started
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if *started {
        return Err(playlist_service::CommandError {
            code: "busy".into(),
            message: "playback has started".into(),
        });
    }
    let _prestart = playlist_service::lock_prestart_queue();
    let dirs = resolve_dirs(&app).map_err(|message| playlist_service::CommandError {
        code: "store_read_only".into(),
        message,
    })?;
    let service = playlist_service::get(
        Path::new(&dirs.data_dir),
        Path::new(&dirs.cache_dir),
        &state.queue,
    );
    let mut owner = service.lock().unwrap_or_else(|error| error.into_inner());
    let _saving = SAVE_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let restored = owner.resolve_legacy_normal_conflict(request.token, request.choice)?;
    *control()
        .session
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = store::Session::new();
    ALLOW_NON_FUNKOT.store(restored.settings.allow_non_funkot, Ordering::Relaxed);
    *LOCALE_TAG.lock().unwrap_or_else(|error| error.into_inner()) =
        restored.settings.locale.unwrap_or_default();
    Ok(owner.recovery_status())
}

#[tauri::command]
fn playlist_catalog(
    app: tauri::AppHandle,
    state: tauri::State<AppState>,
) -> Result<playlist_service::CatalogView, playlist_service::CommandError> {
    let dirs = resolve_dirs(&app).map_err(|message| playlist_service::CommandError {
        code: "store_read_only".into(),
        message,
    })?;
    let service = playlist_service::get(
        Path::new(&dirs.data_dir),
        Path::new(&dirs.cache_dir),
        &state.queue,
    );
    let (mut view, lists) = {
        let owner = service.lock().unwrap_or_else(|e| e.into_inner());
        (owner.catalog_view(), owner.list_hashes())
    };
    let durations = playlist_mix_durations(
        &lists,
        Path::new(&dirs.cache_dir),
        Path::new(&dirs.data_dir),
        ALLOW_NON_FUNKOT.load(Ordering::Relaxed),
    );
    for list in &mut view.lists {
        list.duration = durations.get(&list.id).copied();
    }
    Ok(view)
}

/// How a saved entry takes part in a playlist run, from its cached analysis.
enum RunPart {
    Plays(mix_duration::TrackTiming),
    /// Refused at playback because it is not a Funkot track; the run skips it.
    Refused,
    Unanalyzed,
}

/// The on-air length of each saved list, keyed by list id.
///
/// `EngineOptions::default()` matches the running engine: `audio_thread`
/// overrides only `output_sample_rate` and `cache_dir`, and neither changes a
/// length in seconds. If the engine's rate or fade bars become configurable,
/// this must read the same values.
fn playlist_mix_durations(
    lists: &[(String, Vec<String>)],
    cache_dir: &Path,
    data_dir: &Path,
    allow_non_funkot: bool,
) -> HashMap<String, mix_duration::MixDuration> {
    let options = EngineOptions::default();
    let overrides = store::load_overrides(data_dir);
    let mut parts: HashMap<&str, RunPart> = HashMap::new();
    lists
        .iter()
        .map(|(id, hashes)| {
            let run = hashes.iter().filter_map(|hash| {
                let part = parts.entry(hash.as_str()).or_insert_with(|| {
                    let Some(analysis) = analyzed_cache_entry(cache_dir, hash) else {
                        return RunPart::Unanalyzed;
                    };
                    let override_funkot = overrides.get(hash).and_then(|o| o.funkot);
                    if !allow_non_funkot
                        && !store::effective_is_funkot(analysis.is_funkot, override_funkot)
                    {
                        return RunPart::Refused;
                    }
                    mix_duration::TrackTiming::from_analysis(&analysis, &options)
                        .map_or(RunPart::Unanalyzed, RunPart::Plays)
                });
                match part {
                    RunPart::Plays(timing) => Some(Some(*timing)),
                    RunPart::Refused => None,
                    RunPart::Unanalyzed => Some(None),
                }
            });
            (
                id.clone(),
                mix_duration::mix_duration(run.collect::<Vec<_>>(), &options),
            )
        })
        .collect()
}

#[cfg(test)]
mod playlist_mix_durations_tests {
    use super::*;
    use mix_duration::{test_analysis, MixDuration, TrackTiming};

    #[test]
    fn lists_are_timed_from_the_cache_without_refused_or_unanalyzed_entries() {
        let root = tempfile::tempdir().unwrap();
        let (cache, data) = (root.path().join("cache"), root.path().join("data"));
        std::fs::create_dir_all(&data).unwrap();
        let (a, b, missing) = ("a".repeat(64), "b".repeat(64), "c".repeat(64));
        let funkot = test_analysis(180.0, 1, 64, 16, 32, 16);
        let mut other = test_analysis(170.0, 1, 40, 16, 16, 16);
        other.is_funkot = false;
        funkot_core::cache::store(&cache, &a, &funkot).unwrap();
        funkot_core::cache::store(&cache, &b, &other).unwrap();
        let lists = vec![
            (
                "mix".to_string(),
                vec![a.clone(), b.clone(), missing, a.clone()],
            ),
            ("empty".to_string(), vec![]),
        ];
        let options = EngineOptions::default();
        let timing = |a| Some(TrackTiming::from_analysis(a, &options).unwrap());
        let expect = |run: Vec<Option<TrackTiming>>| mix_duration::mix_duration(run, &options);

        let refused = playlist_mix_durations(&lists, &cache, &data, false);
        assert_eq!(
            refused["mix"],
            expect(vec![timing(&funkot), None, timing(&funkot)])
        );
        assert_eq!(refused["mix"].unanalyzed, 1);
        assert_eq!(
            refused["empty"],
            MixDuration {
                secs: 0.0,
                unanalyzed: 0
            }
        );

        let allowed = playlist_mix_durations(&lists, &cache, &data, true);
        assert_eq!(
            allowed["mix"],
            expect(vec![timing(&funkot), timing(&other), None, timing(&funkot)])
        );
        assert!(allowed["mix"].secs > refused["mix"].secs);

        let mut overrides = store::Overrides::new();
        overrides.insert(
            b.clone(),
            store::BarOverride {
                funkot: Some(true),
                ..Default::default()
            },
        );
        store::save_overrides(&data, &overrides).unwrap();
        assert_eq!(
            playlist_mix_durations(&lists, &cache, &data, false)["mix"],
            allowed["mix"]
        );
    }
}

#[tauri::command]
fn playlist_entries(
    id: String,
    app: tauri::AppHandle,
    state: tauri::State<AppState>,
) -> Result<playlist_service::Details, playlist_service::CommandError> {
    let dirs = resolve_dirs(&app).map_err(|message| playlist_service::CommandError {
        code: "store_read_only".into(),
        message,
    })?;
    let service = playlist_service::get(
        Path::new(&dirs.data_dir),
        Path::new(&dirs.cache_dir),
        &state.queue,
    );
    let mut owner = service.lock().unwrap_or_else(|e| e.into_inner());
    owner.reconcile();
    owner.inspect_entries(&id)
}

#[tauri::command]
fn playlist_command(
    request: playlist_service::Request,
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<playlist_service::CommandResult, playlist_service::CommandError> {
    let dirs = resolve_dirs(&app).map_err(|message| playlist_service::CommandError {
        code: "store_read_only".into(),
        message,
    })?;
    let service = playlist_service::get(
        Path::new(&dirs.data_dir),
        Path::new(&dirs.cache_dir),
        &state.queue,
    );
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        playlist_service::command(&service, request)
    }))
    .map_err(|_| playlist_service::CommandError {
        code: "busy".into(),
        message: "the playlist command panicked".into(),
    })?
}

#[tauri::command]
fn update_track_tags(
    app: tauri::AppHandle,
    request: tag_service::UpdateRequest,
) -> Result<tag_service::UpdateResult, tag_service::CommandError> {
    let dirs = resolve_dirs(&app).map_err(|_| tag_service::CommandError {
        code: "store_read_only",
        message: "data directory unavailable".into(),
    })?;
    tag_service::update(Path::new(&dirs.data_dir), request)
}

fn commit_arrivals_after_scan(
    data_dir: &Path,
    index: &store::HashIndex,
    plan: store::ArrivalsCommitPlan,
    save_index: impl FnOnce(&Path, &store::HashIndex) -> std::io::Result<()>,
    mark_baseline: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    if plan.save_index {
        save_index(data_dir, index).map_err(|e| format!("cannot save hash-index.json: {e}"))?;
    }
    if plan.mark_baseline_done
        && playback_state::PlaybackStore::open(data_dir).load_state()
            != playlists::LoadState::LegacyNormalConflict
    {
        mark_baseline(data_dir)?;
    }
    Ok(())
}

fn mark_arrivals_baseline_done(data_dir: &Path) -> Result<(), String> {
    let _saving = SAVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut settings = store::load_settings(data_dir);
    settings.arrivals_baseline_done = true;
    store::save_settings(data_dir, &settings).map_err(|e| format!("cannot save settings: {e}"))
}

fn apply_override(
    cache_dir: &std::path::Path,
    hash: &str,
    o: &store::BarOverride,
) -> Result<(), String> {
    if o.intro_bars.is_some() || o.outro_structure_bars.is_some() {
        runtime()
            .media
            .edit_bars(cache_dir, hash, o.intro_bars, o.outro_structure_bars, true)
            .map_err(|e| format!("cannot set manual bars: {e}"))?;
    }
    Ok(())
}

#[tauri::command]
fn set_bars(
    app: tauri::AppHandle,
    path: String,
    intro_bars: Option<u32>,
    outro_structure_bars: Option<u32>,
    mark_manual: Option<bool>,
) -> Result<TrackRow, String> {
    let dirs = resolve_dirs(&app)?;
    let cache_dir = PathBuf::from(&dirs.cache_dir);
    let data_dir = PathBuf::from(&dirs.data_dir);
    let _saving = SAVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    set_bars_impl(
        &cache_dir,
        &data_dir,
        Path::new(&path),
        intro_bars,
        outro_structure_bars,
        mark_manual.unwrap_or(true),
    )
}

fn set_bars_impl(
    cache_dir: &std::path::Path,
    data_dir: &std::path::Path,
    track: &std::path::Path,
    intro_bars: Option<u32>,
    outro_structure_bars: Option<u32>,
    mark_manual: bool,
) -> Result<TrackRow, String> {
    let hash = funkot_core::cache::content_hash(track)
        .map_err(|e| format!("cannot hash {}: {e}", track.display()))?;

    let overrides = library().set_bars(
        data_dir,
        &hash,
        intro_bars,
        outro_structure_bars,
        mark_manual,
        || {
            runtime()
                .media
                .edit_bars(
                    cache_dir,
                    &hash,
                    intro_bars,
                    outro_structure_bars,
                    mark_manual,
                )
                .map(|_| ())
                .map_err(|e| std::io::Error::other(format!("cannot edit cached bars: {e}")))
        },
    )?;
    let labels = store::load_labels(data_dir);
    let history = store::load_history(data_dir);
    Ok(track_row(
        track,
        cache_dir,
        &overrides,
        &labels,
        &history,
        Some(&hash),
        None,
    ))
}

#[tauri::command]
fn set_label(
    app: tauri::AppHandle,
    path: String,
    verdict: Option<bool>,
) -> Result<TrackRow, String> {
    let dirs = resolve_dirs(&app)?;
    let cache_dir = PathBuf::from(&dirs.cache_dir);
    let data_dir = PathBuf::from(&dirs.data_dir);
    let _saving = SAVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    set_label_impl(&cache_dir, &data_dir, Path::new(&path), verdict)
}

fn set_label_impl(
    cache_dir: &std::path::Path,
    data_dir: &std::path::Path,
    track: &std::path::Path,
    verdict: Option<bool>,
) -> Result<TrackRow, String> {
    let hash = store_cache::content_hash(data_dir, track)
        .map_err(|e| format!("cannot hash {}: {e}", track.display()))?;

    let (labels, overrides) = library().label(data_dir, &hash, verdict, now_ms())?;
    let history = store::load_history(data_dir);
    Ok(track_row(
        track,
        cache_dir,
        &overrides,
        &labels,
        &history,
        Some(&hash),
        None,
    ))
}

#[derive(serde::Serialize)]
struct LabelBatch {
    count: usize,
    revision: u64,
    labels: HashMap<String, Option<bool>>,
}
#[tauri::command]
fn set_folder_label(
    app: tauri::AppHandle,
    dir: String,
    verdict: bool,
) -> Result<LabelBatch, String> {
    let dirs = resolve_dirs(&app)?;
    let data_dir = PathBuf::from(&dirs.data_dir);
    let _saving = SAVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let (count, undo) = set_folder_label_impl(&data_dir, Path::new(&dir), verdict)?;
    let labels = undo
        .iter()
        .map(|e| (e.hash.clone(), Some(verdict)))
        .collect();
    *LAST_FOLDER_LABEL_UNDO
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(undo);
    Ok(LabelBatch {
        count,
        revision: library().latest_revision(),
        labels,
    })
}

fn set_folder_label_impl(
    data_dir: &std::path::Path,
    dir: &std::path::Path,
    verdict: bool,
) -> Result<(usize, Vec<FolderLabelUndo>), String> {
    let (paths, complete) = scan_tracks(dir)?;
    if !complete {
        return Err("cannot read all tracks in folder".into());
    }
    let mut index = store::load_hash_index(data_dir).index;
    let hashes = paths
        .iter()
        .map(|path| store::resolve_content_hash(path, &mut index).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    library().folder_label(data_dir, hashes, verdict, now_ms())
}

#[tauri::command]
fn undo_last_folder_label(app: tauri::AppHandle) -> Result<LabelBatch, String> {
    let dirs = resolve_dirs(&app)?;
    let data_dir = PathBuf::from(&dirs.data_dir);

    let _saving = SAVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let entries = {
        let slot = LAST_FOLDER_LABEL_UNDO
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        slot.clone().ok_or_else(|| "nothing to undo".to_string())?
    };

    let restored = undo_folder_label_impl(&data_dir, &entries)?;
    *LAST_FOLDER_LABEL_UNDO
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    let labels = entries
        .into_iter()
        .map(|e| (e.hash, e.label.map(|l| l.verdict)))
        .collect();
    Ok(LabelBatch {
        count: restored,
        revision: library().latest_revision(),
        labels,
    })
}

fn undo_folder_label_impl(
    data_dir: &std::path::Path,
    entries: &[FolderLabelUndo],
) -> Result<usize, String> {
    library().undo_folder_label(data_dir, entries)
}

#[tauri::command]
fn label_stats(app: tauri::AppHandle) -> Result<LabelStats, String> {
    let dirs = resolve_dirs(&app)?;
    let data_dir = PathBuf::from(&dirs.data_dir);
    let _saving = SAVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let music_dir = if dirs.music_dir_needed {
        None
    } else {
        Some(Path::new(dirs.music_dir.as_str()))
    };
    Ok(label_stats_impl(&data_dir, music_dir))
}

fn label_stats_impl(data_dir: &std::path::Path, music_dir: Option<&Path>) -> LabelStats {
    let labels = store::load_labels(data_dir);
    let labeled = labels.len();
    let funkot = labels.values().filter(|l| l.verdict).count();
    let not_funkot = labels.values().filter(|l| !l.verdict).count();
    let total = match music_dir {
        Some(dir) => scan_tracks(dir).map(|(p, _)| p.len()).unwrap_or(0),
        None => 0,
    };
    LabelStats {
        labeled,
        total,
        funkot,
        not_funkot,
    }
}

#[tauri::command]
fn clear_labels(app: tauri::AppHandle) -> Result<(), String> {
    let dirs = resolve_dirs(&app)?;
    let data_dir = PathBuf::from(&dirs.data_dir);
    let _saving = SAVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    clear_labels_impl(&data_dir)?;
    *LAST_FOLDER_LABEL_UNDO
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    Ok(())
}

fn clear_labels_impl(data_dir: &std::path::Path) -> Result<(), String> {
    library().clear_labels(data_dir)
}

#[tauri::command]
fn clear_play_log(app: tauri::AppHandle) -> Result<(), String> {
    let dirs = resolve_dirs(&app)?;
    let data_dir = PathBuf::from(&dirs.data_dir);
    let _saving = SAVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    clear_play_log_impl(&data_dir)?;
    HISTORY_REVISION.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

fn clear_play_log_impl(data_dir: &std::path::Path) -> Result<(), String> {
    store::clear_play_log(data_dir).map_err(|e| format!("cannot clear play log: {e}"))?;
    Ok(())
}

#[tauri::command]
fn clear_play_counts(app: tauri::AppHandle) -> Result<(), String> {
    let dirs = resolve_dirs(&app)?;
    let data_dir = PathBuf::from(&dirs.data_dir);
    let _index = INDEX_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let _saving = SAVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    clear_play_counts_impl(&data_dir)?;
    Ok(())
}

fn clear_play_counts_impl(data_dir: &std::path::Path) -> Result<(), String> {
    clear_play_counts_with_index_save(data_dir, store_cache::save_hash_index, &HISTORY_REVISION)
}

fn clear_play_counts_with_index_save(
    data_dir: &std::path::Path,
    save_index: impl FnOnce(&std::path::Path, &store::HashIndex) -> std::io::Result<()>,
    revision: &AtomicU64,
) -> Result<(), String> {
    clear_counts_in(data_dir, None, save_index, revision)
}

/// The whole clear runs under the history lock in `player-core`.
fn clear_counts_in(
    data_dir: &std::path::Path,
    hash: Option<&str>,
    save_index: impl FnOnce(&std::path::Path, &store::HashIndex) -> std::io::Result<()>,
    revision: &AtomicU64,
) -> Result<(), String> {
    let changed = store::clear_play_counts(data_dir, hash, save_index)
        .map_err(|e| format!("cannot clear play counts: {e}"))?;
    if changed {
        revision.fetch_add(1, Ordering::Relaxed);
    }
    Ok(())
}

#[tauri::command]
fn remove_play_log_entry(app: tauri::AppHandle, at_ms: u64) -> Result<(), String> {
    let dirs = resolve_dirs(&app)?;
    let data_dir = PathBuf::from(&dirs.data_dir);
    let _saving = SAVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    remove_play_log_entry_impl(&data_dir, at_ms)?;
    HISTORY_REVISION.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

fn remove_play_log_entry_impl(data_dir: &std::path::Path, at_ms: u64) -> Result<(), String> {
    store::remove_play_log_entry(data_dir, at_ms)
        .map_err(|e| format!("cannot remove play log entry: {e}"))?;
    Ok(())
}

#[tauri::command]
fn clear_track_play_count(app: tauri::AppHandle, hash: String) -> Result<(), String> {
    let dirs = resolve_dirs(&app)?;
    let data_dir = PathBuf::from(&dirs.data_dir);
    let _index = INDEX_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let _saving = SAVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    clear_track_play_count_impl(&data_dir, &hash)?;
    Ok(())
}

fn clear_track_play_count_impl(data_dir: &std::path::Path, hash: &str) -> Result<(), String> {
    clear_track_play_count_with_index_save(
        data_dir,
        hash,
        store_cache::save_hash_index,
        &HISTORY_REVISION,
    )
}

fn clear_track_play_count_with_index_save(
    data_dir: &std::path::Path,
    hash: &str,
    save_index: impl FnOnce(&std::path::Path, &store::HashIndex) -> std::io::Result<()>,
    revision: &AtomicU64,
) -> Result<(), String> {
    clear_counts_in(data_dir, Some(hash), save_index, revision)
}

#[tauri::command]
fn list_play_history(app: tauri::AppHandle, limit: usize) -> Result<store::PlayHistory, String> {
    let dirs = resolve_dirs(&app)?;
    let data_dir = Path::new(&dirs.data_dir);
    let (log, history, index) = {
        let _saving = SAVE_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        (
            store::try_load_play_log(data_dir).map_err(|e| format!("cannot read play log: {e}"))?,
            store::try_load_history(data_dir).map_err(|e| format!("cannot read history: {e}"))?,
            store::load_hash_index(data_dir).index,
        )
    };
    let limit = limit.min(store::PLAY_LOG_MAX_ENTRIES);
    Ok(store::build_play_history(&log, &history, &index, limit))
}

#[tauri::command]
fn list_new_arrivals(app: tauri::AppHandle) -> Result<Vec<store::NewArrival>, String> {
    let dirs = resolve_dirs(&app)?;
    let data_dir = Path::new(&dirs.data_dir);
    let _index = INDEX_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let _saving = SAVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    list_new_arrivals_impl(data_dir)
}

fn list_new_arrivals_impl(data_dir: &std::path::Path) -> Result<Vec<store::NewArrival>, String> {
    let settings = store::load_settings(data_dir);
    let loaded = store::load_hash_index(data_dir);
    if !settings.arrivals_baseline_done || loaded.provenance != store::HashIndexProvenance::Loaded {
        return Err("arrivals_index_unavailable".to_string());
    }
    let mut index = loaded.index;
    let history = store::load_history(data_dir);
    if store::fold_played_arrivals(&mut index, &history) {
        store_cache::save_hash_index(data_dir, &index)
            .map_err(|e| format!("cannot save hash-index: {e}"))?;
    }
    Ok(store::extract_new_arrivals(
        &index,
        &history,
        loaded.provenance,
        settings.arrivals_baseline_done,
    ))
}

#[cfg(test)]
fn queue_new_arrivals_with(
    data_dir: &std::path::Path,
    cache_dir: &std::path::Path,
    queue: &SharedQueue,
    allow_non_funkot: bool,
    in_flight: &[QueueItem],
) -> Result<u32, String> {
    let _index = INDEX_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let _saving = SAVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    queue_new_arrivals_under_locks(data_dir, cache_dir, queue, allow_non_funkot, in_flight)
}

#[cfg(test)]
fn queue_new_arrivals_under_locks(
    data_dir: &std::path::Path,
    cache_dir: &std::path::Path,
    queue: &SharedQueue,
    allow_non_funkot: bool,
    in_flight: &[QueueItem],
) -> Result<u32, String> {
    let settings = store::load_settings(data_dir);
    let loaded = store::load_hash_index(data_dir);
    let mut index = loaded.index;
    let history = store::load_history(data_dir);
    if store::fold_played_arrivals(&mut index, &history) {
        store_cache::save_hash_index(data_dir, &index)
            .map_err(|e| format!("cannot save hash-index: {e}"))?;
    }
    let arrivals = store::extract_new_arrivals(
        &index,
        &history,
        loaded.provenance,
        settings.arrivals_baseline_done,
    );
    let candidates: Vec<PathBuf> = arrivals
        .into_iter()
        .map(|a| PathBuf::from(a.path))
        .collect();
    let candidates = if allow_non_funkot {
        candidates
    } else {
        let overrides = store::load_overrides(data_dir);
        candidates
            .into_iter()
            .filter(|p| !gated_non_funkot_from_index(p, cache_dir, &index, &overrides))
            .collect()
    };

    let now_playing = {
        let now = control()
            .now
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        now.now.clone()
    };

    let added =
        queue::prepend_pending_filtered(queue, &candidates, now_playing.as_deref(), in_flight);
    Ok(added as u32)
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
struct EnqueueManyResult {
    added: u32,
    rejected: u32,
    skipped: u32,
}

#[cfg(test)]
fn enqueue_many_with(
    data_dir: &std::path::Path,
    cache_dir: &std::path::Path,
    queue: &SharedQueue,
    allow_non_funkot: bool,
    in_flight: &[QueueItem],
    paths: &[String],
) -> EnqueueManyResult {
    let _index = INDEX_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let _saving = SAVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    enqueue_many_under_locks(
        data_dir,
        cache_dir,
        queue,
        allow_non_funkot,
        in_flight,
        paths,
    )
}

#[cfg(test)]
fn enqueue_many_under_locks(
    data_dir: &std::path::Path,
    cache_dir: &std::path::Path,
    queue: &SharedQueue,
    allow_non_funkot: bool,
    in_flight: &[QueueItem],
    paths: &[String],
) -> EnqueueManyResult {
    let requested = paths.len();
    let candidates: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    let candidates = if allow_non_funkot {
        candidates
    } else {
        let index = store::load_hash_index(data_dir).index;
        let overrides = store::load_overrides(data_dir);
        candidates
            .into_iter()
            .filter(|p| !gated_non_funkot_from_index(p, cache_dir, &index, &overrides))
            .collect()
    };
    let rejected = requested - candidates.len();

    let now_playing = {
        let now = control()
            .now
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        now.now.clone()
    };

    let added =
        queue::prepend_pending_filtered(queue, &candidates, now_playing.as_deref(), in_flight);
    EnqueueManyResult {
        added: added as u32,
        rejected: rejected as u32,
        skipped: (candidates.len() - added) as u32,
    }
}

#[derive(serde::Serialize, Clone)]
struct AnalysisProgress {
    done: usize,
    total: usize,
    name: String,
    row: TrackRow,
}

fn reapply_overrides(
    path: &std::path::Path,
    cache_dir: &std::path::Path,
    data_dir: &std::path::Path,
) {
    let _saving = SAVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let overrides = store::load_overrides(data_dir);
    if overrides.is_empty() {
        return;
    }
    let Ok(hash) = store_cache::content_hash(data_dir, path) else {
        return;
    };
    let Some(entry) = overrides.get(&hash) else {
        return;
    };
    if let Err(e) = apply_override(cache_dir, &hash, entry) {
        log::warn!("cannot re-apply manual bars for {}: {e}", path.display());
    }
}

const STARTUP_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// The engine is getting a track ready, or the output has run dry.
fn loader_needs_cpu() -> bool {
    let phase = control().phase();
    matches!(phase, Phase::Starting | Phase::Stalled)
        || (phase == Phase::Playing && control().yield_for_loader.load(Ordering::Relaxed))
}

fn manual_next_waiting() -> bool {
    manual_next_owns_analysis(
        control().manual_next_pending.load(Ordering::Acquire),
        control().manual_next_in_flight.load(Ordering::Acquire),
    )
}

/// Hold the analysis back while playback needs the CPU, for at most
/// [`STARTUP_WAIT`]. Returns whether playback still needed it at that point.
fn wait_out_startup() -> bool {
    let until = std::time::Instant::now() + STARTUP_WAIT;
    while std::time::Instant::now() < until {
        let hold = loader_needs_cpu()
            || (matches!(control().phase(), Phase::Playing | Phase::Paused)
                && manual_next_waiting());
        if !hold {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    true
}

/// How many files to analyze at once.
///
/// A quarter of the logical processors is half the cores of a CPU with two
/// threads per core, so a program that is busy on a few cores keeps its speed.
/// Each file holds its whole PCM, about 200 MB, and the gain flattens out, so
/// eight is the limit. Phones, and systems where [`lower_analysis_priority`]
/// does nothing, analyze one file at a time.
fn analysis_worker_count(logical_processors: usize) -> usize {
    if cfg!(any(windows, target_os = "linux")) {
        (logical_processors / 4).clamp(1, 8)
    } else {
        1
    }
}

/// Let every thread of normal priority go before the calling thread.
fn lower_analysis_priority() {
    #[cfg(any(target_os = "android", target_os = "linux"))]
    {
        // SAFETY: PRIO_PROCESS with pid 0 lowers scheduling priority of the calling analysis thread only.
        unsafe {
            libc::setpriority(libc::PRIO_PROCESS, 0, 10);
        }
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST,
        };
        // SAFETY: the pseudo handle always names the calling thread and needs no closing.
        unsafe {
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);
        }
    }
}

fn claim_analysis() -> Option<AnalysisClaim<'static>> {
    AnalysisClaim::acquire(&control().library_analysis_busy, manual_next_waiting)
}

/// Decode a file for the analysis, starting over whenever playback needed the
/// CPU meanwhile. The claim covers the analysis that follows.
fn decode_for_analysis(
    path: &Path,
) -> (
    AnalysisClaim<'static>,
    funkot_core::Result<funkot_core::decode::AudioBuffer>,
) {
    loop {
        // After a full wait only a manual Next interrupts, so a loader that
        // never reports ready cannot stop the analysis for good.
        let overdue = wait_out_startup();
        let Some(claim) = claim_analysis() else {
            continue;
        };
        let interrupted = || manual_next_waiting() || (!overdue && loader_needs_cpu());
        match runtime().media.decode_file_unless(path, &interrupted) {
            Ok(None) => drop(claim),
            Ok(Some(buffer)) => return (claim, Ok(buffer)),
            Err(e) => return (claim, Err(e)),
        }
    }
}

/// Returns the content hash when the file could be read.
fn analyze_library_file(path: &Path, cache_dir: &Path, data_dir: &Path) -> Option<String> {
    let hash = store_cache::content_hash(data_dir, path).ok();
    if hash
        .as_deref()
        .and_then(|h| analyzed_cache_entry(cache_dir, h))
        .is_some()
    {
        log::info!("analysis: {} was done elsewhere, skipping", path.display());
        return hash;
    }
    let (claim, decoded) = decode_for_analysis(path);
    match decoded {
        Ok(buffer) => {
            if let Err(e) = runtime().media.fill_missing(path, cache_dir, &buffer) {
                log::warn!("analysis failed for {}: {e}", path.display());
            } else {
                reapply_overrides(path, cache_dir, data_dir);
            }
        }
        Err(e) => {
            log::warn!("decode failed for {}: {e}", path.display());
        }
    }
    drop(claim);

    #[cfg(target_os = "android")]
    std::thread::sleep(Duration::from_millis(50));

    hash
}

/// The list row of a file the analysis is through with. Labels, overrides and
/// history are read now: they can change while a file waits its turn.
fn analyzed_row(path: &Path, cache_dir: &Path, data_dir: &Path, hash: Option<&str>) -> TrackRow {
    let _saving = SAVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut row = track_row(
        path,
        cache_dir,
        &store::load_overrides(data_dir),
        &store::load_labels(data_dir),
        &store::load_history(data_dir),
        hash,
        None,
    );
    row.analysis_failed = !row.analyzed;
    row
}

fn run_analysis_worker(
    queue: &Mutex<AnalysisQueue>,
    analyze: impl Fn(&Path) -> TrackRow,
    progress: impl Fn(AnalysisProgress),
    finished: impl Fn(),
) {
    funkot_player_core::library_core::analysis::run_worker(
        queue,
        |path| {
            let row = analyze(path);
            (row.analysis_failed, row)
        },
        |done, total, path, row| {
            progress(AnalysisProgress {
                done,
                total,
                name: file_name_str(path),
                row,
            })
        },
        finished,
    );
}

fn spawn_analysis_workers(
    app: &tauri::AppHandle,
    paths: Vec<PathBuf>,
    cache_dir: &Path,
    data_dir: &Path,
) {
    use tauri::Emitter;

    let processors = std::thread::available_parallelism().map_or(1, |n| n.get());
    let new_workers = ANALYSIS_QUEUE
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .add(paths, analysis_worker_count(processors));
    for _ in 0..new_workers {
        let app = app.clone();
        let cache_dir = cache_dir.to_path_buf();
        let data_dir = data_dir.to_path_buf();
        std::thread::Builder::new()
            .name("funkot-analysis-worker".into())
            .spawn(move || {
                lower_analysis_priority();
                run_analysis_worker(
                    &ANALYSIS_QUEUE,
                    |path| {
                        let hash = analyze_library_file(path, &cache_dir, &data_dir);
                        analyzed_row(path, &cache_dir, &data_dir, hash.as_deref())
                    },
                    |progress| {
                        let _ = app.emit("analysis-progress", progress);
                    },
                    || {
                        let _ = app.emit("analysis-done", ());
                    },
                );
            })
            .expect("spawn analysis worker");
    }
}

/// Start or stop the `PlaybackService` foreground service.
///
/// The service plays no audio itself — the cpal stream on the audio thread
/// already does that — its only job is keeping the process foreground-
/// privileged (so the system stops muting it once backgrounded) and showing a
/// notification. Failure here must not be fatal: playback continues either
/// way, just without a notification.
#[cfg(target_os = "android")]
fn android_with_context<T>(
    f: impl for<'j> FnOnce(&mut jni::Env<'j>, &jni::objects::JObject<'j>) -> jni::errors::Result<T>,
) -> jni::errors::Result<T> {
    let ctx = ndk_context::android_context();
    // SAFETY: android_context panics unless tao has stored the JavaVM, which lives as long as the process.
    let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) };
    let raw_context = ctx.context() as jni::sys::jobject;
    vm.attach_current_thread(|env| {
        // SAFETY: tao keeps this Application in a static global reference, valid on
        // every thread, and dropping a JObject does not delete the reference.
        let context = unsafe { jni::objects::JObject::from_raw(env, raw_context) };
        f(env, &context)
    })
}

#[cfg(target_os = "android")]
fn android_app_loader<'j>(
    env: &mut jni::Env<'j>,
    context: &jni::objects::JObject<'_>,
) -> jni::errors::Result<jni::objects::JClassLoader<'j>> {
    let loader = env
        .call_method(
            context,
            jni::jni_str!("getClassLoader"),
            jni::jni_sig!("()Ljava/lang/ClassLoader;"),
            &[],
        )?
        .l()?;
    env.cast_local::<jni::objects::JClassLoader>(loader)
}

#[cfg(target_os = "android")]
fn android_jstring(
    env: &mut jni::Env<'_>,
    obj: jni::objects::JObject<'_>,
) -> jni::errors::Result<String> {
    let s = env.cast_local::<jni::objects::JString>(obj)?;
    let text = String::from(s.mutf8_chars(env)?);
    Ok(text)
}

#[cfg(target_os = "android")]
fn android_file_path(
    env: &mut jni::Env<'_>,
    file: &jni::objects::JObject<'_>,
) -> jni::errors::Result<String> {
    let obj = env
        .call_method(
            file,
            jni::jni_str!("getAbsolutePath"),
            jni::jni_sig!("()Ljava/lang/String;"),
            &[],
        )?
        .l()?;
    android_jstring(env, obj)
}

#[cfg(target_os = "android")]
fn service_call(method: &str) {
    use jni::refs::LoaderContext;
    use jni::strings::JNIString;

    let result = android_with_context(|env, context| {
        // `env.find_class` walks the calling thread's classloader, and this
        // command runs on Tauri's blocking-task thread pool (`start` is an
        // `on_worker_thread` command), not the JVM's main thread that
        // `System.loadLibrary` attached originally. A thread JNI attaches on
        // the fly gets the *system* classloader, which cannot see app classes
        // like `PlaybackService` — so `find_class` fails there even though it
        // works fine for e.g. `toggle_pause`, which stays on the UI thread.
        // Route through the app `Context`'s own classloader instead, which is
        // thread-independent.
        //
        // It has to be `Context.getClassLoader()`, the instance method. Asking
        // the context object for its *class* and then that class's loader gives
        // the loader of `android.app.Application` — a framework class, so that
        // is the boot classloader, which cannot see app classes either.
        let loader = android_app_loader(env, context)?;
        let class = LoaderContext::Loader(&loader).load_class(
            env,
            jni::jni_str!("jp.hatsuboshi.funkotplayer.PlaybackService"),
            true,
        )?;
        env.call_static_method(
            &class,
            JNIString::new(method),
            jni::jni_sig!("(Landroid/content/Context;)V"),
            &[context.into()],
        )?;
        Ok(())
    });
    if let Err(e) = result {
        log::error!("PlaybackService.{method}: {e}");
    }
}

#[cfg(not(target_os = "android"))]
fn service_call(_method: &str) {}

fn service_set_running(running: bool) {
    runtime().service_running.store(running, Ordering::Relaxed);
    service_call(if running { "startFrom" } else { "stopFrom" });
}

fn service_sync_state() {
    if runtime().service_running.load(Ordering::Relaxed) {
        service_call("syncFrom");
    }
}

#[cfg(target_os = "android")]
fn android_device_model() -> String {
    android_with_context(|env, _context| {
        let model_obj = env
            .get_static_field(
                jni::jni_str!("android/os/Build"),
                jni::jni_str!("MODEL"),
                jni::jni_sig!("Ljava/lang/String;"),
            )?
            .l()?;
        if model_obj.is_null() {
            return Err(jni::errors::Error::NullPtr("Build.MODEL"));
        }
        android_jstring(env, model_obj)
    })
    .unwrap_or_else(|_| "android".into())
}

#[cfg(target_os = "android")]
fn android_cache_dir() -> Result<PathBuf, String> {
    let path: String = android_with_context(|env, context| {
        let cache_file = env
            .call_method(
                context,
                jni::jni_str!("getCacheDir"),
                jni::jni_sig!("()Ljava/io/File;"),
                &[],
            )?
            .l()?;
        if cache_file.is_null() {
            return Err(jni::errors::Error::NullPtr("getCacheDir"));
        }
        android_file_path(env, &cache_file)
    })
    .map_err(|e: jni::errors::Error| format!("cannot resolve getCacheDir: {e}"))?;
    Ok(PathBuf::from(path))
}

#[cfg(target_os = "android")]
fn feedback_share(absolute_path: &str, title: &str) -> Result<(), String> {
    use jni::refs::LoaderContext;
    use jni::strings::JNIString;

    android_with_context(|env, context| {
        let loader = android_app_loader(env, context)?;
        let class = LoaderContext::Loader(&loader).load_class(
            env,
            jni::jni_str!("jp.hatsuboshi.funkotplayer.FeedbackShare"),
            true,
        )?;
        let path = env.new_string(absolute_path)?;
        let title = env.new_string(title)?;
        env.call_static_method(
            &class,
            JNIString::new("shareFrom"),
            jni::jni_sig!("(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)V"),
            &[context.into(), (&path).into(), (&title).into()],
        )?;
        Ok(())
    })
    .map_err(|e| format!("FeedbackShare.shareFrom: {e}"))
}

#[cfg(target_os = "android")]
fn android_import_has_in_flight() -> Result<bool, String> {
    use jni::refs::LoaderContext;
    use jni::strings::JNIString;

    android_with_context(|env, context| {
        let loader = android_app_loader(env, context)?;
        let class = LoaderContext::Loader(&loader).load_class(
            env,
            jni::jni_str!("jp.hatsuboshi.funkotplayer.Import"),
            true,
        )?;
        env.call_static_method(
            &class,
            JNIString::new("hasInFlight"),
            jni::jni_sig!("()Z"),
            &[],
        )?
        .z()
    })
    .map_err(|e| format!("Import.hasInFlight: {e}"))
}

#[cfg(target_os = "android")]
fn android_import_take_failed() -> Result<u32, String> {
    use jni::refs::LoaderContext;
    use jni::strings::JNIString;

    let result: jni::errors::Result<i32> = android_with_context(|env, context| {
        let loader = android_app_loader(env, context)?;
        let class = LoaderContext::Loader(&loader).load_class(
            env,
            jni::jni_str!("jp.hatsuboshi.funkotplayer.Import"),
            true,
        )?;
        env.call_static_method(
            &class,
            JNIString::new("takeFailed"),
            jni::jni_sig!("()I"),
            &[],
        )?
        .i()
    });
    result
        .map(|n| n as u32)
        .map_err(|e| format!("Import.takeFailed: {e}"))
}

#[cfg(target_os = "android")]
static LAST_FLAG_OK: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "C" fn Java_jp_hatsuboshi_funkotplayer_PlaybackService_onNativeControl(
    _env: *mut std::ffi::c_void,
    _class: *mut std::ffi::c_void,
    action: i32,
) -> jni::sys::jint {
    if action == 3 {
        let ok = match platform_dirs() {
            Ok(dirs) => flag_last_transition_impl(Path::new(&dirs.data_dir), false).is_ok(),
            Err(_) => false,
        };
        LAST_FLAG_OK.store(ok, Ordering::Relaxed);
        return native_control_state();
    }
    let Some(playback) = runtime().playback.get() else {
        return native_control_state();
    };
    if let Some(event) = focus_event(action) {
        if apply_focus(control(), playback, event) {
            persist_pause_state(&playback.paused);
            emit_playback_changed();
        }
        return native_control_state();
    }
    match action {
        0 | 4 | 5 => {
            let audition = control().try_audition_lock();
            if audition.is_ok()
                && ensure_pause_allowed(
                    control().auditioning(),
                    control().audition_preparing.load(Ordering::Relaxed),
                )
                .is_ok()
            {
                let changed = match action {
                    0 => {
                        flip_paused(&playback.paused);
                        true
                    }
                    4 => set_paused(&playback.paused, false),
                    5 => set_paused(&playback.paused, true),
                    _ => unreachable!(),
                };
                if changed {
                    emit_playback_changed();
                }
            }
        }
        1 => {
            let _ = request_skip_next();
        }
        _ => {}
    }
    native_control_state()
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "C" fn Java_jp_hatsuboshi_funkotplayer_PlaybackService_playbackAlive(
    _env: *mut std::ffi::c_void,
    _class: *mut std::ffi::c_void,
) -> jni::sys::jboolean {
    playback_session_alive(runtime().playback.get().is_some(), control().phase())
        as jni::sys::jboolean
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "C" fn Java_jp_hatsuboshi_funkotplayer_PlaybackService_lastFlagOk(
    _env: *mut std::ffi::c_void,
    _class: *mut std::ffi::c_void,
) -> jni::sys::jboolean {
    LAST_FLAG_OK.load(Ordering::Relaxed) as jni::sys::jboolean
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "C" fn Java_jp_hatsuboshi_funkotplayer_PlaybackService_currentTrack<'local>(
    mut env: jni::EnvUnowned<'local>,
    _class: jni::objects::JClass<'local>,
) -> jni::sys::jstring {
    let track = serde_json::to_string(&notification_track()).unwrap();
    env.with_env(|env| Ok::<_, jni::errors::Error>(env.new_string(&track)?.into_raw()))
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "C" fn Java_jp_hatsuboshi_funkotplayer_PlaybackService_addFavorite<'local>(
    mut env: jni::EnvUnowned<'local>,
    _class: jni::objects::JClass<'local>,
    target: jni::objects::JString<'local>,
) -> jni::sys::jboolean {
    env.with_env(|env| {
        let json = String::from(target.mutf8_chars(env)?);
        let ok = serde_json::from_str::<playlist_service::TrackTarget>(&json)
            .ok()
            .zip(playlist_service::existing())
            .is_some_and(|(track, service)| {
                playlist_service::add_notification_favorite(&service, track).is_ok()
            });
        Ok::<_, jni::errors::Error>(ok as jni::sys::jboolean)
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "C" fn Java_jp_hatsuboshi_funkotplayer_PlaybackService_currentLocaleTag<'local>(
    mut env: jni::EnvUnowned<'local>,
    _class: jni::objects::JClass<'local>,
) -> jni::sys::jstring {
    let tag = notification_locale_tag();
    env.with_env(|env| Ok::<_, jni::errors::Error>(env.new_string(&tag)?.into_raw()))
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[cfg(desktop)]
fn restore_desktop_window(app: &tauri::AppHandle, data: &Path) {
    use tauri::{LogicalSize, Manager, Size};

    let Some(frame) = store::load_window_frame(data) else {
        return;
    };
    let Some(w) = app.get_webview_window("main") else {
        return;
    };
    let frame = match w.current_monitor() {
        Ok(Some(m)) => {
            let scale = m.scale_factor();
            let phys = m.size();
            let max_w = phys.width as f64 / scale;
            let max_h = phys.height as f64 / scale;
            frame.clamp_to(max_w, max_h)
        }
        _ => frame,
    };
    if let Err(e) = w.set_size(Size::Logical(LogicalSize {
        width: frame.width,
        height: frame.height,
    })) {
        log::warn!("restore window size: {e}");
        return;
    }
    if frame.maximized {
        if let Err(e) = w.maximize() {
            log::warn!("restore maximized: {e}");
        }
    }
}

#[cfg(desktop)]
fn persist_desktop_window(app: &tauri::AppHandle) {
    use tauri::Manager;

    let Some(w) = app.get_webview_window("main") else {
        return;
    };
    let Ok(physical) = w.inner_size() else {
        return;
    };
    let Ok(scale) = w.scale_factor() else {
        return;
    };
    let logical = physical.to_logical::<f64>(scale);
    let maximized = w.is_maximized().unwrap_or(false);
    let Some(frame) = store::WindowFrame::new(logical.width, logical.height, maximized) else {
        return;
    };
    let Some(dir) = runtime().data_dir.get() else {
        log::warn!("persist window: data directory not resolved yet");
        return;
    };
    if let Err(e) = store::save_window_frame(dir, &frame) {
        log::warn!("save_window_frame({}): {e}", dir.display());
    }
}

#[cfg(desktop)]
fn on_desktop_run_event(app: &tauri::AppHandle, event: &tauri::RunEvent) {
    match event {
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::CloseRequested { .. },
            ..
        } if label == "main" => persist_desktop_window(app),
        #[cfg(windows)]
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::Resized(_),
            ..
        } if label == "main" => hide_webview_while_minimized(app),
        tauri::RunEvent::ExitRequested { .. } => persist_desktop_window(app),
        _ => {}
    }
}

/// WebView2 keeps a minimized window's page `visible`: its timers, polling and
/// GPU tiles keep running. Telling the controller lets the page see `hidden`,
/// which stops the UI's observation and frees the tiles until it is restored.
#[cfg(windows)]
fn hide_webview_while_minimized(app: &tauri::AppHandle) {
    use tauri::Manager;
    let Some(w) = app.get_webview_window("main") else {
        return;
    };
    let visible = !w.is_minimized().unwrap_or(false);
    if let Err(e) = w.with_webview(move |webview| {
        // SAFETY: called on the UI thread that owns the controller.
        if let Err(e) = unsafe { webview.controller().SetIsVisible(visible) } {
            log::warn!("webview visibility({visible}): {e}");
        }
    }) {
        log::warn!("webview visibility({visible}): {e}");
    }
}

#[cfg(test)]
mod desktop_window_default_tests {
    #[test]
    fn default_width_fits_two_browse_panes() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let width = conf["app"]["windows"][0]["width"]
            .as_f64()
            .expect("app.windows[0].width");
        const ROOT_PX: f64 = 16.0;
        const BROWSE_TWO_PANE_MIN_REM: f64 = 48.0;
        const BODY_PAD_X_REM: f64 = 1.0;
        let inner_min = (BROWSE_TWO_PANE_MIN_REM + 2.0 * BODY_PAD_X_REM) * ROOT_PX;
        assert!(
            width >= inner_min,
            "default width {width} is below the two-pane floor {inner_min}"
        );
    }
}

/// The handler for the named commands. A command that reads files or waits for a lock belongs
/// on a worker thread. `#[tauri::command(async)]` would do that too, but it compiles a
/// Tokio task for each command, and those took much of the build of this crate (#263).
macro_rules! commands {
    (on_receiving_thread: [$($here:ident),* $(,)?], on_worker_thread: [$($worker:ident),* $(,)?] $(,)?) => {
        |invoke: tauri::ipc::Invoke| {
            if !matches!(invoke.message.command(), $(stringify!($worker)) | *) {
                let handler: fn(tauri::ipc::Invoke) -> bool = tauri::generate_handler![$($here),*];
                return handler(invoke);
            }
            tauri::async_runtime::spawn_blocking(move || {
                let handler: fn(tauri::ipc::Invoke) -> bool = tauri::generate_handler![$($worker),*];
                handler(invoke);
            });
            true
        }
    };
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(target_os = "android")]
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("funkot"),
    );
    #[cfg(not(target_os = "android"))]
    env_logger::init();

    let builder = funkot_shell::builder()
        .manage(AppState::default())
        .setup(|app| {
            #[cfg(all(target_os = "windows", feature = "verified-capture"))]
            let capture_control =
                verified_capture_control::prepare(app.handle()).map_err(std::io::Error::other)?;
            #[cfg(target_os = "windows")]
            current_track_http::start(current_track_http_snapshot);
            #[cfg(not(target_os = "android"))]
            use tauri::Manager;
            let handle = app.handle().clone();
            let _ = runtime().app_handle.set(handle.clone());
            #[cfg(not(target_os = "android"))]
            match handle.path().app_data_dir() {
                Ok(data) => {
                    #[cfg(desktop)]
                    restore_desktop_window(&handle, &data);
                    let cache = data.join("funkot-cache");
                    preload_queue_tab(&handle, data, &cache);
                }
                Err(e) => {
                    log::warn!("setup: cannot resolve dirs, queue preload skipped: {e}");
                }
            }
            #[cfg(target_os = "android")]
            match resolve_dirs(&handle) {
                Ok(dirs) => {
                    let data = PathBuf::from(dirs.data_dir);
                    let cache = PathBuf::from(dirs.cache_dir);
                    preload_queue_tab(&handle, data, &cache);
                }
                Err(e) => {
                    log::warn!("setup: cannot resolve dirs, queue preload skipped: {e}");
                }
            }
            // Linux GUI debug: open the WebKit inspector with the window so a
            // render throw is visible. Svelte 5 does not catch throws during
            // an effect flush; production minifies the message to a URL.
            #[cfg(all(debug_assertions, desktop))]
            if let Some(w) = app.get_webview_window("main") {
                w.open_devtools();
            }
            #[cfg(all(target_os = "windows", feature = "verified-capture"))]
            if let Some(control) = capture_control {
                verified_capture_control::start(handle, control).map_err(std::io::Error::other)?;
            }
            Ok(())
        })
        .invoke_handler(commands! {
            on_receiving_thread: [
                poll_log,
                toggle_pause,
                skip_next,
                is_paused,
                player_state,
                resume_autodj,
                reset_analysis,
            ],
            on_worker_thread: [
                app_dirs,
                open_music_dir,
                set_music_dir,
                start,
                audition_transition,
                audition_again,
                flag_last_transition,
                undo_last_flag,
                list_flagged_tracks,
                dismiss_flags,
                undo_last_dismiss,
                refresh_library,
                playback_recovery_status,
                resolve_playback_recovery,
                list_track_tags,
                playlist_catalog,
                playlist_entries,
                playlist_command,
                update_track_tags,
                set_bars,
                set_label,
                set_folder_label,
                undo_last_folder_label,
                label_stats,
                clear_labels,
                clear_play_log,
                clear_play_counts,
                clear_track_play_count,
                remove_play_log_entry,
                list_new_arrivals,
                list_play_history,
                queue_state,
                get_allow_non_funkot,
                set_allow_non_funkot,
                get_labeling_mode,
                set_labeling_mode,
                get_locale,
                set_locale,
                share_feedback,
                take_pending_import,
            ],
        });
    funkot_shell::run(
        builder,
        tauri::generate_context!(),
        Box::new(|app, event| {
            #[cfg(target_os = "ios")]
            let _ = (app, event);
            #[cfg(desktop)]
            on_desktop_run_event(app, &event);
            #[cfg(target_os = "android")]
            {
                let _ = app;
                if let tauri::RunEvent::Exit = event {
                    // tao otherwise calls std::process::exit, running libc's
                    // global finalizers while Android's WebView/render threads
                    // are still alive. On Pixel this crashes in graphics
                    // teardown (__cxa_finalize -> WebViewFunctor -> Vulkan).
                    // Exit is the committed decision, after ExitRequested;
                    // Home/Back only background the task and never reach it.
                    // End all threads without running those finalizers, so
                    // audio stops and the next launch gets a fresh runtime.
                    // State is saved when changed, not by exit finalizers.
                    // SAFETY: _exit has no preconditions and never returns.
                    unsafe { libc::_exit(0) }
                }
            }
        }),
    );
}

#[cfg(target_os = "ios")]
fn platform_dirs(app: &tauri::AppHandle) -> Result<AppDirs, String> {
    use tauri::Manager;

    let data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let music = data.join("Music");
    let cache = data.join("funkot-cache");
    ensure_dirs(Some(&music), &cache, &data)?;
    Ok(AppDirs {
        music_dir: music.to_string_lossy().into_owned(),
        cache_dir: cache.to_string_lossy().into_owned(),
        data_dir: data.to_string_lossy().into_owned(),
        music_dir_custom: None,
        music_dir_unavailable: false,
        music_dir_needed: false,
        music_dir_configurable: false,
    })
}

// The example's tests run with the library's, so they do not need a second test binary.
#[cfg(test)]
#[allow(dead_code, clippy::duplicate_mod)]
#[path = "../examples/diagnostic_cycle_reference.rs"]
mod diagnostic_cycle_reference;

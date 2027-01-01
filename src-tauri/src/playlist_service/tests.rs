use super::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

struct Fixture {
    data: tempfile::TempDir,
    cache: tempfile::TempDir,
    queue: SharedQueue,
    service: Shared,
}

#[test]
fn isolated_source_fixture_keeps_relative_cache_outside_checkout() {
    let parent = isolated_source_fixture(
        "playlist_service::tests::isolated_source_fixture_keeps_relative_cache_outside_checkout",
    );
    let cache = Path::new("funkot-cache/isolation-regression");
    if parent {
        assert!(
            !cache.exists(),
            "fixture child wrote its relative cache into the checkout"
        );
    } else {
        fs::create_dir_all(cache.parent().unwrap()).unwrap();
        fs::write(cache, b"synthetic cache").unwrap();
    }
}

fn isolated_source_fixture(name: &str) -> bool {
    use std::io::{BufRead, Read, Write};
    use std::process::{Command, Stdio};
    if std::env::var("FUNKOT_ISOLATED_SOURCE_FIXTURE")
        .ok()
        .as_deref()
        == Some(name)
    {
        println!("source-fixture-exec");
        std::io::stdout().flush().unwrap();
        return false;
    }
    let directory = tempfile::tempdir().unwrap();
    let stores = crate::playback_state::process_spawn_guard();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .current_dir(directory.path())
        .args(["--exact", name, "--nocapture", "--test-threads=1"])
        .env("FUNKOT_ISOLATED_SOURCE_FIXTURE", name)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let mut output = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut captured = String::new();
    loop {
        let mut line = String::new();
        assert_ne!(
            output.read_line(&mut line).unwrap(),
            0,
            "source fixture did not confirm exec: {name}"
        );
        captured.push_str(&line);
        if line.contains("source-fixture-exec") {
            break;
        }
    }
    drop(stores);
    output.read_to_string(&mut captured).unwrap();
    let status = child.wait().unwrap();
    directory
        .close()
        .expect("remove child fixture working directory");
    assert!(
        status.success()
            && captured.contains("running 1 test")
            && captured.contains("test result: ok. 1 passed; 0 failed; 0 ignored;"),
        "isolated source fixture failed: {name}\n{captured}"
    );
    true
}

struct SessionRestore(store::Session);

impl Drop for SessionRestore {
    fn drop(&mut self) {
        *crate::control()
            .session
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = self.0.clone();
    }
}

impl Fixture {
    fn new() -> Self {
        let data = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let queue = queue::new_shared_queue();
        let service = Arc::new(Mutex::new(Service::new(
            data.path(),
            cache.path(),
            queue.clone(),
        )));
        Self {
            data,
            cache,
            queue,
            service,
        }
    }
    fn file(&self, name: &str) -> PathBuf {
        let path = self.data.path().join(name);
        fs::write(&path, format!("synthetic {name}")).unwrap();
        self.store_analysis(&path, true);
        path
    }
    fn wav(&self, name: &str) -> PathBuf {
        self.write_wav(name, vec![0u8; 44_100 * 2])
    }
    /// Kicks at 180 BPM. The engine rejects tracks without onsets or shorter than 30 seconds.
    fn beat_wav(&self, name: &str, seconds: usize) -> PathBuf {
        const BEAT: usize = 44_100 / 3;
        self.write_wav(
            name,
            (0..44_100 * seconds)
                .flat_map(|frame| {
                    let t = (frame % BEAT) as f32 / 44_100.0;
                    let sample =
                        (t * 60.0 * std::f32::consts::TAU).sin() * (-t * 30.0).exp() * 24_000.0;
                    (sample as i16).to_le_bytes()
                })
                .collect(),
        )
    }
    fn write_wav(&self, name: &str, pcm: Vec<u8>) -> PathBuf {
        let path = self.data.path().join(name);
        let sample_rate = 44_100u32;
        let data_len = pcm.len() as u32;
        let mut wav = Vec::with_capacity(44 + pcm.len());
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_len).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_len.to_le_bytes());
        wav.extend_from_slice(&pcm);
        fs::write(&path, wav).unwrap();
        funkot_core::decode::decode_file(&path).expect("generated WAV must decode");
        path
    }
    fn store_analysis(&self, path: &Path, is_funkot: bool) {
        let buffer = funkot_core::decode::AudioBuffer {
            sample_rate: 48_000,
            frames: 48_000 * 30,
            samples: Vec::new(),
        };
        let mut analysis =
            funkot_core::cache::provisional(&buffer, path.file_name().unwrap().to_str().unwrap());
        analysis.is_funkot = is_funkot;
        analysis.needs_reanalysis = false;
        let hash = funkot_core::cache::content_hash(path).unwrap();
        funkot_core::cache::store(self.cache.path(), &hash, &analysis).unwrap();
        let mut index = store::load_hash_index(self.data.path()).index;
        store::resolve_library_file(path, &mut index).unwrap();
        store::save_hash_index(self.data.path(), &index).unwrap();
    }
    fn track(path: &Path) -> TrackRef {
        TrackRef {
            content_hash: funkot_core::cache::content_hash(path).unwrap(),
            preferred_path: path.into(),
            title: path.file_name().unwrap().to_string_lossy().into(),
            artist: String::new(),
        }
    }
    fn install(&self, name: &str, tracks: Vec<TrackRef>) -> String {
        let mut owner = self.service.lock().unwrap();
        let id = owner.catalog.create(name, tracks).unwrap();
        owner.disk.persist(&owner.catalog).unwrap();
        id
    }
    fn request(&self, request_id: &str, action: Action) -> Request {
        Request {
            request_id: request_id.into(),
            target: self.service.lock().unwrap().target(),
            action,
        }
    }
    fn command(&self, request_id: &str, action: Action) -> Result<CommandResult, CommandError> {
        command_with(&self.service, self.request(request_id, action), None)
    }
}

fn favorite_action(path: &Path, favorite: bool) -> Action {
    Action::SetFavorite {
        track: TrackTarget {
            path: path.to_string_lossy().into(),
            expected_hash: Some(funkot_core::cache::content_hash(path).unwrap()),
        },
        favorite,
    }
}

#[test]
fn notification_favorite_uses_the_displayed_track_and_persists_without_duplicates() {
    if isolated_source_fixture("playlist_service::tests::notification_favorite_uses_the_displayed_track_and_persists_without_duplicates") { return; }
    let fixture = Fixture::new();
    let shown = fixture.file("shown.wav");
    let next = fixture.file("next.wav");
    let target = TrackTarget {
        path: shown.to_string_lossy().into(),
        expected_hash: Some(Fixture::track(&shown).content_hash),
    };
    let ordinary = fixture.install("Saved", vec![Fixture::track(&next)]);
    fixture
        .command(
            "select-saved",
            Action::Select {
                id: Some(ordinary.clone()),
            },
        )
        .unwrap();
    let definition = fixture
        .service
        .lock()
        .unwrap()
        .catalog
        .definition(&ordinary)
        .unwrap()
        .clone();
    assert_eq!(
        add_notification_favorite(&fixture.service, target.clone())
            .unwrap()
            .added,
        1
    );
    assert_eq!(
        add_notification_favorite(&fixture.service, target)
            .unwrap()
            .added,
        0
    );
    let owner = fixture.service.lock().unwrap();
    assert_eq!(owner.active(), Some(ordinary.as_str()));
    assert_eq!(owner.catalog.definition(&ordinary).unwrap(), &definition);
    assert_eq!(
        owner.catalog_view().favorite_hashes,
        vec![Fixture::track(&shown).content_hash]
    );
    drop(owner);
    let reopened = Service::new(
        fixture.data.path(),
        fixture.cache.path(),
        queue::new_shared_queue(),
    );
    assert_eq!(
        reopened.catalog_view().favorite_hashes,
        vec![Fixture::track(&shown).content_hash]
    );
}

#[test]
fn notification_favorite_rejects_missing_or_changed_identity_and_preserves_save_failures() {
    if isolated_source_fixture("playlist_service::tests::notification_favorite_rejects_missing_or_changed_identity_and_preserves_save_failures") { return; }
    let fixture = Fixture::new();
    let shown = fixture.file("shown.wav");
    let target = TrackTarget {
        path: shown.to_string_lossy().into(),
        expected_hash: Some(Fixture::track(&shown).content_hash),
    };
    let unidentified = TrackTarget {
        expected_hash: None,
        ..target.clone()
    };
    assert_eq!(
        add_notification_favorite(&fixture.service, unidentified)
            .err()
            .unwrap()
            .code,
        "identity_unavailable"
    );
    fixture
        .command(
            "create-saved",
            Action::Create {
                name: "Saved".into(),
            },
        )
        .unwrap();
    let file = fixture.data.path().join("playback-state.json");
    let before = fs::read(&file).unwrap();
    crate::playback_state::set_fail_persist_stage(2);
    assert_eq!(
        add_notification_favorite(&fixture.service, target.clone())
            .err()
            .unwrap()
            .code,
        "persist_failed"
    );
    assert_eq!(fs::read(&file).unwrap(), before);
    assert!(fixture
        .service
        .lock()
        .unwrap()
        .catalog_view()
        .favorite_hashes
        .is_empty());
    fs::write(&shown, "replacement audio with a different identity").unwrap();
    assert_eq!(
        add_notification_favorite(&fixture.service, target)
            .err()
            .unwrap()
            .code,
        "identity_changed"
    );
    assert_eq!(fs::read(&file).unwrap(), before);
    assert!(fixture
        .service
        .lock()
        .unwrap()
        .catalog_view()
        .favorite_hashes
        .is_empty());
}

#[test]
fn opening_existing_catalog_adds_favorites_in_memory_without_writing_user_data() {
    if isolated_source_fixture("playlist_service::tests::opening_existing_catalog_adds_favorites_in_memory_without_writing_user_data") { return; }
    let data = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut old = Catalog::default();
    let id = old.create("Favorites", vec![]).unwrap();
    PlaylistStore::load(data.path()).persist(&old).unwrap();
    let file = data.path().join("playback-state.json");
    let bytes = fs::read(&file).unwrap();
    let service = Service::new(data.path(), cache.path(), queue::new_shared_queue());
    assert_eq!(service.catalog_view().lists.len(), 2);
    assert_eq!(
        service.catalog.definition(&id).unwrap(),
        old.definition(&id).unwrap()
    );
    assert!(service
        .catalog
        .definition(FAVORITES_ID)
        .unwrap()
        .entries
        .is_empty());
    assert_eq!(fs::read(&file).unwrap(), bytes);
}

#[test]
fn favorites_save_by_hash_without_selecting_or_editing_other_lists() {
    if isolated_source_fixture(
        "playlist_service::tests::favorites_save_by_hash_without_selecting_or_editing_other_lists",
    ) {
        return;
    }
    let fixture = Fixture::new();
    assert!(fixture
        .service
        .lock()
        .unwrap()
        .catalog_view()
        .lists
        .iter()
        .any(|list| list.id == FAVORITES_ID && list.total == 0));
    let a = fixture.file("favorite.wav");
    let copy = fixture.data.path().join("copy.wav");
    fs::copy(&a, &copy).unwrap();
    let ordinary = fixture.install("Saved", vec![Fixture::track(&a), Fixture::track(&a)]);
    fixture
        .command(
            "select-saved",
            Action::Select {
                id: Some(ordinary.clone()),
            },
        )
        .unwrap();
    let definition = fixture
        .service
        .lock()
        .unwrap()
        .catalog
        .definition(&ordinary)
        .unwrap()
        .clone();
    assert_eq!(
        fixture
            .command("favorite", favorite_action(&a, true))
            .unwrap()
            .added,
        1
    );
    assert_eq!(
        fixture
            .command("favorite-copy", favorite_action(&copy, true))
            .unwrap()
            .added,
        0
    );
    let owner = fixture.service.lock().unwrap();
    assert_eq!(owner.active(), Some(ordinary.as_str()));
    assert_eq!(owner.catalog.definition(&ordinary).unwrap(), &definition);
    assert_eq!(
        owner.catalog_view().favorite_hashes,
        vec![Fixture::track(&a).content_hash]
    );
    assert!(queue::pending_snapshot(&fixture.queue).is_empty());
    drop(owner);
    let reopened = Service::new(
        fixture.data.path(),
        fixture.cache.path(),
        queue::new_shared_queue(),
    );
    assert_eq!(
        reopened
            .catalog
            .definition(FAVORITES_ID)
            .unwrap()
            .entries
            .len(),
        1
    );
    assert_eq!(reopened.catalog.definition(&ordinary).unwrap(), &definition);
}

#[test]
fn favorite_failures_keep_membership_and_missing_tracks_can_be_unfavorited() {
    if isolated_source_fixture("playlist_service::tests::favorite_failures_keep_membership_and_missing_tracks_can_be_unfavorited") { return; }
    let fixture = Fixture::new();
    let a = fixture.file("favorite.wav");
    fixture
        .command(
            "create-saved",
            Action::Create {
                name: "Saved".into(),
            },
        )
        .unwrap();
    let file = fixture.data.path().join("playback-state.json");
    let before = fs::read(&file).unwrap();
    crate::playback_state::set_fail_persist_stage(2);
    assert_eq!(
        fixture
            .command("failed-add", favorite_action(&a, true))
            .err()
            .unwrap()
            .code,
        "persist_failed"
    );
    assert_eq!(fs::read(&file).unwrap(), before);
    assert!(fixture
        .service
        .lock()
        .unwrap()
        .catalog_view()
        .favorite_hashes
        .is_empty());
    fixture.command("add", favorite_action(&a, true)).unwrap();
    let remove = favorite_action(&a, false);
    let saved = fs::read(&file).unwrap();
    fs::remove_file(&a).unwrap();
    crate::playback_state::set_fail_persist_stage(2);
    assert_eq!(
        fixture
            .command("failed-remove", remove.clone())
            .err()
            .unwrap()
            .code,
        "persist_failed"
    );
    assert_eq!(fs::read(&file).unwrap(), saved);
    assert_eq!(
        fixture
            .service
            .lock()
            .unwrap()
            .catalog_view()
            .favorite_hashes
            .len(),
        1
    );
    fixture.command("remove", remove).unwrap();
    assert!(fixture
        .service
        .lock()
        .unwrap()
        .catalog_view()
        .favorite_hashes
        .is_empty());
    let reopened = Service::new(
        fixture.data.path(),
        fixture.cache.path(),
        queue::new_shared_queue(),
    );
    assert!(reopened.catalog_view().favorite_hashes.is_empty());
}

#[test]
fn favorite_requests_preserve_identity_freshness_and_receipt_replay() {
    if isolated_source_fixture(
        "playlist_service::tests::favorite_requests_preserve_identity_freshness_and_receipt_replay",
    ) {
        return;
    }
    let fixture = Fixture::new();
    let a = fixture.file("favorite.wav");
    let request = fixture.request("favorite", favorite_action(&a, true));
    let stale = fixture.request("old-target", favorite_action(&a, false));
    assert_eq!(
        command_with(&fixture.service, request.clone(), None)
            .unwrap()
            .added,
        1
    );
    assert_eq!(
        command_with(&fixture.service, request, None).unwrap().added,
        1
    );
    assert_eq!(
        command_with(&fixture.service, stale, None)
            .err()
            .unwrap()
            .code,
        "stale"
    );
    assert_eq!(
        fixture
            .service
            .lock()
            .unwrap()
            .catalog
            .definition(FAVORITES_ID)
            .unwrap()
            .entries
            .len(),
        1
    );
    let changed = Action::SetFavorite {
        track: TrackTarget {
            path: a.to_string_lossy().into(),
            expected_hash: Some("wrong".into()),
        },
        favorite: true,
    };
    assert_eq!(
        fixture
            .command("changed-identity", changed)
            .err()
            .unwrap()
            .code,
        "identity_changed"
    );
}

#[test]
fn active_favorites_use_the_existing_source_fence_and_keep_started_membership() {
    if isolated_source_fixture("playlist_service::tests::active_favorites_use_the_existing_source_fence_and_keep_started_membership") { return; }
    let fixture = Fixture::new();
    let a = fixture.file("a.wav");
    let b = fixture.file("b.wav");
    fixture
        .command("favorite-a", favorite_action(&a, true))
        .unwrap();
    fixture
        .command("favorite-b", favorite_action(&b, true))
        .unwrap();
    fixture
        .command(
            "select",
            Action::Select {
                id: Some(FAVORITES_ID.into()),
            },
        )
        .unwrap();
    let duplicate = fixture
        .command(
            "append-duplicate",
            Action::Append {
                tracks: vec![TrackTarget {
                    path: a.to_string_lossy().into(),
                    expected_hash: None,
                }],
                mode: "single".into(),
            },
        )
        .unwrap();
    assert_eq!((duplicate.added, duplicate.skipped), (0, 1));
    let mut source = ManagedSource {
        service: fixture.service.clone(),
        epoch: 0,
    };
    let first = source.next().unwrap();
    let second = source.next().unwrap();
    let player = playback(&[first, second], 4096);
    fixture
        .service
        .lock()
        .unwrap()
        .reconcile_with(Some(&player));
    assert_eq!(
        fixture
            .service
            .lock()
            .unwrap()
            .catalog_view()
            .favorite_hashes
            .len(),
        2
    );
    let request = fixture.request("remove-future", favorite_action(&b, false));
    let before = fs::read(fixture.data.path().join("playback-state.json")).unwrap();
    crate::playback_state::set_fail_persist_stage(2);
    assert_eq!(
        command_with(&fixture.service, request.clone(), Some(&player))
            .err()
            .unwrap()
            .code,
        "persist_failed"
    );
    assert_eq!(
        fs::read(fixture.data.path().join("playback-state.json")).unwrap(),
        before
    );
    assert_eq!(
        fixture
            .service
            .lock()
            .unwrap()
            .catalog_view()
            .favorite_hashes
            .len(),
        2
    );
    command_with(&fixture.service, request, Some(&player)).unwrap();
    let owner = fixture.service.lock().unwrap();
    assert_eq!(
        owner.catalog_view().favorite_hashes,
        vec![Fixture::track(&a).content_hash]
    );
    assert_eq!(
        owner
            .catalog
            .definition(FAVORITES_ID)
            .unwrap()
            .entries
            .len(),
        1
    );
    assert!(owner
        .claims
        .values()
        .filter(|claim| claim.entry.is_some() && claim.item.path == b)
        .all(|claim| claim.cancelled));
}

#[test]
fn conflict_resolution_hydrates_the_live_queue_after_its_single_durable_commit() {
    if isolated_source_fixture("playlist_service::tests::conflict_resolution_hydrates_the_live_queue_after_its_single_durable_commit") { return; }
    let data = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let queue = queue::new_shared_queue();
    let queue_items = vec![
        QueueItem::manual(data.path().join("queue-a.wav")),
        QueueItem::manual(data.path().join("queue-a.wav")),
    ];
    let catalog_items = vec![QueueItem::automatic(data.path().join("catalog-b.wav"))];
    let catalog = Catalog {
        normal: Some(NormalResume {
            items: catalog_items,
            folder_pos: Some(4),
        }),
        ..Default::default()
    };
    fs::write(
        data.path().join("queue.json"),
        serde_json::to_vec(&queue_items).unwrap(),
    )
    .unwrap();
    fs::write(
        data.path().join("session.json"),
        serde_json::to_vec(&store::Session::new()).unwrap(),
    )
    .unwrap();
    fs::write(
        data.path().join("playlists.json"),
        serde_json::to_vec(&catalog).unwrap(),
    )
    .unwrap();
    fs::write(
        data.path().join("settings.json"),
        serde_json::to_vec(&store::Settings::default()).unwrap(),
    )
    .unwrap();
    let mut service = Service::new(data.path(), cache.path(), queue.clone());
    let token = match service.recovery_status() {
        crate::playback_state::PlaybackRecoveryStatus::LegacyNormalConflict { token, .. } => token,
        status => panic!("expected conflict, got {status:?}"),
    };

    crate::playback_state::set_fail_persist_stage(3);
    assert!(service
        .resolve_legacy_normal_conflict(token, crate::playback_state::LegacyNormalChoice::QueueFile)
        .is_err());
    assert!(matches!(
        service.recovery_status(),
        crate::playback_state::PlaybackRecoveryStatus::LegacyNormalConflict { .. }
    ));
    assert!(queue::pending_snapshot(&queue).is_empty());

    let restored = service
        .resolve_legacy_normal_conflict(token, crate::playback_state::LegacyNormalChoice::QueueFile)
        .unwrap();
    assert_eq!(restored.folder_pos, Some(4));
    assert_eq!(queue::pending_snapshot(&queue), queue_items);
    assert_eq!(service.catalog.normal.as_ref().unwrap().items, queue_items);
    assert_eq!(
        service.recovery_status(),
        crate::playback_state::PlaybackRecoveryStatus::Ready
    );
    let snapshot = crate::playback_state::PlaybackStore::open(data.path())
        .snapshot()
        .unwrap();
    assert_eq!(snapshot.queue, queue_items);
    assert_eq!(snapshot.session, store::Session::new());
}

#[test]
fn moved_identity_resolves_but_changed_content_is_skipped_once_without_fallback() {
    if isolated_source_fixture("playlist_service::tests::moved_identity_resolves_but_changed_content_is_skipped_once_without_fallback") { return; }
    let fixture = Fixture::new();
    let original = fixture.file("original.wav");
    let reference = Fixture::track(&original);
    let moved = fixture.data.path().join("moved.wav");
    fs::rename(&original, &moved).unwrap();
    let mut index = store::HashIndex::new();
    store::resolve_library_file(&moved, &mut index).unwrap();
    store::save_hash_index(fixture.data.path(), &index).unwrap();
    assert_eq!(
        fixture.service.lock().unwrap().lookup(&reference).unwrap(),
        moved
    );
    fs::write(&moved, b"different content at the previously resolved path").unwrap();
    fs::write(&original, b"different content at the preferred path").unwrap();
    assert!(fixture.service.lock().unwrap().lookup(&reference).is_err());

    let id = fixture.install("unavailable", vec![reference.clone(), reference]);
    let normal = fixture.file("normal.wav");
    let normal_item = QueueItem::manual(normal.clone());
    queue::replace_pending(&fixture.queue, vec![normal_item.clone()]);
    fixture
        .command(
            "select-unavailable",
            Action::Select {
                id: Some(id.clone()),
            },
        )
        .unwrap();
    let mut source = ManagedSource {
        service: fixture.service.clone(),
        epoch: 0,
    };
    assert!(source.next().is_none());
    assert!(source.next().is_none());
    let owner = fixture.service.lock().unwrap();
    assert_eq!(owner.catalog.definition(&id).unwrap().entries.len(), 2);
    assert_eq!(owner.catalog.run(&id).unwrap().failures.len(), 2);
    assert!(owner.catalog.remaining(&id).unwrap().is_empty());
    assert_eq!(queue::pending_snapshot(&fixture.queue), vec![normal_item]);
}

#[test]
fn starting_distinct_duplicate_occurrences_preserves_definition() {
    if isolated_source_fixture(
        "playlist_service::tests::starting_distinct_duplicate_occurrences_preserves_definition",
    ) {
        return;
    }
    let fixture = Fixture::new();
    let path = fixture.file("same.wav");
    let id = fixture.install(
        "duplicates",
        vec![Fixture::track(&path), Fixture::track(&path)],
    );
    fixture
        .command(
            "select",
            Action::Select {
                id: Some(id.clone()),
            },
        )
        .unwrap();
    let mut source = ManagedSource {
        service: fixture.service.clone(),
        epoch: 0,
    };
    let (first, _) = source.next().unwrap();
    let (second, _) = source.next().unwrap();
    assert_ne!(
        first, second,
        "engine indices identify occurrences, not paths"
    );
    let before = fixture
        .service
        .lock()
        .unwrap()
        .catalog
        .definition(&id)
        .unwrap()
        .entries
        .clone();
    fixture.service.lock().unwrap().started(first);
    let owner = fixture.service.lock().unwrap();
    assert_eq!(owner.catalog.definition(&id).unwrap().entries, before);
    assert_eq!(owner.catalog.remaining(&id).unwrap().len(), 1);
    assert_eq!(owner.claims[&first].entry, Some(before[0].entry_id.clone()));
    assert_eq!(
        owner.claims[&second].entry,
        Some(before[1].entry_id.clone())
    );
}

#[test]
fn request_receipt_replays_only_the_identical_source_and_revision_command() {
    if isolated_source_fixture("playlist_service::tests::request_receipt_replays_only_the_identical_source_and_revision_command") { return; }
    let fixture = Fixture::new();
    let created = fixture
        .command("create", Action::Create { name: "set".into() })
        .unwrap()
        .created_id
        .unwrap();
    let target = fixture.service.lock().unwrap().target();
    let request = Request {
        request_id: "select".into(),
        target: target.clone(),
        action: Action::Select {
            id: Some(created.clone()),
        },
    };
    command_with(&fixture.service, request.clone(), None).unwrap();
    let replay = command_with(&fixture.service, request, None);
    assert!(replay.is_ok());
    let changed_payload = Request {
        request_id: "select".into(),
        target,
        action: Action::Select { id: None },
    };
    assert_eq!(
        command_with(&fixture.service, changed_payload, None)
            .err()
            .unwrap()
            .code,
        "stale"
    );
    assert_eq!(
        fixture.service.lock().unwrap().active(),
        Some(created.as_str())
    );
}

#[test]
fn source_switch_waits_for_initial_engine_control_handle() {
    if isolated_source_fixture(
        "playlist_service::tests::source_switch_waits_for_initial_engine_control_handle",
    ) {
        return;
    }
    let fixture = Fixture::new();
    let normal_a = fixture.file("normal-a.wav");
    queue::replace_pending(&fixture.queue, vec![QueueItem::manual(normal_a)]);
    let normal = HostSource::new(
        fixture.queue.clone(),
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![],
            pos: 0,
        },
    );
    let mut source = configure(&fixture.service, normal);
    let (index, _) = source.next().unwrap();
    let playlist = fixture.install("playlist", vec![]);
    let error = fixture
        .command("playlist", Action::Select { id: Some(playlist) })
        .err()
        .unwrap();
    assert_eq!(error.code, "busy");
    let owner = fixture.service.lock().unwrap();
    assert_eq!(owner.active(), None);
    assert!(owner.claims[&index].live);
    assert!(!owner.claims[&index].cancelled);
}

#[test]
fn stale_save_aborts_without_publishing_candidate_or_altering_claims() {
    if isolated_source_fixture("playlist_service::tests::stale_save_aborts_without_publishing_candidate_or_altering_claims") { return; }
    let fixture = Fixture::new();
    let path = fixture.file("claim.wav");
    let id = fixture.install("before", vec![Fixture::track(&path)]);
    fixture
        .command(
            "select",
            Action::Select {
                id: Some(id.clone()),
            },
        )
        .unwrap();
    let mut source = ManagedSource {
        service: fixture.service.clone(),
        epoch: 0,
    };
    let (index, _) = source.next().unwrap();
    fixture.service.lock().unwrap().started(index);
    let (catalog, current, future) = {
        let owner = fixture.service.lock().unwrap();
        (
            owner.catalog.clone(),
            owner.current_index,
            owner
                .future_claims()
                .into_iter()
                .map(|(i, _)| i)
                .collect::<Vec<_>>(),
        )
    };
    let file = fixture.data.path().join("playback-state.json");
    fs::write(&file, b"external update").unwrap();
    assert_eq!(
        fixture
            .command(
                "rename",
                Action::Rename {
                    id: id.clone(),
                    name: "after".into()
                }
            )
            .err()
            .unwrap()
            .code,
        "stale"
    );
    let owner = fixture.service.lock().unwrap();
    assert_eq!(owner.catalog, catalog);
    assert_eq!(owner.current_index, current);
    assert_eq!(
        owner
            .future_claims()
            .into_iter()
            .map(|(i, _)| i)
            .collect::<Vec<_>>(),
        future
    );
    assert_eq!(fs::read(&file).unwrap(), b"external update");
}

#[test]
fn removed_current_is_not_restored_by_a_new_service() {
    if isolated_source_fixture(
        "playlist_service::tests::removed_current_is_not_restored_by_a_new_service",
    ) {
        return;
    }
    let fixture = Fixture::new();
    let path = fixture.file("current.wav");
    let id = fixture.install("set", vec![Fixture::track(&path)]);
    fixture
        .command(
            "select",
            Action::Select {
                id: Some(id.clone()),
            },
        )
        .unwrap();
    let mut source = ManagedSource {
        service: fixture.service.clone(),
        epoch: 0,
    };
    let (index, _) = source.next().unwrap();
    fixture.service.lock().unwrap().started(index);
    let entry_id = fixture.service.lock().unwrap().claims[&index]
        .entry
        .clone()
        .unwrap();
    fixture
        .command("remove", Action::Remove { id, entry_id })
        .unwrap();
    let Fixture {
        data,
        cache,
        queue,
        service,
    } = fixture;
    drop(source);
    drop(service);
    let reopened = Service::new(data.path(), cache.path(), queue.clone());
    assert!(reopened.restored.is_none());
    assert!(reopened.catalog.current.is_none());
}

#[test]
fn delayed_started_event_consumes_its_occurrence_without_rolling_current_backward() {
    if isolated_source_fixture("playlist_service::tests::delayed_started_event_consumes_its_occurrence_without_rolling_current_backward") { return; }
    let fixture = Fixture::new();
    let first_path = fixture.file("first.wav");
    let second_path = fixture.file("second.wav");
    let id = fixture.install(
        "set",
        vec![Fixture::track(&first_path), Fixture::track(&second_path)],
    );
    fixture
        .command(
            "select",
            Action::Select {
                id: Some(id.clone()),
            },
        )
        .unwrap();
    let mut source = ManagedSource {
        service: fixture.service.clone(),
        epoch: 0,
    };
    let (first, _) = source.next().unwrap();
    let (second, _) = source.next().unwrap();
    let mut owner = fixture.service.lock().unwrap();
    assert!(owner.queue_view().2.is_empty());
    owner.started(second);
    owner.observe_started(first, None);
    let (reserved, pending, in_flight) = owner.queue_view();
    assert!(reserved.is_none() && pending.is_empty());
    assert_eq!(
        in_flight.iter().map(|item| &item.path).collect::<Vec<_>>(),
        vec![&second_path]
    );
    assert_eq!(owner.current_index, Some(second));
    assert!(!owner.claims[&first].live);
    assert_eq!(owner.catalog.remaining(&id).unwrap().len(), 0);
}

#[test]
fn preparing_and_finished_empty_engine_do_not_consume_playlist_occurrences() {
    if isolated_source_fixture("playlist_service::tests::preparing_and_finished_empty_engine_do_not_consume_playlist_occurrences") { return; }
    let fixture = Fixture::new();
    let a = fixture.file("a.wav");
    let b = fixture.file("b.wav");
    let id = fixture.install(
        "repeated",
        vec![
            Fixture::track(&a),
            Fixture::track(&b),
            Fixture::track(&a),
            Fixture::track(&b),
            Fixture::track(&a),
        ],
    );
    let other = fixture.install("other", vec![Fixture::track(&a), Fixture::track(&b)]);
    fixture
        .command(
            "select",
            Action::Select {
                id: Some(id.clone()),
            },
        )
        .unwrap();

    let mut source = ManagedSource {
        service: fixture.service.clone(),
        epoch: 0,
    };
    let prepared: Vec<_> = (0..5)
        .map(|_| source.next().expect("claim to prepare"))
        .collect();
    assert!(
        source.next().is_none(),
        "all remaining rows are claimed, not started"
    );
    {
        let owner = fixture.service.lock().unwrap();
        assert_eq!(
            owner.catalog.remaining(&id).unwrap().len(),
            5,
            "preparation has no playback evidence"
        );
        assert!(owner.catalog.run(&id).unwrap().failures.is_empty());
        assert_eq!(owner.catalog.remaining(&other).unwrap().len(), 2);
    }

    let empty = playback(&[], 64);
    assert!(empty.render.lock().unwrap().engine.is_finished());
    fixture.service.lock().unwrap().reconcile_with(Some(&empty));
    let owner = fixture.service.lock().unwrap();
    assert_eq!(owner.catalog.remaining(&id).unwrap().len(), prepared.len());
    assert!(owner.catalog.run(&id).unwrap().failures.is_empty());
    assert_eq!(owner.catalog.remaining(&other).unwrap().len(), 2);
}

#[test]
fn real_engine_events_for_all_prepared_occurrences_are_consumed_by_index() {
    if isolated_source_fixture("playlist_service::tests::real_engine_events_for_all_prepared_occurrences_are_consumed_by_index") { return; }
    let _globals = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let fixture = Fixture::new();
    let a = fixture.file("a.wav");
    let b = fixture.file("b.wav");
    let id = fixture.install(
        "repeated",
        vec![
            Fixture::track(&a),
            Fixture::track(&b),
            Fixture::track(&a),
            Fixture::track(&b),
            Fixture::track(&a),
        ],
    );
    let other = fixture.install("other", vec![Fixture::track(&a), Fixture::track(&b)]);
    fixture
        .command(
            "select",
            Action::Select {
                id: Some(id.clone()),
            },
        )
        .unwrap();
    let mut source = ManagedSource {
        service: fixture.service.clone(),
        epoch: 0,
    };
    let prepared: Vec<_> = (0..5).map(|_| source.next().unwrap()).collect();
    let entries = fixture
        .service
        .lock()
        .unwrap()
        .catalog
        .definition(&id)
        .unwrap()
        .entries
        .clone();

    let player = geometry_playback(&prepared);
    fixture
        .service
        .lock()
        .unwrap()
        .reconcile_with(Some(&player));
    {
        let owner = fixture.service.lock().unwrap();
        let run = owner.catalog.run(&id).unwrap();
        assert!(run.consumed.contains(&entries[0].entry_id));
        assert!(
            !run.consumed.contains(&entries[2].entry_id),
            "same path is still a distinct unplayed occurrence"
        );
        assert_eq!(owner.current_index, Some(prepared[0].0));
    }

    let started = emitted_track_starts(&player);
    assert_eq!(
        started,
        prepared.iter().map(|(index, _)| *index).collect::<Vec<_>>(),
        "each delivered service index must come from EngineEvent::TrackStarted"
    );
    let mut delayed = started.clone();
    delayed.rotate_left(1);
    {
        let mut owner = fixture.service.lock().unwrap();
        for index in delayed {
            let before = owner.catalog.run(&id).unwrap().consumed.len();
            owner.observe_started(index, Some(&player));
            let after = owner.catalog.run(&id).unwrap().consumed.len();
            assert_eq!(
                after,
                before + usize::from(index != started[0]),
                "only this emitted occurrence may advance progress"
            );
        }
        owner.observe_started(started[2], Some(&player));
        assert_eq!(
            owner.catalog.run(&id).unwrap().consumed.len(),
            5,
            "duplicate emitted event is idempotent"
        );
        let run = owner.catalog.run(&id).unwrap();
        assert!(entries
            .iter()
            .all(|entry| run.consumed.contains(&entry.entry_id)));
        assert!(run.failures.is_empty());
        assert_eq!(
            owner.disk.snapshot().unwrap().run(&id).unwrap().consumed,
            run.consumed
        );
        assert!(owner
            .disk
            .snapshot()
            .unwrap()
            .run(&id)
            .unwrap()
            .failures
            .is_empty());
        assert!(owner.catalog.current.is_none());
        assert!(
            owner.ended,
            "ended is derived from observed progress plus Engine finish"
        );
        assert_eq!(owner.catalog.remaining(&other).unwrap().len(), 2);
    }
}

#[test]
fn real_engine_snapshot_keeps_old_audible_current_and_rejects_cancelled_future_event() {
    if isolated_source_fixture("playlist_service::tests::real_engine_snapshot_keeps_old_audible_current_and_rejects_cancelled_future_event") { return; }
    let fixture = Fixture::new();
    let a = fixture.file("a.wav");
    let b = fixture.file("b.wav");
    let id = fixture.install("set", vec![Fixture::track(&a), Fixture::track(&b)]);
    let other = fixture.install("other", vec![Fixture::track(&a), Fixture::track(&b)]);
    fixture
        .command(
            "select",
            Action::Select {
                id: Some(id.clone()),
            },
        )
        .unwrap();
    let mut source = ManagedSource {
        service: fixture.service.clone(),
        epoch: 0,
    };
    let first = source.next().unwrap();
    let second = source.next().unwrap();
    let player = playback(&[first.clone(), second.clone()], 4096);
    fixture
        .service
        .lock()
        .unwrap()
        .reconcile_with(Some(&player));

    let request = fixture.request(
        "select-other",
        Action::Select {
            id: Some(other.clone()),
        },
    );
    command_with(&fixture.service, request, Some(&player)).unwrap();
    let mut owner = fixture.service.lock().unwrap();
    assert!(
        !owner.claims[&first.0].cancelled,
        "the real Engine snapshot keeps its audible claim"
    );
    assert!(owner.claims[&second.0].cancelled);
    let remaining_before_cancelled_event = owner.catalog.remaining(&id).unwrap().len();
    owner.observe_started(second.0, Some(&player));
    assert_eq!(
        owner.catalog.remaining(&id).unwrap().len(),
        remaining_before_cancelled_event
    );
    assert_eq!(
        owner.current_index,
        Some(first.0),
        "a cancelled future event cannot become current"
    );
    owner.observe_started(first.0, Some(&player));
    assert_eq!(owner.current_index, Some(first.0));
    assert_eq!(owner.catalog.remaining(&other).unwrap().len(), 2);
}

#[test]
fn restarted_run_rejects_delayed_old_start_and_old_engine_snapshot() {
    if isolated_source_fixture(
        "playlist_service::tests::restarted_run_rejects_delayed_old_start_and_old_engine_snapshot",
    ) {
        return;
    }
    let fixture = Fixture::new();
    let a = fixture.file("a.wav");
    let b = fixture.file("b.wav");
    let id = fixture.install("set", vec![Fixture::track(&a), Fixture::track(&b)]);
    fixture
        .command(
            "select",
            Action::Select {
                id: Some(id.clone()),
            },
        )
        .unwrap();
    let mut source = ManagedSource {
        service: fixture.service.clone(),
        epoch: 0,
    };
    let first = source.next().unwrap();
    let second = source.next().unwrap();
    let player = playback(&[first.clone(), second.clone()], 4096);

    let mut owner = fixture.service.lock().unwrap();
    owner.catalog.restart(&id).unwrap();
    owner.observe_started(second.0, Some(&player));
    let restarted = owner.catalog.run(&id).unwrap();
    assert!(restarted.consumed.is_empty());
    assert!(restarted.failures.is_empty());
    assert!(
        owner.catalog.current.is_none(),
        "an old-run snapshot cannot restore current playback"
    );
    assert_eq!(owner.catalog.remaining(&id).unwrap().len(), 2);
}

#[test]
fn lagging_started_event_keeps_snapshot_current_and_consumes_once() {
    if isolated_source_fixture(
        "playlist_service::tests::lagging_started_event_keeps_snapshot_current_and_consumes_once",
    ) {
        return;
    }
    let fixture = Fixture::new();
    let paths = ["older.wav", "newer.wav", "unplayed.wav"].map(|name| fixture.file(name));
    let id = fixture.install(
        "set",
        paths.iter().map(|path| Fixture::track(path)).collect(),
    );
    let other = fixture.install("other", vec![Fixture::track(&paths[0])]);
    fixture
        .command(
            "select",
            Action::Select {
                id: Some(id.clone()),
            },
        )
        .unwrap();
    let mut source = ManagedSource {
        service: fixture.service.clone(),
        epoch: 0,
    };
    let older = source.next().unwrap();
    let newer = source.next().unwrap();
    let player = playback(&[newer.clone(), older.clone()], 4096);

    let mut owner = fixture.service.lock().unwrap();
    owner.observe_started(newer.0, Some(&player));
    assert_eq!(owner.current_index, Some(newer.0));
    assert_eq!(
        owner.catalog.remaining(&id).unwrap().len(),
        2,
        "the matching event consumes only the snapshot track"
    );
    owner.observe_started(older.0, Some(&player));
    assert_eq!(
        owner.current_index,
        Some(newer.0),
        "a lagging event does not replace the newer snapshot"
    );
    let entries = owner.catalog.definition(&id).unwrap().entries.clone();
    let run = owner.catalog.run(&id).unwrap();
    assert!(run.consumed.contains(&entries[0].entry_id));
    assert!(run.consumed.contains(&entries[1].entry_id));
    assert!(
        !run.consumed.contains(&entries[2].entry_id),
        "an unclaimed row stays unplayed"
    );
    assert_eq!(owner.catalog.remaining(&other).unwrap().len(), 1);
    assert!(!owner.claims[&older.0].live);
    owner.observe_started(older.0, Some(&player));
    assert_eq!(
        owner.catalog.run(&id).unwrap().consumed.len(),
        2,
        "a duplicate event does not consume again"
    );
    assert_eq!(owner.current_index, Some(newer.0));
}

#[test]
fn rejected_save_keeps_lagging_start_progress_in_memory() {
    if isolated_source_fixture(
        "playlist_service::tests::rejected_save_keeps_lagging_start_progress_in_memory",
    ) {
        return;
    }
    let fixture = Fixture::new();
    let paths = ["older.wav", "newer.wav", "unplayed.wav"].map(|name| fixture.file(name));
    let id = fixture.install(
        "set",
        paths.iter().map(|path| Fixture::track(path)).collect(),
    );
    fixture
        .command(
            "select",
            Action::Select {
                id: Some(id.clone()),
            },
        )
        .unwrap();
    let mut source = ManagedSource {
        service: fixture.service.clone(),
        epoch: 0,
    };
    let older = source.next().unwrap();
    let newer = source.next().unwrap();
    let player = playback(&[newer.clone(), older.clone()], 4096);
    let file = fixture.data.path().join("playback-state.json");
    fs::write(&file, b"external update").unwrap();
    let mut owner = fixture.service.lock().unwrap();
    owner.observe_started(older.0, Some(&player));
    assert_eq!(owner.current_index, Some(newer.0));
    assert_eq!(
        owner.catalog.remaining(&id).unwrap().len(),
        1,
        "memory keeps the consumed snapshot and the lagging event"
    );
    assert!(owner.progress_error);
    assert_eq!(fs::read(&file).unwrap(), b"external update");
}

#[test]
fn failed_progress_save_is_retried_until_it_succeeds() {
    if isolated_source_fixture(
        "playlist_service::tests::failed_progress_save_is_retried_until_it_succeeds",
    ) {
        return;
    }
    let fixture = Fixture::new();
    crate::playback_state::set_fail_persist_stage(2);
    {
        let mut owner = fixture.service.lock().unwrap();
        owner.save_progress();
        assert!(owner.progress_error);
        assert_eq!(owner.store_status(), "persist_failed");
    }
    retry_progress(&fixture.service);
    let owner = fixture.service.lock().unwrap();
    assert!(!owner.progress_error);
    assert_ne!(owner.store_status(), "persist_failed");
    drop(owner);
    retry_progress(&fixture.service);
    assert!(!fixture.service.lock().unwrap().progress_error);
}

#[test]
fn failures_require_a_reason_and_a_matching_live_run_claim() {
    if isolated_source_fixture(
        "playlist_service::tests::failures_require_a_reason_and_a_matching_live_run_claim",
    ) {
        return;
    }
    let fixture = Fixture::new();
    let a = fixture.file("a.wav");
    let b = fixture.file("b.wav");
    let c = fixture.file("c.wav");
    let id = fixture.install(
        "set",
        vec![Fixture::track(&a), Fixture::track(&b), Fixture::track(&c)],
    );
    fixture
        .command(
            "select",
            Action::Select {
                id: Some(id.clone()),
            },
        )
        .unwrap();
    let mut source = ManagedSource {
        service: fixture.service.clone(),
        epoch: 0,
    };
    let first = source.next().unwrap();
    let second = source.next().unwrap();
    let third = source.next().unwrap();
    let entries = fixture
        .service
        .lock()
        .unwrap()
        .catalog
        .definition(&id)
        .unwrap()
        .entries
        .clone();

    let mut owner = fixture.service.lock().unwrap();
    owner.failed(first.0, " \t ");
    assert_eq!(owner.catalog.remaining(&id).unwrap().len(), 3);
    assert!(
        owner.claims[&first.0].live,
        "empty failure retains the claim for a later real start"
    );

    owner.failed(first.0, "decoder rejected stream");
    let run = owner.catalog.run(&id).unwrap();
    assert!(run.consumed.contains(&entries[0].entry_id));
    assert_eq!(
        run.failures[&entries[0].entry_id],
        "decoder rejected stream"
    );
    assert!(!run.consumed.contains(&entries[1].entry_id));

    owner.claims.get_mut(&second.0).unwrap().cancelled = true;
    owner.failed(second.0, "late cancelled failure");
    assert!(!owner
        .catalog
        .run(&id)
        .unwrap()
        .consumed
        .contains(&entries[1].entry_id));
    assert!(!owner
        .catalog
        .run(&id)
        .unwrap()
        .failures
        .contains_key(&entries[1].entry_id));

    owner.catalog.restart(&id).unwrap();
    owner.failed(third.0, "late old-run failure");
    let restarted = owner.catalog.run(&id).unwrap();
    assert!(restarted.consumed.is_empty());
    assert!(restarted.failures.is_empty());
}

fn playback(tracks: &[(usize, PathBuf)], frames: usize) -> crate::Playback {
    use funkot_core::engine::{Engine, PreparedTrack};
    use std::sync::atomic::AtomicBool;
    let prepared = tracks
        .iter()
        .map(|(index, path)| PreparedTrack {
            path: path.clone(),
            playlist_index: *index,
            samples: Arc::new(vec![0.25; frames * 2].into()),
            frames: frames as u64,
            first_downbeat_out: 0,
            outro_start_out: frames as u64,
            outro_end_anchored_out: frames as u64,
            intro_bars: 0,
            outro_bars: 0,
            gain_linear: 1.0,
            preview: false,
            head_only: false,
        })
        .collect();
    let mut engine =
        Engine::from_prepared(funkot_core::EngineOptions::default(), prepared).unwrap();
    engine.set_realtime(true);
    engine.render(&mut [0.0; 128]);
    let nav_tx = engine.nav_sender();
    let observation = Arc::new(crate::engine_observation::EngineObservation::new(
        engine.current_index(),
        engine.is_finished(),
    ));
    crate::Playback {
        paused: Arc::new(AtomicBool::new(false)),
        nav_tx,
        observation,
        event_tx: std::sync::mpsc::sync_channel(64).0,
        sample_rate: 48_000,
        render: Arc::new(Mutex::new(crate::RenderState {
            engine,
            audition: None,
            stall: crate::StallWatch::new(48_000),
            was_in_transition: false,
            overflow: Default::default(),
            #[cfg(debug_assertions)]
            ready_after: None,
        })),
    }
}

fn geometry_playback(tracks: &[(usize, PathBuf)]) -> crate::Playback {
    use funkot_core::engine::{Engine, PreparedTrack};
    use std::sync::atomic::AtomicBool;
    const SAMPLE_RATE: u32 = 198;
    const BAR_FRAMES: usize = 240;
    const FRAMES: usize = 90 * BAR_FRAMES;
    const OUTRO: usize = 26 * BAR_FRAMES;
    let prepared = tracks
        .iter()
        .map(|(index, path)| PreparedTrack {
            path: path.clone(),
            playlist_index: *index,
            samples: Arc::new(
                (0..FRAMES * 2)
                    .map(|frame| (frame % 11) as f32 / 11.0 - 0.5)
                    .collect(),
            ),
            frames: FRAMES as u64,
            first_downbeat_out: 0,
            outro_start_out: OUTRO as u64,
            outro_end_anchored_out: OUTRO as u64,
            intro_bars: 64,
            outro_bars: 64,
            gain_linear: 1.0,
            preview: false,
            head_only: false,
        })
        .collect();
    let options = funkot_core::EngineOptions {
        output_sample_rate: SAMPLE_RATE,
        highpass_hz: 30.0,
        loop_playlist: false,
        ..Default::default()
    };
    let mut engine = Engine::from_prepared(options, prepared).unwrap();
    engine.set_realtime(false);
    let nav_tx = engine.nav_sender();
    let observation = Arc::new(crate::engine_observation::EngineObservation::new(
        engine.current_index(),
        engine.is_finished(),
    ));
    crate::Playback {
        paused: Arc::new(AtomicBool::new(false)),
        nav_tx,
        observation,
        event_tx: std::sync::mpsc::sync_channel(64).0,
        sample_rate: SAMPLE_RATE,
        render: Arc::new(Mutex::new(crate::RenderState {
            engine,
            audition: None,
            stall: crate::StallWatch::new(SAMPLE_RATE),
            was_in_transition: false,
            overflow: Default::default(),
            #[cfg(debug_assertions)]
            ready_after: None,
        })),
    }
}

fn publish_observation(player: &crate::Playback) {
    let render = player.render.lock().unwrap();
    player
        .observation
        .publish(render.engine.current_index(), render.engine.is_finished());
}

fn emitted_track_starts(player: &crate::Playback) -> Vec<usize> {
    use funkot_core::engine::EngineEvent;
    let mut render = player.render.lock().unwrap();
    let mut starts = render
        .engine
        .poll_events()
        .into_iter()
        .filter_map(|event| match event {
            EngineEvent::TrackStarted { index, .. } => Some(index),
            _ => None,
        })
        .collect::<Vec<_>>();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !render.engine.is_finished() && std::time::Instant::now() < deadline {
        let _ = render.engine.render(&mut [0.0; 480]);
        starts.extend(
            render
                .engine
                .poll_events()
                .into_iter()
                .filter_map(|event| match event {
                    EngineEvent::TrackStarted { index, .. } => Some(index),
                    _ => None,
                }),
        );
        if render.engine.is_finished() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(
        render.engine.is_finished(),
        "finite prepared Engine must deliver exhaustion before the channel deadline"
    );
    player
        .observation
        .publish(render.engine.current_index(), render.engine.is_finished());
    starts
}

fn wait_for_live_future_claim(service: &Shared) -> (usize, Option<String>, QueueItem) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        if let Some((index, claim)) = service.lock().unwrap().future_claims().into_iter().next() {
            return (index, claim.entry.clone(), claim.item.clone());
        }
        assert!(
            std::time::Instant::now() < deadline,
            "replacement source did not publish a live future claim"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[test]
fn removing_a_local_normal_claim_during_admission_returns_only_the_next_occurrence() {
    if isolated_source_fixture("playlist_service::tests::removing_a_local_normal_claim_during_admission_returns_only_the_next_occurrence") { return; }
    let _globals = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let previous_session = crate::control()
        .session
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let _restore_session = SessionRestore(previous_session);
    let fixture = Fixture::new();
    let current_path = fixture.file("current.wav");
    let shared_path = fixture.file("same-path.wav");
    let current = QueueItem::manual(current_path);
    let a = QueueItem::manual(shared_path.clone());
    let b = QueueItem::manual(shared_path.clone());
    queue::replace_pending(&fixture.queue, vec![current, a.clone(), b.clone()]);
    let normal = HostSource::new(
        fixture.queue.clone(),
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![],
            pos: 0,
        },
    );
    let mut source = configure(&fixture.service, normal);
    let current_claim = source.next().expect("current occurrence");
    let player = playback(std::slice::from_ref(&current_claim), 4096);
    fixture
        .service
        .lock()
        .unwrap()
        .reconcile_with(Some(&player));

    let (claimed_tx, claimed_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        on_local_claim_before_admission_once(move |item| {
            claimed_tx.send(item.entry_id.clone()).unwrap();
            release_rx.recv().unwrap();
        });
        source.next()
    });
    assert_eq!(
        claimed_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap(),
        a.entry_id
    );

    let remove = fixture.request(
        "remove-local-a",
        Action::QueueRemove {
            index: 0,
            expect: a.clone(),
        },
    );
    command_with(&fixture.service, remove, Some(&player)).unwrap();
    release_tx.send(()).unwrap();
    let next_entry = match worker.join().unwrap() {
        Some(next) => {
            assert_eq!(next.1, shared_path);
            fixture.service.lock().unwrap().claims[&next.0]
                .item
                .entry_id
                .clone()
        }
        None => {
            let (_, entry, item) = wait_for_live_future_claim(&fixture.service);
            assert_eq!(entry, None);
            item.entry_id
        }
    };
    assert_eq!(next_entry, b.entry_id);
    {
        let owner = fixture.service.lock().unwrap();
        assert!(!owner
            .claims
            .values()
            .any(|claim| claim.item.entry_id == a.entry_id));
        assert_eq!(owner.current_index, Some(current_claim.0));
    }
    let saved = crate::playback_state::PlaybackStore::open(fixture.data.path())
        .snapshot()
        .unwrap();
    assert!(!saved.queue.iter().any(|item| item.entry_id == a.entry_id));
    assert!(!saved
        .session
        .in_flight
        .iter()
        .any(|item| item.entry_id == a.entry_id));
    assert_eq!(
        store::restored_pending(&saved.session.in_flight, &saved.queue),
        vec![b]
    );
}

#[test]
fn moving_a_local_normal_claim_during_admission_returns_the_new_head_in_durable_order() {
    if isolated_source_fixture("playlist_service::tests::moving_a_local_normal_claim_during_admission_returns_the_new_head_in_durable_order") { return; }
    let _globals = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let previous_session = crate::control()
        .session
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let _restore_session = SessionRestore(previous_session);
    let fixture = Fixture::new();
    let current_path = fixture.file("move-current.wav");
    let shared_path = fixture.file("move-same-path.wav");
    let current = QueueItem::manual(current_path);
    let a = QueueItem::manual(shared_path.clone());
    let b = QueueItem::manual(shared_path.clone());
    queue::replace_pending(&fixture.queue, vec![current, a.clone(), b.clone()]);
    let normal = HostSource::new(
        fixture.queue.clone(),
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![],
            pos: 0,
        },
    );
    let mut source = configure(&fixture.service, normal);
    let current_claim = source.next().expect("current occurrence");
    let player = playback(std::slice::from_ref(&current_claim), 4096);
    fixture
        .service
        .lock()
        .unwrap()
        .reconcile_with(Some(&player));

    let (claimed_tx, claimed_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        on_local_claim_before_admission_once(move |item| {
            claimed_tx.send(item.entry_id.clone()).unwrap();
            release_rx.recv().unwrap();
        });
        source.next()
    });
    assert_eq!(
        claimed_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap(),
        a.entry_id
    );

    let move_request = fixture.request(
        "move-local-a",
        Action::QueueMove {
            from: 0,
            to: 1,
            expect: a.clone(),
        },
    );
    command_with(&fixture.service, move_request, Some(&player)).unwrap();
    release_tx.send(()).unwrap();
    let next_entry = match worker.join().unwrap() {
        Some(next) => {
            assert_eq!(next.1, shared_path);
            fixture.service.lock().unwrap().claims[&next.0]
                .item
                .entry_id
                .clone()
        }
        None => {
            let (_, entry, item) = wait_for_live_future_claim(&fixture.service);
            assert_eq!(entry, None);
            item.entry_id
        }
    };
    assert_eq!(next_entry, b.entry_id);
    {
        let owner = fixture.service.lock().unwrap();
        assert_eq!(owner.current_index, Some(current_claim.0));
    }
    let saved = crate::playback_state::PlaybackStore::open(fixture.data.path())
        .snapshot()
        .unwrap();
    assert_eq!(saved.queue, vec![b.clone(), a.clone()]);
    assert_eq!(
        store::restored_pending(&saved.session.in_flight, &saved.queue),
        vec![b, a]
    );
}

#[test]
fn moving_a_local_playlist_claim_during_admission_never_returns_the_old_entry() {
    if isolated_source_fixture("playlist_service::tests::moving_a_local_playlist_claim_during_admission_never_returns_the_old_entry") { return; }
    let _globals = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let fixture = Fixture::new();
    let current_path = fixture.file("playlist-current.wav");
    let shared_path = fixture.file("playlist-same-path.wav");
    let id = fixture.install(
        "reorder",
        vec![
            Fixture::track(&current_path),
            Fixture::track(&shared_path),
            Fixture::track(&shared_path),
        ],
    );
    fixture
        .command(
            "select-playlist-reorder",
            Action::Select {
                id: Some(id.clone()),
            },
        )
        .unwrap();
    let entries = fixture
        .service
        .lock()
        .unwrap()
        .catalog
        .definition(&id)
        .unwrap()
        .entries
        .clone();
    let a_entry = entries[1].entry_id.clone();
    let b_entry = entries[2].entry_id.clone();

    let mut source = ManagedSource {
        service: fixture.service.clone(),
        epoch: 0,
    };
    let current_claim = source.next().expect("playlist current occurrence");
    let player = playback(std::slice::from_ref(&current_claim), 4096);
    fixture
        .service
        .lock()
        .unwrap()
        .reconcile_with(Some(&player));

    let (claimed_tx, claimed_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        on_local_claim_before_admission_once(move |_| {
            claimed_tx.send(()).unwrap();
            release_rx.recv().unwrap();
        });
        source.next()
    });
    claimed_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    let prepared_before = crate::control()
        .next_prepared
        .swap(true, std::sync::atomic::Ordering::Relaxed);
    let status = fixture
        .service
        .lock()
        .unwrap()
        .details(&id, false)
        .unwrap()
        .rows
        .into_iter()
        .find(|row| row.entry_id == a_entry)
        .unwrap()
        .status;
    crate::control()
        .next_prepared
        .store(prepared_before, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(
        status, "preparing",
        "admission is pending even if an older next was prepared"
    );

    let request = fixture.request(
        "move-local-playlist-a",
        Action::Move {
            id: id.clone(),
            entry_id: a_entry.clone(),
            to: 1,
            scope: "remaining".into(),
        },
    );
    command_with(&fixture.service, request, Some(&player)).unwrap();
    release_tx.send(()).unwrap();
    if let Some((index, _)) = worker.join().unwrap() {
        let old_entry = fixture.service.lock().unwrap().claims[&index].entry.clone();
        assert_eq!(
            old_entry.as_deref(),
            Some(b_entry.as_str()),
            "the old worker returned the pre-move playlist entry"
        );
        panic!("the replacement must retire the old playlist worker");
    }

    let (index, entry, _) = wait_for_live_future_claim(&fixture.service);
    assert_eq!(entry.as_deref(), Some(b_entry.as_str()));
    {
        let owner = fixture.service.lock().unwrap();
        let claim = &owner.claims[&index];
        assert_eq!(claim.source.as_deref(), Some(id.as_str()));
        assert_eq!(claim.entry.as_deref(), Some(b_entry.as_str()));
        assert!(owner.claims.iter().all(|(candidate_index, claim)| {
            !claim.live
                || claim.cancelled
                || claim.entry.as_deref() != Some(a_entry.as_str())
                || *candidate_index > index
        }));
        assert_eq!(owner.current_index, Some(current_claim.0));
    }
}

#[test]
fn moving_a_registered_normal_future_retires_its_persisted_reservation() {
    if isolated_source_fixture("playlist_service::tests::moving_a_registered_normal_future_retires_its_persisted_reservation") { return; }
    let _globals = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let previous_session = crate::control()
        .session
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let _restore_session = SessionRestore(previous_session);
    {
        let mut session = crate::control()
            .session
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *session = store::Session::new();
    }

    let fixture = Fixture::new();
    let current = QueueItem::manual(fixture.file("registered-current.wav"));
    let a = QueueItem::manual(fixture.file("registered-a.wav"));
    let b = QueueItem::manual(fixture.file("registered-b.wav"));
    queue::replace_pending(&fixture.queue, vec![current, a.clone(), b.clone()]);
    let queue_for_reserved = fixture.queue.clone();
    let session_dir = fixture.data.path().to_path_buf();
    let normal = HostSource::new(
        fixture.queue.clone(),
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![],
            pos: 0,
        },
    )
    .on_reserved(Box::new(move |item| {
        let _saving = crate::SAVE_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut session = crate::control()
            .session
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if queue::reserved_item(&queue_for_reserved)
            .is_some_and(|reserved| reserved.entry_id == item.entry_id)
        {
            session.in_flight.push(item.clone());
            store::save_session(&session_dir, &session).unwrap();
        }
    }));
    let mut source = configure(&fixture.service, normal);

    let current_claim = source.next().expect("current occurrence");
    let player = playback(std::slice::from_ref(&current_claim), 4096);
    fixture
        .service
        .lock()
        .unwrap()
        .reconcile_with(Some(&player));
    let registered_a = source.next().expect("registered future A");
    {
        let owner = fixture.service.lock().unwrap();
        assert_eq!(owner.claims[&registered_a.0].item.entry_id, a.entry_id);
        assert_eq!(owner.current_index, Some(current_claim.0));
    }
    assert_eq!(
        store::load_session(fixture.data.path()).in_flight,
        vec![a.clone()],
        "the production-style reservation callback durably records A"
    );

    let move_request = fixture.request(
        "move-registered-a",
        Action::QueueMove {
            from: 0,
            to: 1,
            expect: a.clone(),
        },
    );
    let state_file = fixture.data.path().join("playback-state.json");
    let bytes_before = fs::read(&state_file).unwrap();
    let snapshot_before = crate::playback_state::PlaybackStore::open(fixture.data.path())
        .snapshot()
        .unwrap();
    let global_session_before = crate::control()
        .session
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .in_flight
        .clone();
    let pending_before = queue::pending_snapshot(&fixture.queue);
    let reserved_before = queue::reserved_item(&fixture.queue)
        .expect("registered A remains reserved before the command");
    let (epoch_before, claims_before) = {
        let owner = fixture.service.lock().unwrap();
        (
            owner.epoch,
            owner
                .claims
                .iter()
                .map(|(index, claim)| {
                    (
                        *index,
                        claim.item.entry_id.clone(),
                        claim.live,
                        claim.cancelled,
                    )
                })
                .collect::<Vec<_>>(),
        )
    };
    let generation_before = player.render.lock().unwrap().engine.source_generation();

    crate::playback_state::set_fail_persist_stage(2);
    let failure = match command_with(&fixture.service, move_request.clone(), Some(&player)) {
        Ok(_) => panic!("injected durable-save failure accepted the queue move"),
        Err(error) => error,
    };
    assert_eq!(failure.code, "persist_failed");
    assert_eq!(fs::read(&state_file).unwrap(), bytes_before);
    assert_eq!(
        crate::playback_state::PlaybackStore::open(fixture.data.path())
            .snapshot()
            .unwrap(),
        snapshot_before
    );
    assert_eq!(
        crate::control()
            .session
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .in_flight,
        global_session_before
    );
    assert_eq!(queue::pending_snapshot(&fixture.queue), pending_before);
    assert_eq!(
        queue::reserved_item(&fixture.queue).map(|item| item.entry_id.clone()),
        Some(reserved_before.entry_id.clone())
    );
    {
        let owner = fixture.service.lock().unwrap();
        assert_eq!(owner.epoch, epoch_before);
        assert_eq!(
            owner
                .claims
                .iter()
                .map(|(index, claim)| (
                    *index,
                    claim.item.entry_id.clone(),
                    claim.live,
                    claim.cancelled,
                ))
                .collect::<Vec<_>>(),
            claims_before
        );
    }
    {
        let mut render = player.render.lock().unwrap();
        assert_eq!(render.engine.source_generation(), generation_before);
        let token = render
            .engine
            .begin_future_update()
            .expect("failed move aborts its fence");
        render.engine.abort_future_update(token);
    }

    command_with(&fixture.service, move_request, Some(&player)).unwrap();

    let saved = crate::playback_state::PlaybackStore::open(fixture.data.path())
        .snapshot()
        .unwrap();
    assert_eq!(saved.queue, vec![b.clone(), a.clone()]);
    let expected = vec![b, a];
    assert_eq!(
        expected.get(..saved.session.in_flight.len()),
        Some(saved.session.in_flight.as_slice()),
        "the old reservation must not outrank the committed queue order"
    );
    assert_eq!(
        store::restored_pending(&saved.session.in_flight, &saved.queue),
        expected
    );
    let session = crate::control()
        .session
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    assert_eq!(
        expected.get(..session.in_flight.len()),
        Some(session.in_flight.as_slice()),
        "new reservations may progress only in the committed order"
    );
    assert_eq!(
        fixture.service.lock().unwrap().current_index,
        Some(current_claim.0)
    );
}

#[test]
fn failed_source_save_aborts_real_engine_fence_and_keeps_prepared_next() {
    if isolated_source_fixture("playlist_service::tests::failed_source_save_aborts_real_engine_fence_and_keeps_prepared_next") { return; }
    let fixture = Fixture::new();
    let a = fixture.file("a.wav");
    let b = fixture.file("b.wav");
    let id = fixture.install("playing", vec![Fixture::track(&a), Fixture::track(&b)]);
    let other = fixture.install("other", vec![]);
    fixture
        .command(
            "select",
            Action::Select {
                id: Some(id.clone()),
            },
        )
        .unwrap();
    let mut source = ManagedSource {
        service: fixture.service.clone(),
        epoch: 0,
    };
    let first = source.next().unwrap();
    let second = source.next().unwrap();
    let player = playback(&[first, second], 4096);
    fixture
        .service
        .lock()
        .unwrap()
        .reconcile_with(Some(&player));
    let before = fixture.service.lock().unwrap().catalog.clone();
    fs::write(
        fixture.data.path().join("playback-state.json"),
        b"external update",
    )
    .unwrap();
    let request = fixture.request("switch", Action::Select { id: Some(other) });
    assert_eq!(
        command_with(&fixture.service, request, Some(&player))
            .err()
            .unwrap()
            .code,
        "stale"
    );
    let mut render = player.render.lock().unwrap();
    assert_eq!(render.engine.source_generation(), 0);
    assert_eq!(render.engine.next_track_path(), Some(b.as_path()));
    assert!(render.engine.render(&mut [0.0; 128]) > 0);
    let token = render
        .engine
        .begin_future_update()
        .expect("failed save resolved its fence");
    render.engine.abort_future_update(token);
    assert_eq!(fixture.service.lock().unwrap().catalog, before);
}

#[test]
fn source_switch_persist_failure_aborts_the_real_fence_without_retargeting_future() {
    if isolated_source_fixture("playlist_service::tests::source_switch_persist_failure_aborts_the_real_fence_without_retargeting_future") { return; }
    let fixture = Fixture::new();
    let a = fixture.file("a.wav");
    let b = fixture.file("b.wav");
    let playing = fixture.install("playing", vec![Fixture::track(&a), Fixture::track(&b)]);
    let other = fixture.install("other", vec![]);
    fixture
        .command("select-playing", Action::Select { id: Some(playing) })
        .unwrap();
    let mut source = ManagedSource {
        service: fixture.service.clone(),
        epoch: 0,
    };
    let first = source.next().unwrap();
    let second = source.next().unwrap();
    let player = playback(&[first.clone(), second.clone()], 4096);
    fixture
        .service
        .lock()
        .unwrap()
        .reconcile_with(Some(&player));

    let file = fixture.data.path().join("playback-state.json");
    let bytes = fs::read(&file).unwrap();
    let durable = crate::playback_state::PlaybackStore::open(fixture.data.path())
        .snapshot()
        .unwrap();
    let (queue_before, current_before, epoch_before, claims_before) = {
        let owner = fixture.service.lock().unwrap();
        (
            queue::pending_snapshot(&fixture.queue),
            owner.catalog.current.clone(),
            owner.epoch,
            owner
                .claims
                .iter()
                .map(|(index, claim)| {
                    (
                        *index,
                        claim.source.clone(),
                        claim.entry.clone(),
                        claim.live,
                        claim.cancelled,
                    )
                })
                .collect::<Vec<_>>(),
        )
    };
    let request = fixture.request(
        "switch-other",
        Action::Select {
            id: Some(other.clone()),
        },
    );

    crate::playback_state::set_fail_persist_stage(2);
    let failure = match command_with(&fixture.service, request.clone(), Some(&player)) {
        Ok(_) => panic!("injected durable-save failure accepted the source switch"),
        Err(error) => error,
    };
    assert_eq!(failure.code, "persist_failed");
    assert_eq!(fs::read(&file).unwrap(), bytes);
    assert_eq!(
        crate::playback_state::PlaybackStore::open(fixture.data.path())
            .snapshot()
            .unwrap(),
        durable
    );
    {
        let owner = fixture.service.lock().unwrap();
        assert_eq!(queue::pending_snapshot(&fixture.queue), queue_before);
        assert_eq!(owner.catalog.current, current_before);
        assert_eq!(owner.epoch, epoch_before);
        assert_eq!(
            owner
                .claims
                .iter()
                .map(|(index, claim)| (
                    *index,
                    claim.source.clone(),
                    claim.entry.clone(),
                    claim.live,
                    claim.cancelled,
                ))
                .collect::<Vec<_>>(),
            claims_before
        );
    }
    {
        let mut render = player.render.lock().unwrap();
        assert_eq!(render.engine.source_generation(), 0);
        assert_eq!(render.engine.next_track_path(), Some(b.as_path()));
        let token = render
            .engine
            .begin_future_update()
            .expect("failed save aborts its fence");
        render.engine.abort_future_update(token);
    }

    command_with(&fixture.service, request, Some(&player)).unwrap();
    let owner = fixture.service.lock().unwrap();
    assert_eq!(owner.active(), Some(other.as_str()));
    assert_eq!(owner.epoch, epoch_before + 1);
    assert!(owner.claims[&second.0].cancelled);
}

#[test]
fn interrupted_source_switch() {
    let Ok(stage) = std::env::var("FUNKOT_SOURCE_SWITCH_CRASH_STAGE") else {
        return;
    };
    let data = PathBuf::from(std::env::var_os("FUNKOT_SOURCE_SWITCH_DATA").unwrap());
    let cache = PathBuf::from(std::env::var_os("FUNKOT_SOURCE_SWITCH_CACHE").unwrap());
    let other = std::env::var("FUNKOT_SOURCE_SWITCH_TARGET").unwrap();
    let queue = queue::new_shared_queue();
    let service = Arc::new(Mutex::new(Service::new(&data, &cache, queue.clone())));
    let normal = HostSource::new(
        queue,
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![],
            pos: 0,
        },
    );
    let mut source = configure(&service, normal);
    let current = source.next().expect("recover the saved current occurrence");
    let player = playback(&[current], 4096);
    service.lock().unwrap().reconcile_with(Some(&player));
    let request = Request {
        request_id: "child-source-switch".into(),
        target: service.lock().unwrap().target(),
        action: Action::Select { id: Some(other) },
    };
    crate::playback_state::set_crash_stage(stage.parse().unwrap());
    command_with(&service, request, Some(&player)).unwrap();
    panic!("the parent must terminate this child at the requested source-switch cut");
}

#[test]
fn source_switch_crash_cuts_recover_the_durable_current_without_silent_consumption() {
    if isolated_source_fixture("playlist_service::tests::source_switch_crash_cuts_recover_the_durable_current_without_silent_consumption") { return; }
    use std::io::BufRead;
    use std::process::{Command, Stdio};

    for stage in [0, 4] {
        let fixture = Fixture::new();
        let a = fixture.file("crash-a.wav");
        let b = fixture.file("crash-b.wav");
        let playing = fixture.install("playing", vec![Fixture::track(&a), Fixture::track(&b)]);
        let other = fixture.install("other", vec![]);
        fixture
            .command(
                "select-playing",
                Action::Select {
                    id: Some(playing.clone()),
                },
            )
            .unwrap();
        let mut source = ManagedSource {
            service: fixture.service.clone(),
            epoch: 0,
        };
        let current = source.next().unwrap();
        let player = playback(std::slice::from_ref(&current), 4096);
        fixture
            .service
            .lock()
            .unwrap()
            .reconcile_with(Some(&player));
        let before = crate::playback_state::PlaybackStore::open(fixture.data.path())
            .snapshot()
            .unwrap();
        let current_occurrence = before
            .catalog
            .current
            .clone()
            .expect("saved current occurrence");

        let Fixture {
            data,
            cache,
            queue,
            service,
        } = fixture;
        drop(player);
        drop(source);
        drop(service);
        let stores = crate::playback_state::process_spawn_guard();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "playlist_service::tests::interrupted_source_switch",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("FUNKOT_SOURCE_SWITCH_CRASH_STAGE", stage.to_string())
            .env("FUNKOT_SOURCE_SWITCH_DATA", data.path())
            .env("FUNKOT_SOURCE_SWITCH_CACHE", cache.path())
            .env("FUNKOT_SOURCE_SWITCH_TARGET", &other)
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let mut output = std::io::BufReader::new(child.stdout.take().unwrap());
        let expected = format!("playback-cut:{stage}");
        loop {
            let mut line = String::new();
            assert_ne!(
                output.read_line(&mut line).unwrap(),
                0,
                "child did not reach {expected}"
            );
            if line.contains(&expected) {
                break;
            }
        }
        drop(stores);
        child.kill().unwrap();
        assert!(!child.wait().unwrap().success());

        let durable = crate::playback_state::PlaybackStore::open(data.path())
            .snapshot()
            .unwrap();
        if stage == 0 {
            assert_eq!(durable.catalog.active_id, Some(playing.clone()));
            assert_eq!(durable.catalog.current, Some(current_occurrence.clone()));
            assert_eq!(
                durable.catalog.remaining(&playing).unwrap(),
                before.catalog.remaining(&playing).unwrap()
            );
            assert_eq!(durable.queue, before.queue);
            assert_eq!(durable.session, before.session);
        } else {
            assert_eq!(durable.catalog.active_id, Some(other.clone()));
            assert_eq!(durable.catalog.current, Some(current_occurrence.clone()));
            assert_eq!(durable.queue, before.queue);
            assert_eq!(durable.session, before.session);
        }

        let recovered = Arc::new(Mutex::new(Service::new(data.path(), cache.path(), queue)));
        {
            let owner = recovered.lock().unwrap();
            assert_eq!(owner.catalog.current, None);
            assert_eq!(owner.restored, Some(current_occurrence.clone()));
            assert!(owner.receipts.is_empty());
        }
        {
            let owner = recovered.lock().unwrap();
            assert_eq!(
                owner.lookup(&current_occurrence.track_ref),
                Ok(current_occurrence.track_ref.preferred_path.clone())
            );
        }
        let normal = HostSource::new(
            queue::new_shared_queue(),
            queue::DrainPolicy::ContinueFolder {
                tracks: vec![],
                pos: 0,
            },
        );
        let mut restored = configure(&recovered, normal);
        let restored_claim = restored
            .next()
            .unwrap_or_else(|| panic!("saved current did not recover at crash stage {stage}"));
        {
            let owner = recovered.lock().unwrap();
            let claim = &owner.claims[&restored_claim.0];
            assert!(claim.restoring);
            assert_eq!(claim.source, current_occurrence.playlist_id);
            assert_eq!(claim.run, current_occurrence.run_id);
            assert_eq!(claim.entry, current_occurrence.entry_id);
            assert_eq!(owner.catalog.current, Some(current_occurrence.clone()));
        }
        let restored_player = playback(&[restored_claim], 4096);
        recovered
            .lock()
            .unwrap()
            .reconcile_with(Some(&restored_player));
        let owner = recovered.lock().unwrap();
        assert_eq!(owner.catalog.current, Some(current_occurrence.clone()));
        let playlist = current_occurrence
            .playlist_id
            .as_ref()
            .expect("playlist current");
        let entry = current_occurrence
            .entry_id
            .as_ref()
            .expect("playlist entry");
        assert!(owner
            .catalog
            .run(playlist)
            .unwrap()
            .consumed
            .contains(entry));
    }
}

#[test]
fn real_source_switch_cancels_all_future_claims_and_retains_normal_order() {
    if isolated_source_fixture("playlist_service::tests::real_source_switch_cancels_all_future_claims_and_retains_normal_order") { return; }
    let fixture = Fixture::new();
    let paths: Vec<_> = ["a.wav", "b.wav", "c.wav"]
        .iter()
        .map(|n| fixture.file(n))
        .collect();
    let items = vec![
        QueueItem::manual(paths[0].clone()),
        QueueItem::automatic(paths[1].clone()),
        QueueItem::manual(paths[2].clone()),
    ];
    queue::replace_pending(&fixture.queue, items.clone());
    let normal = HostSource::new(
        fixture.queue.clone(),
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![],
            pos: 0,
        },
    );
    let mut source = configure(&fixture.service, normal);
    let first = source.next().unwrap();
    let second = source.next().unwrap();
    let player = playback(&[first.clone(), second.clone()], 4096);
    fixture
        .service
        .lock()
        .unwrap()
        .reconcile_with(Some(&player));
    let id = fixture.install("empty playlist", vec![]);
    let request = fixture.request("switch", Action::Select { id: Some(id) });
    command_with(&fixture.service, request, Some(&player)).unwrap();
    let snapshot = player.observation.read().unwrap();
    {
        let render = player.render.lock().unwrap();
        assert_eq!(snapshot.current, render.engine.current_index());
        assert_eq!(snapshot.finished, render.engine.is_finished());
    }
    {
        let owner = fixture.service.lock().unwrap();
        assert!(owner.claims[&second.0].cancelled);
        assert_eq!(
            owner.normal_source.as_ref().unwrap().lock().unwrap().epoch,
            owner.epoch,
            "command source replacement publishes the normal queue generation"
        );
        assert_eq!(owner.normal_items(), items[1..].to_vec());
    }
    assert!(
        source.next().is_none(),
        "detached source cannot consume the new owner"
    );
    let mut render = player.render.lock().unwrap();
    assert_eq!(render.engine.current_index(), Some(first.0));
    assert_eq!(render.engine.next_track_path(), None);
    assert!(
        render.engine.render(&mut [0.0; 128]) > 0,
        "current audio remains audible"
    );
    drop(render);
    let request = fixture.request("return", Action::Select { id: None });
    command_with(&fixture.service, request, Some(&player)).unwrap();
    let owner = fixture.service.lock().unwrap();
    assert_eq!(owner.active(), None);
    assert_eq!(owner.normal_items(), items[1..].to_vec());
}

#[test]
fn deleting_the_source_playlist_returns_to_the_normal_queue_in_one_command() {
    if isolated_source_fixture("playlist_service::tests::deleting_the_source_playlist_returns_to_the_normal_queue_in_one_command") { return; }
    let fixture = Fixture::new();
    let paths: Vec<_> = ["a.wav", "b.wav", "c.wav"]
        .iter()
        .map(|n| fixture.file(n))
        .collect();
    let items = vec![
        QueueItem::manual(paths[0].clone()),
        QueueItem::automatic(paths[1].clone()),
        QueueItem::manual(paths[2].clone()),
    ];
    queue::replace_pending(&fixture.queue, items.clone());
    let normal = HostSource::new(
        fixture.queue.clone(),
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![],
            pos: 0,
        },
    );
    let mut source = configure(&fixture.service, normal);
    let first = source.next().unwrap();
    let second = source.next().unwrap();
    let player = playback(&[first.clone(), second.clone()], 4096);
    fixture
        .service
        .lock()
        .unwrap()
        .reconcile_with(Some(&player));
    let id = fixture.install("Night set", vec![Fixture::track(&paths[2])]);
    command_with(
        &fixture.service,
        fixture.request(
            "switch",
            Action::Select {
                id: Some(id.clone()),
            },
        ),
        Some(&player),
    )
    .unwrap();
    let delete = fixture.request(
        "delete",
        Action::Delete {
            id: id.clone(),
            confirm_name: "Night set".into(),
        },
    );
    command_with(&fixture.service, delete, Some(&player)).unwrap();
    {
        let owner = fixture.service.lock().unwrap();
        assert_eq!(owner.active(), None);
        assert!(owner.catalog.definition(&id).is_err());
        assert!(owner.catalog.run(&id).is_err());
        assert_eq!(owner.normal_items(), items[1..].to_vec());
    }
    let saved = fs::read_to_string(fixture.data.path().join("playback-state.json")).unwrap();
    assert!(!saved.contains("Night set"), "deletion is saved");
    let mut render = player.render.lock().unwrap();
    assert_eq!(render.engine.current_index(), Some(first.0));
    assert!(
        render.engine.render(&mut [0.0; 128]) > 0,
        "current audio remains audible"
    );
}

#[test]
fn source_fences_reject_an_engine_current_the_service_has_not_observed() {
    if isolated_source_fixture("playlist_service::tests::source_fences_reject_an_engine_current_the_service_has_not_observed") { return; }
    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous = crate::ALLOW_NON_FUNKOT.swap(true, std::sync::atomic::Ordering::Relaxed);
    for admission in [false, true] {
        let fixture = Fixture::new();
        let items: Vec<_> = ["a.wav", "b.wav", "c.wav"]
            .iter()
            .map(|n| QueueItem::manual(fixture.file(n)))
            .collect();
        queue::replace_pending(&fixture.queue, items.clone());
        let normal = HostSource::new(
            fixture.queue.clone(),
            queue::DrainPolicy::ContinueFolder {
                tracks: vec![],
                pos: 0,
            },
        );
        let mut source = configure(&fixture.service, normal);
        let first = source.next().unwrap();
        let second = source.next().unwrap();
        let player = playback(&[first.clone(), second.clone()], 4096);
        fixture
            .service
            .lock()
            .unwrap()
            .reconcile_with(Some(&player));
        let playlist = fixture.install("other", vec![]);
        {
            let mut render = player.render.lock().unwrap();
            render
                .engine
                .request_nav(funkot_core::engine::NavAction::JumpToNextIntro);
            render.engine.render(&mut [0.0; 128]);
            assert_eq!(render.engine.current_index(), Some(second.0));
        }
        let catalog = fixture.service.lock().unwrap().catalog.clone();
        let refused = if admission {
            reconfigure_admission(&fixture.service, false, Some(&player), |_| Ok(()))
                .err()
                .map(|e| e.code)
        } else {
            let request = fixture.request("switch", Action::Select { id: Some(playlist) });
            command_with(&fixture.service, request, Some(&player))
                .err()
                .map(|e| e.code)
        };
        assert_eq!(refused.as_deref(), Some("stale"));
        assert!(crate::ALLOW_NON_FUNKOT.load(std::sync::atomic::Ordering::Relaxed));
        {
            let owner = fixture.service.lock().unwrap();
            assert_eq!(owner.catalog, catalog);
            assert_eq!(owner.epoch, 0);
            assert_eq!(owner.current_index, Some(first.0));
            assert!(
                !owner.claims[&second.0].cancelled,
                "the audible occurrence keeps its claim"
            );
            assert_eq!(owner.normal_items(), items[1..].to_vec());
        }
        let mut render = player.render.lock().unwrap();
        assert_eq!(render.engine.source_generation(), 0);
        assert_eq!(render.engine.current_index(), Some(second.0));
        let token = render
            .engine
            .begin_future_update()
            .expect("stale refusal resolved its fence");
        render.engine.abort_future_update(token);
    }
    crate::ALLOW_NON_FUNKOT.store(previous, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn failed_removal_of_a_prepared_item_keeps_the_whole_future_until_a_save_succeeds() {
    if isolated_source_fixture("playlist_service::tests::failed_removal_of_a_prepared_item_keeps_the_whole_future_until_a_save_succeeds") { return; }
    let fixture = Fixture::new();
    let items: Vec<_> = ["a.wav", "b.wav", "c.wav"]
        .iter()
        .map(|n| QueueItem::manual(fixture.file(n)))
        .collect();
    queue::replace_pending(&fixture.queue, items.clone());
    let normal = HostSource::new(
        fixture.queue.clone(),
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![],
            pos: 0,
        },
    );
    let mut source = configure(&fixture.service, normal);
    let first = source.next().unwrap();
    let second = source.next().unwrap();
    let player = playback(&[first.clone(), second.clone()], 4096);
    fixture
        .service
        .lock()
        .unwrap()
        .reconcile_with(Some(&player));
    let remove = |request_id: &str| {
        command_with(
            &fixture.service,
            fixture.request(
                request_id,
                Action::QueueRemove {
                    index: 0,
                    expect: items[1].clone(),
                },
            ),
            Some(&player),
        )
    };
    let file = fixture.data.path().join("playback-state.json");
    let saved = fs::read(&file).unwrap();
    fs::write(&file, b"external update").unwrap();
    assert_eq!(remove("failed").err().unwrap().code, "stale");
    {
        let owner = fixture.service.lock().unwrap();
        assert_eq!(owner.epoch, 0);
        assert!(owner.claims[&second.0].live && !owner.claims[&second.0].cancelled);
        assert_eq!(owner.normal_items(), items[1..].to_vec());
        assert_eq!(
            owner.normal_source.as_ref().unwrap().lock().unwrap().epoch,
            0
        );
    }
    {
        let mut render = player.render.lock().unwrap();
        assert_eq!(render.engine.source_generation(), 0);
        assert_eq!(render.engine.next_track_path(), Some(second.1.as_path()));
        let token = render
            .engine
            .begin_future_update()
            .expect("failed save resolved its fence");
        render.engine.abort_future_update(token);
    }
    fs::write(&file, saved).unwrap();
    remove("saved").unwrap();
    {
        let owner = fixture.service.lock().unwrap();
        assert!(owner.claims[&second.0].cancelled);
        assert_eq!(owner.normal_items(), items[2..].to_vec());
    }
    assert!(
        source.next().is_none(),
        "the retired source cannot reserve another occurrence"
    );
    let render = player.render.lock().unwrap();
    assert_eq!(render.engine.source_generation(), 1);
    assert_ne!(
        render.engine.next_track_path(),
        Some(second.1.as_path()),
        "a removed prepared item must not play"
    );
}

#[test]
fn removing_unprepared_row_during_transition_does_not_require_a_source_fence() {
    if isolated_source_fixture("playlist_service::tests::removing_unprepared_row_during_transition_does_not_require_a_source_fence") { return; }
    let fixture = Fixture::new();
    let paths: Vec<_> = ["a.wav", "b.wav", "c.wav"]
        .iter()
        .map(|n| fixture.file(n))
        .collect();
    let id = fixture.install("set", paths.iter().map(|p| Fixture::track(p)).collect());
    fixture
        .command(
            "select",
            Action::Select {
                id: Some(id.clone()),
            },
        )
        .unwrap();
    let mut source = ManagedSource {
        service: fixture.service.clone(),
        epoch: 0,
    };
    let first = source.next().unwrap();
    let second = source.next().unwrap();
    let player = playback(&[first, second], 4096);
    {
        let mut render = player.render.lock().unwrap();
        render
            .engine
            .request_nav(funkot_core::engine::NavAction::TransitionToNext);
        render.engine.render(&mut [0.0; 128]);
        assert!(render.engine.transition_frames_into().is_some());
    }
    publish_observation(&player);
    fixture
        .service
        .lock()
        .unwrap()
        .reconcile_with(Some(&player));
    let last = fixture
        .service
        .lock()
        .unwrap()
        .catalog
        .definition(&id)
        .unwrap()
        .entries[2]
        .entry_id
        .clone();
    let request = fixture.request(
        "remove",
        Action::Remove {
            id: id.clone(),
            entry_id: last,
        },
    );
    command_with(&fixture.service, request, Some(&player)).unwrap();
    assert_eq!(
        fixture
            .service
            .lock()
            .unwrap()
            .catalog
            .definition(&id)
            .unwrap()
            .entries
            .len(),
        2
    );
    assert_eq!(player.render.lock().unwrap().engine.source_generation(), 0);
}

#[test]
fn paused_transition_rejects_source_switch_with_actionable_reason() {
    if isolated_source_fixture(
        "playlist_service::tests::paused_transition_rejects_source_switch_with_actionable_reason",
    ) {
        return;
    }
    let fixture = Fixture::new();
    let a = fixture.file("a.wav");
    let b = fixture.file("b.wav");
    let id = fixture.install("playing", vec![Fixture::track(&a), Fixture::track(&b)]);
    let other = fixture.install("other", vec![]);
    fixture
        .command(
            "select",
            Action::Select {
                id: Some(id.clone()),
            },
        )
        .unwrap();
    let mut source = ManagedSource {
        service: fixture.service.clone(),
        epoch: 0,
    };
    let first = source.next().unwrap();
    let second = source.next().unwrap();
    let player = playback(&[first, second], 4096);
    {
        let mut render = player.render.lock().unwrap();
        render
            .engine
            .request_nav(funkot_core::engine::NavAction::TransitionToNext);
        render.engine.render(&mut [0.0; 128]);
        assert!(render.engine.transition_frames_into().is_some());
    }
    publish_observation(&player);
    fixture
        .service
        .lock()
        .unwrap()
        .reconcile_with(Some(&player));
    player.paused.store(true, Ordering::Relaxed);
    let before = fixture.service.lock().unwrap().catalog.clone();
    let request = fixture.request("switch-while-paused", Action::Select { id: Some(other) });
    assert_eq!(
        command_with(&fixture.service, request, Some(&player))
            .err()
            .unwrap()
            .code,
        "transition_paused"
    );
    assert_eq!(fixture.service.lock().unwrap().catalog, before);
    assert!(player
        .render
        .lock()
        .unwrap()
        .engine
        .transition_frames_into()
        .is_some());
}

#[test]
fn append_after_terminal_service_restart_clears_ended_without_starting_playback() {
    if isolated_source_fixture("playlist_service::tests::append_after_terminal_service_restart_clears_ended_without_starting_playback") { return; }
    let fixture = Fixture::new();
    let a = fixture.file("a.wav");
    let b = fixture.file("b.wav");
    let normal = vec![QueueItem::manual(fixture.file("normal.wav"))];
    queue::replace_pending(&fixture.queue, normal.clone());
    let id = fixture.install("set", vec![Fixture::track(&a)]);
    fixture
        .command(
            "select",
            Action::Select {
                id: Some(id.clone()),
            },
        )
        .unwrap();
    let mut source = ManagedSource {
        service: fixture.service.clone(),
        epoch: 0,
    };
    let (index, _) = source.next().unwrap();
    assert!(source.next().is_none());
    {
        let mut owner = fixture.service.lock().unwrap();
        owner.started(index);
        owner.reconcile_snapshot(crate::engine_observation::EngineSnapshot {
            current: None,
            finished: true,
        });
        assert!(owner.details(&id, false).unwrap().ended);
    }
    let Fixture {
        data,
        cache,
        queue,
        service,
    } = fixture;
    drop(source);
    drop(service);
    let service = Arc::new(Mutex::new(Service::new(
        data.path(),
        cache.path(),
        queue.clone(),
    )));
    let fixture = Fixture {
        data,
        cache,
        queue,
        service,
    };
    let before = {
        let owner = fixture.service.lock().unwrap();
        assert!(owner.details(&id, false).unwrap().ended);
        assert!(!owner.exhausted);
        owner.catalog.clone()
    };
    fixture
        .command(
            "empty",
            Action::Append {
                tracks: vec![],
                mode: "many".into(),
            },
        )
        .unwrap();
    assert!(
        fixture
            .service
            .lock()
            .unwrap()
            .details(&id, false)
            .unwrap()
            .ended
    );
    let action = Action::Append {
        tracks: vec![a, b]
            .into_iter()
            .map(|path| TrackTarget {
                path: path.to_string_lossy().into(),
                expected_hash: None,
            })
            .collect(),
        mode: "many".into(),
    };
    let file = fixture.data.path().join("playback-state.json");
    let saved = fs::read(&file).unwrap();
    fs::write(&file, b"external update").unwrap();
    assert_eq!(
        fixture
            .command("failed-append", action.clone())
            .err()
            .unwrap()
            .code,
        "stale"
    );
    assert!(
        fixture
            .service
            .lock()
            .unwrap()
            .details(&id, false)
            .unwrap()
            .ended
    );
    assert_eq!(fs::read(&file).unwrap(), b"external update");
    fs::write(&file, saved).unwrap();
    assert_eq!(fixture.command("append", action).unwrap().added, 2);
    let after = {
        let owner = fixture.service.lock().unwrap();
        let details = owner.details(&id, false).unwrap();
        assert!(!details.ended);
        assert_eq!(details.total, 3);
        assert_eq!(details.rows.len(), 2);
        assert!(details.rows.iter().all(|row| row.status == "pending"));
        assert_eq!(owner.catalog.runs, before.runs);
        assert_eq!(
            &owner.catalog.definition(&id).unwrap().entries[..1],
            &before.definition(&id).unwrap().entries
        );
        assert_eq!(owner.catalog.normal, before.normal);
        assert_eq!(queue::pending_snapshot(&fixture.queue), normal);
        assert!(
            owner.catalog.current.is_none()
                && owner.restored.is_none()
                && owner.current_index.is_none()
        );
        assert!(owner.claims.is_empty() && owner.normal_source.is_none());
        owner.catalog.clone()
    };
    let Fixture {
        data,
        cache,
        queue,
        service,
    } = fixture;
    drop(service);
    let reopened = Service::new(data.path(), cache.path(), queue);
    assert_eq!(reopened.catalog, after);
    assert!(!reopened.details(&id, false).unwrap().ended);
    assert!(reopened.restored.is_none() && reopened.current_index.is_none());
}

fn append_to_playlist(fixture: &Fixture, player: &crate::Playback, request_id: &str, path: &Path) {
    let request = fixture.request(
        request_id,
        Action::Append {
            tracks: vec![TrackTarget {
                path: path.to_string_lossy().into(),
                expected_hash: None,
            }],
            mode: "single".into(),
        },
    );
    assert_eq!(
        command_with(&fixture.service, request, Some(player))
            .unwrap()
            .added,
        1
    );
}

fn play_to_end(fixture: &Fixture, player: &crate::Playback) -> Vec<PathBuf> {
    use funkot_core::engine::EngineEvent;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut starts = Vec::new();
    loop {
        let mut render = player.render.lock().unwrap();
        let rendered = render.engine.render(&mut [0.0; 4096]);
        for event in render.engine.poll_events() {
            match event {
                EngineEvent::TrackStarted { index, .. } => starts.push(index),
                EngineEvent::TrackFailed { path, message, .. } => {
                    panic!("{}: {message}", path.display())
                }
                _ => {}
            }
        }
        if render.engine.is_finished() {
            break;
        }
        drop(render);
        assert!(
            std::time::Instant::now() < deadline,
            "playlist never reached its end"
        );
        if rendered == 0 {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    publish_observation(player);
    let mut owner = fixture.service.lock().unwrap();
    for index in &starts {
        owner.started(*index);
    }
    owner.reconcile_with(Some(player));
    starts
        .iter()
        .map(|index| owner.claims[index].item.path.clone())
        .collect()
}

/// The engine receives prepared tracks while rendering, so this keeps the current track playing.
fn play_until_next_is_prepared(player: &crate::Playback, path: &Path) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let mut render = player.render.lock().unwrap();
        assert!(
            render.engine.render(&mut [0.0; 32]) > 0,
            "the current track ended before the append was prepared"
        );
        if render.engine.next_track_path() == Some(path) {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "appended track was never prepared: {} {:?}",
            path.display(),
            render.engine.poll_events()
        );
        drop(render);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[test]
fn exhausted_playlist_plays_a_tail_append_and_replays_only_after_explicit_resume() {
    if isolated_source_fixture("playlist_service::tests::exhausted_playlist_plays_a_tail_append_and_replays_only_after_explicit_resume") { return; }
    let fixture = Fixture::new();
    let a = fixture.file("a.wav");
    let b = fixture.beat_wav("b.wav", 31);
    let c = fixture.beat_wav("c.wav", 32);
    let id = fixture.install("set", vec![Fixture::track(&a)]);
    fixture
        .command(
            "select",
            Action::Select {
                id: Some(id.clone()),
            },
        )
        .unwrap();
    let mut source = ManagedSource {
        service: fixture.service.clone(),
        epoch: 0,
    };
    let first = source.next().unwrap();
    assert!(source.next().is_none());
    let player = playback(&[first], 48_000 * 4);
    fixture
        .service
        .lock()
        .unwrap()
        .reconcile_with(Some(&player));

    append_to_playlist(&fixture, &player, "append-while-last-plays", &b);
    play_until_next_is_prepared(&player, &b);
    assert_eq!(play_to_end(&fixture, &player), vec![a, b]);
    assert!(
        fixture
            .service
            .lock()
            .unwrap()
            .details(&id, false)
            .unwrap()
            .ended
    );

    append_to_playlist(&fixture, &player, "append-after-end", &c);
    {
        let owner = fixture.service.lock().unwrap();
        let details = owner.details(&id, false).unwrap();
        assert!(!details.ended);
        assert_eq!((details.total, details.rows.len()), (3, 1));
    }
    assert_eq!(
        player.render.lock().unwrap().engine.render(&mut [0.0; 128]),
        0,
        "appending alone stays silent"
    );

    player.resume_finished_engine();
    assert_eq!(play_to_end(&fixture, &player), vec![c]);
    let owner = fixture.service.lock().unwrap();
    assert!(owner.details(&id, false).unwrap().ended);
    assert_eq!(owner.catalog.definition(&id).unwrap().entries.len(), 3);
    assert!(owner.catalog.run(&id).unwrap().failures.is_empty());
}

#[test]
fn ended_restart_is_saved_without_resuming_engine_or_destroying_definition() {
    if isolated_source_fixture("playlist_service::tests::ended_restart_is_saved_without_resuming_engine_or_destroying_definition") { return; }
    let fixture = Fixture::new();
    let a = fixture.file("a.wav");
    let id = fixture.install("set", vec![Fixture::track(&a)]);
    fixture
        .command(
            "select",
            Action::Select {
                id: Some(id.clone()),
            },
        )
        .unwrap();
    let mut source = ManagedSource {
        service: fixture.service.clone(),
        epoch: 0,
    };
    let first = source.next().unwrap();
    assert!(source.next().is_none());
    let player = playback(&[first], 256);
    fixture
        .service
        .lock()
        .unwrap()
        .reconcile_with(Some(&player));
    {
        let mut render = player.render.lock().unwrap();
        while render.engine.render(&mut [0.0; 128]) != 0 {}
    }
    publish_observation(&player);
    fixture
        .service
        .lock()
        .unwrap()
        .reconcile_with(Some(&player));
    let request = fixture.request("restart", Action::Restart { id: id.clone() });
    command_with(&fixture.service, request, Some(&player)).unwrap();
    let mut render = player.render.lock().unwrap();
    assert!(render.engine.is_finished());
    assert!(player.observation.read().unwrap().finished);
    let current = player.observation.read().unwrap().current;
    assert_eq!(render.engine.render(&mut [0.0; 128]), 0);
    drop(render);
    player.resume_finished_engine();
    let resumed = crate::engine_observation::EngineSnapshot {
        current,
        finished: false,
    };
    assert_eq!(player.observation.read(), Some(resumed));
    player.resume_finished_engine();
    assert_eq!(player.observation.read(), Some(resumed));
    assert!(!player.render.lock().unwrap().engine.is_finished());
    let owner = fixture.service.lock().unwrap();
    assert_eq!(owner.catalog.definition(&id).unwrap().entries.len(), 1);
    assert_eq!(owner.catalog.remaining(&id).unwrap().len(), 1);
}

#[test]
fn restart_replays_normal_current_before_selected_playlist_without_queue_duplication() {
    if isolated_source_fixture("playlist_service::tests::restart_replays_normal_current_before_selected_playlist_without_queue_duplication") { return; }
    let fixture = Fixture::new();
    let normal = fixture.file("normal.wav");
    let playlist = fixture.file("playlist.wav");
    let id = fixture.install("set", vec![Fixture::track(&playlist)]);
    {
        let mut owner = fixture.service.lock().unwrap();
        owner.catalog.select(Some(id.clone())).unwrap();
        owner.catalog.current = Some(CurrentOccurrence {
            playlist_id: None,
            run_id: 0,
            entry_id: None,
            track_ref: TrackRef {
                content_hash: String::new(),
                preferred_path: normal.clone(),
                title: String::new(),
                artist: String::new(),
            },
            origin: PlaybackOrigin::Normal,
            queue_origin: Some(QueueOrigin::Automatic),
            queue_item: Some(QueueItem::automatic(normal.clone())),
        });
        owner.catalog.normal = Some(NormalResume {
            items: vec![],
            folder_pos: Some(7),
        });
        owner.disk.persist(&owner.catalog).unwrap();
    }
    let Fixture {
        data,
        cache,
        queue,
        service,
    } = fixture;
    drop(service);
    let service = Arc::new(Mutex::new(Service::new(
        data.path(),
        cache.path(),
        queue.clone(),
    )));
    let target = service.lock().unwrap().target();
    command_with(
        &service,
        Request {
            request_id: "rename-before-play".into(),
            target,
            action: Action::Rename {
                id: id.clone(),
                name: "renamed".into(),
            },
        },
        None,
    )
    .unwrap();
    drop(service);
    let service = Arc::new(Mutex::new(Service::new(data.path(), cache.path(), queue)));
    let mut source = ManagedSource {
        service: service.clone(),
        epoch: 0,
    };
    let (index, first) = source.next().unwrap();
    assert_eq!(first, normal);
    {
        let owner = service.lock().unwrap();
        assert!(
            owner.catalog.normal.as_ref().unwrap().items.is_empty(),
            "restoring current must not also be saved in the normal queue"
        );
        assert_eq!(
            owner
                .catalog
                .current
                .as_ref()
                .unwrap()
                .track_ref
                .preferred_path,
            normal
        );
    }
    service.lock().unwrap().started(index);
    assert_eq!(source.next().unwrap().1, playlist);
    let owner = service.lock().unwrap();
    assert!(owner.normal_items().is_empty());
    assert_eq!(owner.catalog.normal.as_ref().unwrap().folder_pos, Some(7));
}

#[test]
fn undoing_current_membership_restores_its_restart_identity_without_requeueing() {
    if isolated_source_fixture("playlist_service::tests::undoing_current_membership_restores_its_restart_identity_without_requeueing") { return; }
    let fixture = Fixture::new();
    let path = fixture.file("current.wav");
    let id = fixture.install("set", vec![Fixture::track(&path)]);
    fixture
        .command(
            "select",
            Action::Select {
                id: Some(id.clone()),
            },
        )
        .unwrap();
    let mut source = ManagedSource {
        service: fixture.service.clone(),
        epoch: 0,
    };
    let (index, _) = source.next().unwrap();
    fixture.service.lock().unwrap().started(index);
    let entry_id = fixture.service.lock().unwrap().claims[&index]
        .entry
        .clone()
        .unwrap();
    let removed = fixture
        .command(
            "remove",
            Action::Remove {
                id: id.clone(),
                entry_id: entry_id.clone(),
            },
        )
        .unwrap();
    assert!(fixture.service.lock().unwrap().catalog.current.is_none());
    fixture
        .command(
            "undo",
            Action::UndoRemove {
                undo_id: removed.undo_id.unwrap(),
            },
        )
        .unwrap();
    let owner = fixture.service.lock().unwrap();
    assert_eq!(
        owner.catalog.current.as_ref().unwrap().entry_id,
        Some(entry_id)
    );
    assert!(owner.catalog.remaining(&id).unwrap().is_empty());
}

#[test]
fn reconcile_does_not_contend_with_held_render_mutex() {
    if isolated_source_fixture(
        "playlist_service::tests::reconcile_does_not_contend_with_held_render_mutex",
    ) {
        return;
    }
    use std::sync::mpsc;
    use std::sync::{Arc, Barrier};
    use std::time::Duration;

    let fixture = Fixture::new();
    let path = fixture.file("held-render.wav");
    let id = fixture.install("set", vec![Fixture::track(&path)]);
    fixture
        .command("select", Action::Select { id: Some(id) })
        .unwrap();
    let mut source = ManagedSource {
        service: fixture.service.clone(),
        epoch: 0,
    };
    let first = source.next().unwrap();
    let player = Arc::new(playback(&[first], 256));
    let held = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let holder = Arc::clone(&player);
    let held_for_thread = Arc::clone(&held);
    let release_for_thread = Arc::clone(&release);
    let holder_thread = std::thread::spawn(move || {
        let _render = holder.render.lock().unwrap();
        held_for_thread.wait();
        release_for_thread.wait();
    });
    held.wait();
    let (done_tx, done_rx) = mpsc::channel();
    let service = fixture.service.clone();
    let observer = Arc::clone(&player);
    let observer_thread = std::thread::spawn(move || {
        service.lock().unwrap().reconcile_with(Some(&observer));
        done_tx.send(()).unwrap();
    });
    let completed_while_held = done_rx.recv_timeout(Duration::from_secs(2)).is_ok();
    release.wait();
    holder_thread.join().unwrap();
    observer_thread.join().unwrap();
    assert!(completed_while_held, "observer must not wait for render");
    let mut render = player.render.lock().unwrap();
    assert!(
        render.engine.render(&mut [0.0; 128]) > 0,
        "observer did not consume the callback render opportunity"
    );
}

#[test]
fn waking_finite_tail_keeps_a_current_restore_that_has_not_started_yet() {
    if isolated_source_fixture("playlist_service::tests::waking_finite_tail_keeps_a_current_restore_that_has_not_started_yet") { return; }
    let fixture = Fixture::new();
    let path = fixture.file("restore.wav");
    let id = fixture.install("set", vec![]);
    {
        let mut owner = fixture.service.lock().unwrap();
        owner.catalog.select(Some(id)).unwrap();
        let current = CurrentOccurrence {
            playlist_id: None,
            run_id: 0,
            entry_id: None,
            track_ref: Fixture::track(&path),
            origin: PlaybackOrigin::Normal,
            queue_origin: Some(QueueOrigin::Automatic),
            queue_item: Some(QueueItem::automatic(path.clone())),
        };
        owner.catalog.current = Some(current.clone());
        owner.restored = Some(current);
        owner.disk.persist(&owner.catalog).unwrap();
    }
    let mut source = ManagedSource {
        service: fixture.service.clone(),
        epoch: 0,
    };
    let (old, _) = source.next().unwrap();
    assert!(source.next().is_none());
    let engine =
        funkot_core::engine::Engine::from_prepared(funkot_core::EngineOptions::default(), vec![])
            .unwrap();
    let observation = Arc::new(crate::engine_observation::EngineObservation::new(
        engine.current_index(),
        engine.is_finished(),
    ));
    let player = crate::Playback {
        paused: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        nav_tx: engine.nav_sender(),
        observation,
        event_tx: std::sync::mpsc::sync_channel(64).0,
        sample_rate: 48_000,
        render: Arc::new(Mutex::new(crate::RenderState {
            engine,
            audition: None,
            stall: crate::StallWatch::new(48_000),
            was_in_transition: false,
            overflow: Default::default(),
            #[cfg(debug_assertions)]
            ready_after: None,
        })),
    };
    let request = fixture.request(
        "append",
        Action::Append {
            tracks: vec![TrackTarget {
                path: path.to_string_lossy().into(),
                expected_hash: None,
            }],
            mode: "single".into(),
        },
    );
    command_with(&fixture.service, request, Some(&player)).unwrap();
    let owner = fixture.service.lock().unwrap();
    assert!(owner.claims[&old].cancelled);
    assert!(
        owner
            .restored
            .as_ref()
            .is_some_and(|c| c.track_ref.preferred_path == path)
            || owner
                .claims
                .values()
                .any(|c| c.restoring && !c.cancelled && c.item.path == path)
    );
    assert!(owner.normal_items().is_empty());
}

#[test]
fn final_source_skips_cached_non_funkot_before_returning_playlist_candidate() {
    if isolated_source_fixture("playlist_service::tests::final_source_skips_cached_non_funkot_before_returning_playlist_candidate") { return; }
    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous = crate::ALLOW_NON_FUNKOT.swap(false, std::sync::atomic::Ordering::Relaxed);
    let fixture = Fixture::new();
    let rejected = fixture.file("non-funkot.wav");
    fixture.store_analysis(&rejected, false);
    let accepted = fixture.file("funkot.wav");
    assert_eq!(
        crate::admit_playback_path(
            &rejected,
            fixture.cache.path(),
            fixture.data.path(),
            false,
            &mut None
        ),
        crate::PlaybackAdmission::Rejected
    );
    assert_eq!(
        crate::admit_playback_path(
            &accepted,
            fixture.cache.path(),
            fixture.data.path(),
            false,
            &mut None
        ),
        crate::PlaybackAdmission::Accepted
    );
    let id = fixture.install(
        "gate",
        vec![Fixture::track(&rejected), Fixture::track(&accepted)],
    );
    fixture
        .command(
            "select-gate",
            Action::Select {
                id: Some(id.clone()),
            },
        )
        .unwrap();
    let mut source = ManagedSource {
        service: fixture.service.clone(),
        epoch: 0,
    };
    let (_, path) = source
        .next()
        .expect("the Funkot candidate should reach core");
    assert_eq!(path, accepted);
    {
        let owner = fixture.service.lock().unwrap();
        let details = owner.details(&id, true).unwrap();
        assert!(owner.catalog.run(&id).unwrap().failures.is_empty());
        assert_eq!(details.rows[0].status, "unplayable");
        assert_eq!(details.rows[0].reason.as_deref(), Some("non_funkot"));
        assert_eq!(owner.claims.len(), 1);
    }
    reconfigure_admission(&fixture.service, true, None, |_| Ok(())).unwrap();
    assert_eq!(source.next().map(|(_, path)| path), Some(rejected));
    crate::ALLOW_NON_FUNKOT.store(previous, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn folder_preparation_allows_queue_edits_and_does_not_play_a_deleted_reservation() {
    if isolated_source_fixture("playlist_service::tests::folder_preparation_allows_queue_edits_and_does_not_play_a_deleted_reservation") { return; }
    let fixture = Fixture::new();
    let first = fixture.file("first.wav");
    let second = fixture.file("second.wav");
    let (reserved_tx, reserved_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let first_for_hook = first.clone();
    let normal = HostSource::new(
        fixture.queue.clone(),
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![first.clone(), second.clone()],
            pos: 0,
        },
    )
    .on_reserved(Box::new(move |item| {
        if item.path == first_for_hook {
            reserved_tx.send(()).unwrap();
            release_rx.recv().unwrap();
        }
    }));
    let mut source = configure(&fixture.service, normal);
    let worker = std::thread::spawn(move || source.next());
    reserved_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    let service_was_available = fixture.service.try_lock().is_ok();
    let reserved = queue::reserved_item(&fixture.queue).unwrap();
    queue::edit_displayed(
        &fixture.queue,
        queue::QueueEdit::Remove { index: 0 },
        &reserved,
        || Some(first.clone()),
    )
    .unwrap();
    release_tx.send(()).unwrap();
    assert_eq!(
        worker.join().unwrap().map(|(_, path)| path),
        Some(second.clone())
    );
    assert!(
        service_was_available,
        "slow folder preparation must not hold the service mutex"
    );
    let pending = queue::pending_snapshot(&fixture.queue);
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].path, second);
}

#[test]
fn deleting_a_reserved_automatic_item_retires_its_restart_claim() {
    if isolated_source_fixture(
        "playlist_service::tests::deleting_a_reserved_automatic_item_retires_its_restart_claim",
    ) {
        return;
    }
    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let previous_session = crate::control()
        .session
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let fixture = Fixture::new();
    let item = QueueItem::automatic(fixture.file("reserved.wav"));
    queue::replace_pending(&fixture.queue, vec![item.clone()]);
    let mut source = HostSource::new(
        fixture.queue.clone(),
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![],
            pos: 0,
        },
    );
    assert_eq!(source.next().map(|(_, path)| path), Some(item.path.clone()));
    {
        let _saving = crate::SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut session = crate::control()
            .session
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        session.in_flight.push(item.clone());
        store::save_session(fixture.data.path(), &session).unwrap();
    }

    fixture
        .command(
            "delete-reserved",
            Action::QueueRemove {
                index: 0,
                expect: item.clone(),
            },
        )
        .unwrap();
    assert!(queue::pending_snapshot(&fixture.queue).is_empty());
    assert!(queue::reserved_item(&fixture.queue).is_none());
    assert!(!store::load_session(fixture.data.path())
        .in_flight
        .iter()
        .any(|entry| entry.entry_id == item.entry_id));
    let Fixture {
        data,
        cache,
        queue,
        service,
    } = fixture;
    drop(service);
    let reopened = Service::new(data.path(), cache.path(), queue);
    assert!(store::load_queue(data.path()).unwrap().is_empty());
    assert!(reopened.restore_normal().is_none());
    *crate::control()
        .session
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = previous_session;
}

#[test]
fn uncached_non_funkot_first_candidate_is_analysed_before_source_returns() {
    if isolated_source_fixture("playlist_service::tests::uncached_non_funkot_first_candidate_is_analysed_before_source_returns") { return; }
    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous = crate::ALLOW_NON_FUNKOT.swap(false, std::sync::atomic::Ordering::Relaxed);
    let fixture = Fixture::new();
    let rejected = fixture.data.path().join("uncached-120bpm.wav");
    let sample_rate = 44_100usize;
    let mut pcm = Vec::with_capacity(sample_rate * 60 * 2);
    for frame in 0..sample_rate * 60 {
        let beat_time = (frame % (sample_rate / 2)) as f64 / sample_rate as f64;
        let kick = if beat_time < 0.08 {
            (2.0 * std::f64::consts::PI * 60.0 * beat_time).sin() * (-40.0 * beat_time).exp() * 0.8
        } else {
            0.0
        };
        pcm.extend_from_slice(&((kick * i16::MAX as f64) as i16).to_le_bytes());
    }
    let data_len = pcm.len() as u32;
    let mut wav = Vec::with_capacity(44 + pcm.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&(sample_rate as u32).to_le_bytes());
    wav.extend_from_slice(&((sample_rate * 2) as u32).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.extend_from_slice(&pcm);
    fs::write(&rejected, wav).unwrap();
    funkot_core::decode::decode_file(&rejected).expect("generated WAV must decode");
    let accepted = fixture.data.path().join("cached-funkot.wav");
    let mut accepted_wav = fs::read(&rejected).unwrap();
    accepted_wav[44] ^= 1;
    fs::write(&accepted, accepted_wav).unwrap();
    let mut accepted_analysis = crate::analyzed_cache_entry(
        fixture.cache.path(),
        &funkot_core::cache::content_hash(&rejected).unwrap(),
    )
    .unwrap_or_else(|| {
        let buffer = funkot_core::decode::decode_file(&rejected).unwrap();
        funkot_core::cache::fill_missing(&rejected, fixture.cache.path(), &buffer).unwrap();
        crate::analyzed_cache_entry(
            fixture.cache.path(),
            &funkot_core::cache::content_hash(&rejected).unwrap(),
        )
        .unwrap()
    });
    accepted_analysis.is_funkot = true;
    accepted_analysis.classify_scores = None;
    funkot_core::cache::store(
        fixture.cache.path(),
        &funkot_core::cache::content_hash(&accepted).unwrap(),
        &accepted_analysis,
    )
    .unwrap();
    let bad = QueueItem::manual(rejected.clone());
    let good = QueueItem::manual(accepted.clone());
    queue::replace_pending(&fixture.queue, vec![bad.clone(), good.clone()]);
    let normal = HostSource::new(
        fixture.queue.clone(),
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![],
            pos: 0,
        },
    );
    let mut source = configure(&fixture.service, normal);
    let (_, selected, audio) = source.next_with_audio().unwrap();
    assert_eq!(selected, accepted);
    assert!(
        audio.is_none(),
        "a rejected candidate must not supply PCM to a cache hit"
    );
    let analysis = crate::analyzed_cache_entry(
        fixture.cache.path(),
        &funkot_core::cache::content_hash(&rejected).unwrap(),
    )
    .expect("the uncached candidate must be fully analysed");
    assert!(!analysis.is_funkot);
    assert_eq!(queue::pending_snapshot(&fixture.queue), vec![good.clone()]);
    assert_eq!(
        store::load_queue(fixture.data.path()).unwrap(),
        vec![good.clone()],
        "the exact classified occurrence is removed from the durable queue"
    );
    assert!(
        source.next().is_none(),
        "removed non-Funkot must not be retried"
    );

    queue::restore_all(
        &fixture.queue,
        vec![
            QueueItem::manual(rejected.clone()),
            QueueItem::manual(accepted.clone()),
        ],
    );
    let live_service = Arc::new(Mutex::new(Service::new(
        fixture.data.path(),
        fixture.cache.path(),
        fixture.queue.clone(),
    )));
    let live_normal = HostSource::new(
        fixture.queue.clone(),
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![],
            pos: 0,
        },
    );
    let live_source = configure(&live_service, live_normal);
    let options = funkot_core::EngineOptions {
        loop_playlist: false,
        ..Default::default()
    };
    let mut engine = funkot_core::engine::Engine::new_with_source(
        options,
        Box::new(live_source.into_engine_source().unwrap()),
    )
    .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let first_started = loop {
        let mut output = [0.0; 1024];
        engine.render(&mut output);
        if let Some(path) = engine
            .poll_events()
            .into_iter()
            .find_map(|event| match event {
                funkot_core::engine::EngineEvent::TrackStarted { path, .. } => Some(path),
                _ => None,
            })
        {
            break path;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "engine did not start the accepted first track"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    };
    assert_eq!(first_started, accepted);

    let auto_rejected = fixture.data.path().join("uncached-auto-non-funkot.wav");
    let mut auto_wav = fs::read(&rejected).unwrap();
    auto_wav[46] ^= 1;
    fs::write(&auto_rejected, auto_wav).unwrap();
    let auto_hash = funkot_core::cache::content_hash(&auto_rejected).unwrap();
    assert!(crate::analyzed_cache_entry(fixture.cache.path(), &auto_hash).is_none());
    let auto_queue = queue::new_shared_queue();
    let auto_service = Arc::new(Mutex::new(Service::new(
        fixture.data.path(),
        fixture.cache.path(),
        auto_queue.clone(),
    )));
    let gate_cache = fixture.cache.path().to_owned();
    let gate_data = fixture.data.path().to_owned();
    let auto_normal = HostSource::new(
        auto_queue.clone(),
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![auto_rejected.clone(), accepted.clone()],
            pos: 0,
        },
    )
    .skip_folder_entry(Box::new(move |path| {
        let mut audio = None;
        let result = crate::admit_playback_path(path, &gate_cache, &gate_data, false, &mut audio);
        (result == crate::PlaybackAdmission::Rejected, audio)
    }));
    let mut auto_source = configure(&auto_service, auto_normal);
    assert_eq!(
        auto_source.next().map(|(_, path)| path),
        Some(accepted.clone())
    );
    let pending = queue::pending_snapshot(&auto_queue);
    assert_eq!(
        pending.len(),
        1,
        "rejected automatic candidates never enter pending"
    );
    assert_eq!(pending[0].path, accepted);
    assert_eq!(pending[0].origin, QueueOrigin::Automatic);
    assert!(
        !crate::analyzed_cache_entry(fixture.cache.path(), &auto_hash)
            .unwrap()
            .is_funkot
    );
    let fresh = fixture.data.path().join("admitted-on-first-decode.wav");
    let mut wav = fs::read(&accepted).unwrap();
    wav[48] ^= 1;
    fs::write(&fresh, wav).unwrap();
    let hash = funkot_core::cache::content_hash(&fresh).unwrap();
    let mut overrides = store::load_overrides(fixture.data.path());
    overrides.insert(
        hash,
        store::BarOverride {
            funkot: Some(true),
            ..Default::default()
        },
    );
    store::save_overrides(fixture.data.path(), &overrides).unwrap();
    let mut audio = None;
    assert_eq!(
        crate::admit_playback_path(
            &fresh,
            fixture.cache.path(),
            fixture.data.path(),
            false,
            &mut audio
        ),
        crate::PlaybackAdmission::Accepted
    );
    assert_eq!(
        audio.unwrap().samples,
        funkot_core::decode::decode_file(&fresh).unwrap().samples
    );
    crate::ALLOW_NON_FUNKOT.store(previous, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn disabling_admission_replaces_ready_future_and_reuses_pending_occurrences() {
    if isolated_source_fixture("playlist_service::tests::disabling_admission_replaces_ready_future_and_reuses_pending_occurrences") { return; }
    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous = crate::ALLOW_NON_FUNKOT.swap(true, std::sync::atomic::Ordering::Relaxed);
    let previous_prepared = crate::control()
        .next_prepared
        .load(std::sync::atomic::Ordering::Relaxed);
    let previous_yield = crate::control()
        .yield_for_loader
        .load(std::sync::atomic::Ordering::Relaxed);
    let fixture = Fixture::new();
    let current = fixture.file("current.wav");
    let rejected = fixture.file("non-funkot.wav");
    fixture.store_analysis(&rejected, false);
    let accepted = fixture.file("funkot.wav");
    let items = vec![
        QueueItem::manual(current.clone()),
        QueueItem::manual(rejected.clone()),
        QueueItem::manual(accepted.clone()),
    ];
    queue::replace_pending(&fixture.queue, items.clone());
    let normal = HostSource::new(
        fixture.queue.clone(),
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![],
            pos: 0,
        },
    );
    let mut source = configure(&fixture.service, normal);
    let first = source.next().unwrap();
    let rejected_future = source.next().unwrap();
    let reserved_in_flight = {
        let normal_source = fixture
            .service
            .lock()
            .unwrap()
            .normal_source
            .clone()
            .unwrap();
        let reserved = normal_source.lock().unwrap().source.next().unwrap();
        reserved
    };
    assert_eq!(reserved_in_flight.1, accepted);
    let previous_session = {
        let mut session = crate::control()
            .session
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let previous = session.clone();
        session.in_flight = vec![
            items[0].clone(),
            items[1].clone(),
            items[2].clone(),
            items[2].clone(),
        ];
        previous
    };
    let player = playback(&[first.clone(), rejected_future.clone()], 4096);
    fixture
        .service
        .lock()
        .unwrap()
        .reconcile_with(Some(&player));

    reconfigure_admission(&fixture.service, false, Some(&player), |_| Ok(())).unwrap();
    {
        let session = crate::control()
            .session
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        assert!(session.in_flight.is_empty());
    }
    let saved_queue = store::load_queue(fixture.data.path()).unwrap();
    assert_eq!(
        saved_queue,
        items[2..].to_vec(),
        "the OFF removal survives queue restore"
    );
    assert_eq!(
        store::restored_pending(
            &store::load_session(fixture.data.path()).in_flight,
            &saved_queue
        ),
        items[2..].to_vec(),
        "restart restores only the retained Funkot occurrence"
    );

    assert!(
        source.next().is_none(),
        "the retired source cannot reserve another occurrence"
    );
    assert!(!crate::control()
        .next_prepared
        .load(std::sync::atomic::Ordering::Relaxed));
    assert!(crate::control()
        .yield_for_loader
        .load(std::sync::atomic::Ordering::Relaxed));
    {
        let owner = fixture.service.lock().unwrap();
        assert!(owner.claims[&rejected_future.0].cancelled);
        assert_eq!(owner.epoch, 1);
        assert_eq!(
            owner.normal_source.as_ref().unwrap().lock().unwrap().epoch,
            owner.epoch
        );
        assert_eq!(owner.current_index, Some(first.0));
        assert_eq!(owner.normal_items(), items[2..].to_vec());
        assert_eq!(
            owner
                .normal_items()
                .iter()
                .map(|item| &item.entry_id)
                .collect::<Vec<_>>(),
            items[2..]
                .iter()
                .map(|item| &item.entry_id)
                .collect::<Vec<_>>()
        );
        assert_eq!(
            owner.catalog.normal.as_ref().unwrap().items,
            items[2..].to_vec(),
            "the live OFF transaction persists the filtered startup resume"
        );
    }
    {
        let render = player.render.lock().unwrap();
        assert_eq!(render.engine.current_index(), Some(first.0));
        assert_eq!(render.engine.next_track_path(), None);
    }

    let accepted_next = (rejected_future.0 + 1, accepted.clone());
    let next_player = playback(&[first.clone(), accepted_next.clone()], 4096);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut started_accepted = false;
    {
        let mut render = next_player.render.lock().unwrap();
        render
            .engine
            .request_nav(funkot_core::engine::NavAction::TransitionToNext);
    }
    while std::time::Instant::now() < deadline && !started_accepted {
        let mut render = next_player.render.lock().unwrap();
        render.engine.render(&mut [0.0; 128]);
        for event in render.engine.poll_events() {
            if let funkot_core::engine::EngineEvent::TrackStarted { path, .. } = event {
                assert_ne!(path, rejected, "revoked non-Funkot future must never start");
                started_accepted |= path == accepted;
            }
        }
        drop(render);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    {
        let mut session = crate::control()
            .session
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *session = previous_session;
    }
    crate::ALLOW_NON_FUNKOT.store(previous, std::sync::atomic::Ordering::Relaxed);
    crate::control()
        .next_prepared
        .store(previous_prepared, std::sync::atomic::Ordering::Relaxed);
    crate::control()
        .yield_for_loader
        .store(previous_yield, std::sync::atomic::Ordering::Relaxed);
    assert!(
        started_accepted,
        "the replacement source must start the retained Funkot occurrence"
    );
}

#[test]
fn off_revokes_prepared_automatic_non_funkot_when_switching_from_on() {
    if isolated_source_fixture(
        "playlist_service::tests::off_revokes_prepared_automatic_non_funkot_when_switching_from_on",
    ) {
        return;
    }
    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous = crate::ALLOW_NON_FUNKOT.swap(true, std::sync::atomic::Ordering::Relaxed);
    let fixture = Fixture::new();
    let current_path = fixture.file("current-auto.wav");
    let prepared_path = fixture.file("prepared-auto.wav");
    let waiting_path = fixture.file("waiting-auto.wav");
    let items = vec![
        QueueItem::automatic(current_path),
        QueueItem::automatic(prepared_path.clone()),
        QueueItem::automatic(waiting_path.clone()),
    ];
    queue::replace_pending(&fixture.queue, items.clone());
    let normal = HostSource::new(
        fixture.queue.clone(),
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![],
            pos: 0,
        },
    );
    let mut source = configure(&fixture.service, normal);
    let current = source.next().unwrap();
    let prepared = source.next().unwrap();
    assert_eq!(prepared.1, prepared_path);
    fixture.store_analysis(&prepared_path, false);
    fixture.store_analysis(&waiting_path, false);
    let player = playback(&[current.clone(), prepared], 4096);
    fixture
        .service
        .lock()
        .unwrap()
        .reconcile_with(Some(&player));

    reconfigure_admission(&fixture.service, false, Some(&player), |_| Ok(())).unwrap();

    assert!(queue::pending_snapshot(&fixture.queue).is_empty());
    assert!(store::load_queue(fixture.data.path()).unwrap().is_empty());
    assert!(!store::load_session(fixture.data.path())
        .in_flight
        .iter()
        .any(|item| { item.entry_id == items[1].entry_id || item.entry_id == items[2].entry_id }));
    assert!(
        source.next().is_none(),
        "retired ON source cannot replay the prepared automatic item"
    );
    let render = player.render.lock().unwrap();
    assert_eq!(render.engine.current_index(), Some(current.0));
    assert_eq!(render.engine.next_track_path(), None);
    crate::ALLOW_NON_FUNKOT.store(previous, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn off_reapplies_cleanup_when_admission_atomic_is_already_false() {
    if isolated_source_fixture(
        "playlist_service::tests::off_reapplies_cleanup_when_admission_atomic_is_already_false",
    ) {
        return;
    }
    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous = crate::ALLOW_NON_FUNKOT.swap(true, std::sync::atomic::Ordering::Relaxed);
    let fixture = Fixture::new();
    let current = fixture.file("current.wav");
    let prepared_non_funkot = fixture.file("prepared-non-funkot.wav");
    fixture.store_analysis(&prepared_non_funkot, false);
    let waiting_non_funkot = fixture.file("waiting-non-funkot.wav");
    fixture.store_analysis(&waiting_non_funkot, false);
    let items = vec![
        QueueItem::manual(current),
        QueueItem::manual(prepared_non_funkot.clone()),
        QueueItem::manual(waiting_non_funkot.clone()),
    ];
    queue::replace_pending(&fixture.queue, items.clone());
    let normal = HostSource::new(
        fixture.queue.clone(),
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![],
            pos: 0,
        },
    );
    let mut source = configure(&fixture.service, normal);
    let current = source.next().unwrap();
    let prepared = source.next().unwrap();
    assert_eq!(prepared.1, prepared_non_funkot);
    let player = playback(&[current.clone(), prepared], 4096);
    fixture
        .service
        .lock()
        .unwrap()
        .reconcile_with(Some(&player));

    crate::ALLOW_NON_FUNKOT.store(false, std::sync::atomic::Ordering::Relaxed);
    reconfigure_admission(&fixture.service, false, Some(&player), |_| Ok(())).unwrap();

    assert!(queue::pending_snapshot(&fixture.queue).is_empty());
    assert!(store::load_queue(fixture.data.path()).unwrap().is_empty());
    assert!(!store::load_session(fixture.data.path())
        .in_flight
        .iter()
        .any(|item| { item.entry_id == items[1].entry_id || item.entry_id == items[2].entry_id }));
    assert!(
        source.next().is_none(),
        "retired source cannot replay its prepared non-Funkot item"
    );
    let render = player.render.lock().unwrap();
    assert_eq!(render.engine.current_index(), Some(current.0));
    assert_eq!(render.engine.next_track_path(), None);
    crate::ALLOW_NON_FUNKOT.store(previous, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn disabling_admission_persists_filtered_normal_resume_for_startup() {
    if isolated_source_fixture(
        "playlist_service::tests::disabling_admission_persists_filtered_normal_resume_for_startup",
    ) {
        return;
    }
    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous = crate::ALLOW_NON_FUNKOT.swap(true, std::sync::atomic::Ordering::Relaxed);
    let fixture = Fixture::new();
    let rejected = fixture.file("non-funkot.wav");
    fixture.store_analysis(&rejected, false);
    let accepted = fixture.file("funkot.wav");
    let rejected_item = QueueItem::manual(rejected);
    let accepted_item = QueueItem::manual(accepted);
    queue::replace_pending(
        &fixture.queue,
        vec![rejected_item.clone(), accepted_item.clone()],
    );

    reconfigure_admission(&fixture.service, false, None, |_| Ok(())).unwrap();
    let Fixture {
        data,
        cache,
        queue,
        service,
    } = fixture;
    drop(service);
    let reopened = Service::new(data.path(), cache.path(), queue);
    let restored = store::load_queue(data.path()).unwrap();
    assert!(reopened.restore_normal().is_none());
    assert_eq!(
        restored,
        vec![accepted_item],
        "startup keeps the original accepted occurrence"
    );
    assert!(
        !restored
            .iter()
            .any(|item| item.entry_id == rejected_item.entry_id),
        "startup must not restore the OFF-deleted occurrence"
    );
    crate::ALLOW_NON_FUNKOT.store(previous, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn idle_off_hydrates_persisted_normal_before_filtering() {
    if isolated_source_fixture(
        "playlist_service::tests::idle_off_hydrates_persisted_normal_before_filtering",
    ) {
        return;
    }
    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous = crate::ALLOW_NON_FUNKOT.swap(true, std::sync::atomic::Ordering::Relaxed);
    let fixture = Fixture::new();
    let rejected = fixture.file("persisted-non-funkot.wav");
    fixture.store_analysis(&rejected, false);
    let accepted = fixture.file("persisted-funkot.wav");
    let rejected_item = QueueItem::manual(rejected);
    let accepted_item = QueueItem::manual(accepted);
    {
        let mut owner = fixture.service.lock().unwrap();
        owner.catalog.normal = Some(NormalResume {
            items: vec![rejected_item.clone(), accepted_item.clone()],
            folder_pos: Some(4),
        });
        owner.disk.persist(&owner.catalog).unwrap();
        store::save_queue(
            owner.data.as_path(),
            &std::collections::VecDeque::from([rejected_item.clone(), accepted_item.clone()]),
        )
        .unwrap();
    }

    let Fixture {
        data,
        cache,
        queue,
        service,
    } = fixture;
    drop(service);
    assert!(queue::pending_snapshot(&queue).is_empty());
    let idle = Arc::new(Mutex::new(Service::new(
        data.path(),
        cache.path(),
        queue.clone(),
    )));
    reconfigure_admission(&idle, false, None, |_| Ok(())).unwrap();
    assert_eq!(queue::pending_snapshot(&queue), vec![accepted_item.clone()]);
    drop(idle);
    let reopened = Service::new(data.path(), cache.path(), queue);
    assert!(reopened.restore_normal().is_none());
    assert_eq!(store::load_queue(data.path()).unwrap(), vec![accepted_item]);
    crate::ALLOW_NON_FUNKOT.store(previous, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn idle_off_merges_live_enqueue_with_persisted_normal() {
    if isolated_source_fixture(
        "playlist_service::tests::idle_off_merges_live_enqueue_with_persisted_normal",
    ) {
        return;
    }
    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous = crate::ALLOW_NON_FUNKOT.swap(true, std::sync::atomic::Ordering::Relaxed);
    let fixture = Fixture::new();
    let rejected = fixture.file("persisted-mixed-non-funkot.wav");
    fixture.store_analysis(&rejected, false);
    let accepted = fixture.file("persisted-mixed-funkot.wav");
    let fresh = fixture.file("live-enqueue-funkot.wav");
    let rejected_item = QueueItem::manual(rejected);
    let accepted_item = QueueItem::manual(accepted);
    let fresh_item = QueueItem::manual(fresh);
    {
        let mut owner = fixture.service.lock().unwrap();
        owner.catalog.normal = Some(NormalResume {
            items: vec![rejected_item.clone(), accepted_item.clone()],
            folder_pos: Some(4),
        });
        owner.disk.persist(&owner.catalog).unwrap();
        store::save_queue(
            owner.data.as_path(),
            &std::collections::VecDeque::from([rejected_item.clone(), accepted_item.clone()]),
        )
        .unwrap();
    }

    let Fixture {
        data,
        cache,
        queue,
        service,
    } = fixture;
    drop(service);
    queue::replace_pending(&queue, vec![fresh_item.clone()]);
    let idle = Arc::new(Mutex::new(Service::new(
        data.path(),
        cache.path(),
        queue.clone(),
    )));
    reconfigure_admission(&idle, false, None, |_| Ok(())).unwrap();
    assert_eq!(
        queue::pending_snapshot(&queue),
        vec![accepted_item.clone(), fresh_item.clone()]
    );
    drop(idle);
    let reopened = Service::new(data.path(), cache.path(), queue);
    assert!(reopened.restore_normal().is_none());
    assert_eq!(
        store::load_queue(data.path()).unwrap(),
        vec![accepted_item, fresh_item]
    );
    crate::ALLOW_NON_FUNKOT.store(previous, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn disabling_admission_hashes_a_cached_manual_index_miss() {
    if isolated_source_fixture(
        "playlist_service::tests::disabling_admission_hashes_a_cached_manual_index_miss",
    ) {
        return;
    }
    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous = crate::ALLOW_NON_FUNKOT.swap(true, std::sync::atomic::Ordering::Relaxed);
    let fixture = Fixture::new();
    let rejected = fixture.file("manual-index-miss.wav");
    fixture.store_analysis(&rejected, false);
    store::save_hash_index(fixture.data.path(), &store::HashIndex::new()).unwrap();
    let rejected_item = QueueItem::manual(rejected);
    queue::replace_pending(&fixture.queue, vec![rejected_item]);

    reconfigure_admission(&fixture.service, false, None, |_| Ok(())).unwrap();
    assert!(
        queue::pending_snapshot(&fixture.queue).is_empty(),
        "OFF removes an effective non-Funkot manual index miss"
    );
    crate::ALLOW_NON_FUNKOT.store(previous, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn disabling_admission_keeps_missing_and_same_fingerprint_replacement() {
    if isolated_source_fixture("playlist_service::tests::disabling_admission_keeps_missing_and_same_fingerprint_replacement") { return; }
    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous = crate::ALLOW_NON_FUNKOT.swap(true, std::sync::atomic::Ordering::Relaxed);
    let fixture = Fixture::new();
    let missing = fixture.file("missing-non-funkot.wav");
    fixture.store_analysis(&missing, false);
    let replaced = fixture.file("replaced-non-funkot.wav");
    fixture.store_analysis(&replaced, false);
    let missing_item = QueueItem::manual(missing.clone());
    let replaced_item = QueueItem::manual(replaced.clone());
    fs::remove_file(&missing).unwrap();
    let original = fs::read(&replaced).unwrap();
    let original_hash = funkot_core::cache::content_hash(&replaced).unwrap();
    let original_mtime = fs::metadata(&replaced).unwrap().modified().unwrap();
    fs::write(&replaced, vec![b'x'; original.len()]).unwrap();
    fs::File::options()
        .write(true)
        .open(&replaced)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(original_mtime))
        .unwrap();
    assert_eq!(
        fs::metadata(&replaced).unwrap().len(),
        original.len() as u64
    );
    assert_eq!(
        fs::metadata(&replaced).unwrap().modified().unwrap(),
        original_mtime
    );
    let replacement_hash = funkot_core::cache::content_hash(&replaced).unwrap();
    assert_ne!(replacement_hash, original_hash);
    let buffer = funkot_core::decode::AudioBuffer {
        sample_rate: 48_000,
        frames: 48_000 * 30,
        samples: Vec::new(),
    };
    let mut replacement_analysis = funkot_core::cache::provisional(&buffer, "replacement");
    replacement_analysis.is_funkot = true;
    replacement_analysis.needs_reanalysis = false;
    funkot_core::cache::store(
        fixture.cache.path(),
        &replacement_hash,
        &replacement_analysis,
    )
    .unwrap();
    queue::replace_pending(
        &fixture.queue,
        vec![missing_item.clone(), replaced_item.clone()],
    );

    reconfigure_admission(&fixture.service, false, None, |_| Ok(())).unwrap();
    assert_eq!(queue::pending_snapshot(&fixture.queue), vec![missing_item, replaced_item],
        "OFF retains missing paths and same-fingerprint replacements until final admission verifies them");
    crate::ALLOW_NON_FUNKOT.store(previous, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn disabling_admission_fences_engine_before_a_blocked_normal_source_releases() {
    if isolated_source_fixture("playlist_service::tests::disabling_admission_fences_engine_before_a_blocked_normal_source_releases") { return; }
    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous = crate::ALLOW_NON_FUNKOT.swap(true, std::sync::atomic::Ordering::Relaxed);
    let fixture = Fixture::new();
    let current = fixture.file("current.wav");
    let rejected = fixture.file("non-funkot.wav");
    fixture.store_analysis(&rejected, false);
    let items = vec![
        QueueItem::manual(current.clone()),
        QueueItem::manual(rejected.clone()),
    ];
    queue::replace_pending(&fixture.queue, items);
    let normal = HostSource::new(
        fixture.queue.clone(),
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![],
            pos: 0,
        },
    );
    let mut source = configure(&fixture.service, normal);
    let first = source.next().unwrap();
    let rejected_future = source.next().unwrap();
    let player = Arc::new(playback(&[first.clone(), rejected_future.clone()], 4096));
    fixture
        .service
        .lock()
        .unwrap()
        .reconcile_with(Some(&player));

    let normal_source = fixture
        .service
        .lock()
        .unwrap()
        .normal_source
        .clone()
        .unwrap();
    let source_guard = normal_source.lock().unwrap();
    let service = fixture.service.clone();
    let worker_player = Arc::clone(&player);
    let worker = std::thread::spawn(move || {
        reconfigure_admission(&service, false, Some(&worker_player), |_| Ok(()))
    });

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        let mut render = player.render.lock().unwrap();
        match render.engine.begin_future_update() {
            Err(FutureUpdateBusy::UpdateInProgress) => break,
            Ok(token) => render.engine.abort_future_update(token),
            Err(reason) => {
                panic!("unexpected fence state while normal source is blocked: {reason:?}")
            }
        }
        drop(render);
        assert!(
            std::time::Instant::now() < deadline,
            "OFF must fence the engine before waiting for HostSource"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    drop(source_guard);
    worker.join().unwrap().unwrap();

    {
        let mut render = player.render.lock().unwrap();
        render
            .engine
            .request_nav(funkot_core::engine::NavAction::TransitionToNext);
        render.engine.render(&mut [0.0; 128]);
        for event in render.engine.poll_events() {
            if let funkot_core::engine::EngineEvent::TrackStarted { path, .. } = event {
                assert_ne!(
                    path, rejected,
                    "a fenced non-Funkot future must never start"
                );
            }
        }
        assert_eq!(render.engine.current_index(), Some(first.0));
        assert_eq!(render.engine.next_track_path(), None);
    }
    crate::ALLOW_NON_FUNKOT.store(previous, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn final_admission_blocks_decodable_track_when_cache_write_is_unavailable() {
    if isolated_source_fixture("playlist_service::tests::final_admission_blocks_decodable_track_when_cache_write_is_unavailable") { return; }
    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous = crate::ALLOW_NON_FUNKOT.swap(false, std::sync::atomic::Ordering::Relaxed);
    let fixture = Fixture::new();
    let decodable = fixture.wav("cache-write-fails.wav");
    let item = QueueItem::manual(decodable.clone());
    queue::replace_pending(&fixture.queue, vec![item.clone()]);
    fs::remove_dir_all(fixture.cache.path()).unwrap();
    fs::write(fixture.cache.path(), b"not a cache directory").unwrap();
    assert_eq!(
        crate::admit_playback_path(
            &decodable,
            fixture.cache.path(),
            fixture.data.path(),
            false,
            &mut None
        ),
        crate::PlaybackAdmission::Unavailable,
    );
    let normal = HostSource::new(
        fixture.queue.clone(),
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![],
            pos: 0,
        },
    );
    let source = configure(&fixture.service, normal);
    let mut engine = funkot_core::engine::Engine::new_with_source(
        funkot_core::EngineOptions::default(),
        Box::new(source.into_engine_source().unwrap()),
    )
    .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut started = false;
    while !engine.is_finished() && std::time::Instant::now() < deadline {
        engine.render(&mut [0.0; 128]);
        started |= engine
            .poll_events()
            .into_iter()
            .any(|event| matches!(event, funkot_core::engine::EngineEvent::TrackStarted { .. }));
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(
        engine.is_finished(),
        "unavailable admission must exhaust this source attempt"
    );
    assert!(
        !started,
        "cache-unavailable track must never produce TrackStarted"
    );
    assert_eq!(
        queue::pending_snapshot(&fixture.queue),
        vec![item],
        "an unavailable verdict retains the exact queue occurrence for retry"
    );
    crate::ALLOW_NON_FUNKOT.store(previous, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn admission_settings_save_failure_keeps_existing_future() {
    if isolated_source_fixture(
        "playlist_service::tests::admission_settings_save_failure_keeps_existing_future",
    ) {
        return;
    }
    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous = crate::ALLOW_NON_FUNKOT.swap(true, std::sync::atomic::Ordering::Relaxed);
    let fixture = Fixture::new();
    let current = fixture.file("current.wav");
    let future = fixture.file("future.wav");
    let items = vec![
        QueueItem::manual(current),
        QueueItem::manual(future.clone()),
    ];
    queue::replace_pending(&fixture.queue, items.clone());
    let normal = HostSource::new(
        fixture.queue.clone(),
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![],
            pos: 0,
        },
    );
    let mut source = configure(&fixture.service, normal);
    let first = source.next().unwrap();
    let second = source.next().unwrap();
    let player = playback(&[first.clone(), second.clone()], 4096);
    fixture
        .service
        .lock()
        .unwrap()
        .reconcile_with(Some(&player));
    let persisted_session = store::load_session(fixture.data.path());
    let previous_session = {
        let mut session = crate::control()
            .session
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let previous = session.clone();
        session.in_flight = vec![items[1].clone()];
        previous
    };

    let failure = reconfigure_admission(&fixture.service, false, Some(&player), |_| {
        Err("settings failed".into())
    })
    .unwrap_err();

    assert_eq!(failure.code, "persist_failed");
    assert!(crate::ALLOW_NON_FUNKOT.load(std::sync::atomic::Ordering::Relaxed));
    {
        let owner = fixture.service.lock().unwrap();
        assert_eq!(owner.epoch, 0);
        assert!(!owner.claims[&second.0].cancelled);
        assert_eq!(owner.normal_items(), items[1..].to_vec());
    }
    {
        let session = crate::control()
            .session
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        assert_eq!(session.in_flight, vec![items[1].clone()]);
        assert_eq!(store::load_session(fixture.data.path()), persisted_session);
    }
    {
        let mut render = player.render.lock().unwrap();
        assert_eq!(render.engine.source_generation(), 0);
        assert_eq!(render.engine.next_track_path(), Some(future.as_path()));
        let token = render
            .engine
            .begin_future_update()
            .expect("failed save resolved its fence");
        render.engine.abort_future_update(token);
    }
    {
        let mut session = crate::control()
            .session
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *session = previous_session;
    }
    crate::ALLOW_NON_FUNKOT.store(previous, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn admission_session_save_failure_keeps_existing_future() {
    if isolated_source_fixture(
        "playlist_service::tests::admission_session_save_failure_keeps_existing_future",
    ) {
        return;
    }
    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous = crate::ALLOW_NON_FUNKOT.swap(true, std::sync::atomic::Ordering::Relaxed);
    let fixture = Fixture::new();
    let current = fixture.file("current.wav");
    let future = fixture.file("future.wav");
    let items = vec![
        QueueItem::manual(current),
        QueueItem::manual(future.clone()),
    ];
    queue::replace_pending(&fixture.queue, items.clone());
    let normal = HostSource::new(
        fixture.queue.clone(),
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![],
            pos: 0,
        },
    );
    let mut source = configure(&fixture.service, normal);
    let first = source.next().unwrap();
    let second = source.next().unwrap();
    let player = playback(&[first.clone(), second.clone()], 4096);
    fixture
        .service
        .lock()
        .unwrap()
        .reconcile_with(Some(&player));
    let previous_session = {
        let mut session = crate::control()
            .session
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let previous = session.clone();
        session.in_flight = vec![items[1].clone()];
        previous
    };
    fs::remove_file(fixture.data.path().join("playback-state.json")).unwrap();
    fs::create_dir(fixture.data.path().join("playback-state.json")).unwrap();

    let failure = reconfigure_admission(
        &fixture.service,
        false,
        Some(&player),
        |_| -> Result<(), String> {
            panic!("settings save must not run after session save failure")
        },
    )
    .unwrap_err();

    assert_eq!(failure.code, "store_read_only");
    assert!(crate::ALLOW_NON_FUNKOT.load(std::sync::atomic::Ordering::Relaxed));
    {
        let owner = fixture.service.lock().unwrap();
        assert_eq!(owner.epoch, 0);
        assert!(!owner.claims[&second.0].cancelled);
        assert!(owner.normal_items().iter().any(|item| item == &items[1]));
    }
    {
        let session = crate::control()
            .session
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        assert_eq!(session.in_flight, vec![items[1].clone()]);
    }
    {
        let mut render = player.render.lock().unwrap();
        assert_eq!(render.engine.source_generation(), 0);
        assert_eq!(render.engine.next_track_path(), Some(future.as_path()));
        let token = render
            .engine
            .begin_future_update()
            .expect("failed save resolved its fence");
        render.engine.abort_future_update(token);
    }
    {
        let mut session = crate::control()
            .session
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *session = previous_session;
    }
    crate::ALLOW_NON_FUNKOT.store(previous, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn unavailable_playlist_admission_retries_after_cache_recovers() {
    if isolated_source_fixture(
        "playlist_service::tests::unavailable_playlist_admission_retries_after_cache_recovers",
    ) {
        return;
    }
    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous = crate::ALLOW_NON_FUNKOT.swap(false, std::sync::atomic::Ordering::Relaxed);
    let fixture = Fixture::new();
    let decodable = fixture.wav("temporarily-unavailable.wav");
    let id = fixture.install("retry", vec![Fixture::track(&decodable)]);
    fixture
        .command(
            "select-retry",
            Action::Select {
                id: Some(id.clone()),
            },
        )
        .unwrap();
    fs::remove_dir_all(fixture.cache.path()).unwrap();
    fs::write(fixture.cache.path(), b"temporarily unavailable").unwrap();

    let normal = HostSource::new(
        fixture.queue.clone(),
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![],
            pos: 0,
        },
    );
    let mut source = configure(&fixture.service, normal);
    assert!(source.next().is_none());
    {
        let mut owner = fixture.service.lock().unwrap();
        assert_eq!(owner.catalog.remaining(&id).unwrap().len(), 1);
        let details = owner.inspect_entries(&id).unwrap();
        assert_eq!(
            details.rows[0].reason.as_deref(),
            Some("admission_unavailable")
        );
    }

    fs::remove_file(fixture.cache.path()).unwrap();
    fs::create_dir(fixture.cache.path()).unwrap();
    fixture.store_analysis(&decodable, true);
    assert_eq!(source.next().map(|(_, path)| path), Some(decodable));
    let details = fixture
        .service
        .lock()
        .unwrap()
        .inspect_entries(&id)
        .unwrap();
    assert_eq!(details.rows[0].reason, None);
    crate::ALLOW_NON_FUNKOT.store(previous, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn unavailable_manual_items_are_retried_before_automatic_fill() {
    if isolated_source_fixture(
        "playlist_service::tests::unavailable_manual_items_are_retried_before_automatic_fill",
    ) {
        return;
    }
    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous = crate::ALLOW_NON_FUNKOT.swap(false, std::sync::atomic::Ordering::Relaxed);
    let fixture = Fixture::new();
    let first = fixture.file("manual-first.wav");
    let second = fixture.file("manual-second.wav");
    let automatic = fixture.file("folder-automatic.wav");
    queue::replace_pending(
        &fixture.queue,
        vec![
            QueueItem::manual(first.clone()),
            QueueItem::manual(second.clone()),
        ],
    );
    // Both manual files are briefly unreadable, as when a network share drops.
    let hidden = |path: &Path| path.with_extension("hidden");
    fs::rename(&first, hidden(&first)).unwrap();
    fs::rename(&second, hidden(&second)).unwrap();

    let normal = HostSource::new(
        fixture.queue.clone(),
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![automatic.clone()],
            pos: 0,
        },
    );
    let mut source = configure(&fixture.service, normal);
    assert_eq!(
        source.next().map(|(_, path)| path),
        Some(automatic.clone()),
        "with every manual item unreadable, this selection falls back to an automatic fill"
    );

    fs::rename(hidden(&first), &first).unwrap();
    fs::rename(hidden(&second), &second).unwrap();
    assert_eq!(
        source.next().map(|(_, path)| path),
        Some(first),
        "once readable again, a manual item plays before any further automatic fill"
    );
    crate::ALLOW_NON_FUNKOT.store(previous, std::sync::atomic::Ordering::Relaxed);
}

fn manual_source(fixture: &Fixture, names: &[&str]) -> (ManagedSource, Vec<PathBuf>, PathBuf) {
    let manual: Vec<_> = names.iter().map(|name| fixture.file(name)).collect();
    let automatic = fixture.file("folder-automatic.wav");
    queue::replace_pending(
        &fixture.queue,
        manual.iter().cloned().map(QueueItem::manual).collect(),
    );
    let normal = HostSource::new(
        fixture.queue.clone(),
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![automatic.clone()],
            pos: 0,
        },
    );
    (configure(&fixture.service, normal), manual, automatic)
}

#[test]
fn a_manual_item_whose_preparation_failed_is_selected_again_after_the_next_start() {
    if isolated_source_fixture("playlist_service::tests::a_manual_item_whose_preparation_failed_is_selected_again_after_the_next_start") { return; }
    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous = crate::ALLOW_NON_FUNKOT.swap(false, std::sync::atomic::Ordering::Relaxed);
    let fixture = Fixture::new();
    let (mut source, manual, _) =
        manual_source(&fixture, &["manual-first.wav", "manual-second.wav"]);

    let (first, path) = source.next().unwrap();
    assert_eq!(path, manual[0]);
    // The engine cannot prepare it (a decode error) and asks for another track.
    fixture
        .service
        .lock()
        .unwrap()
        .failed(first, "decode failed");
    let (second, path) = source.next().unwrap();
    assert_eq!(
        path, manual[1],
        "the failed item is not retried within the same selection"
    );
    fixture
        .service
        .lock()
        .unwrap()
        .observe_started(second, None);

    assert_eq!(
        source.next().map(|(_, path)| path),
        Some(manual[0].clone()),
        "after another track starts, the failed manual item plays before any automatic fill"
    );
    crate::ALLOW_NON_FUNKOT.store(previous, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn a_manual_item_the_engine_dropped_unannounced_is_selected_again_after_the_next_start() {
    if isolated_source_fixture("playlist_service::tests::a_manual_item_the_engine_dropped_unannounced_is_selected_again_after_the_next_start") { return; }
    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous = crate::ALLOW_NON_FUNKOT.swap(false, std::sync::atomic::Ordering::Relaxed);
    let fixture = Fixture::new();
    let (mut source, manual, _) = manual_source(
        &fixture,
        &["manual-first.wav", "manual-second.wav", "manual-third.wav"],
    );

    let (first, _) = source.next().unwrap();
    fixture.service.lock().unwrap().observe_started(first, None);
    let (_, path) = source.next().unwrap();
    assert_eq!(path, manual[1]);
    // 〔前へ〕 puts the playing track back in the next slot. The engine drops
    // the prepared second item without any event and asks for another track.
    let (third, path) = source.next().unwrap();
    assert_eq!(path, manual[2]);
    fixture.service.lock().unwrap().observe_started(third, None);

    assert_eq!(
        source.next().map(|(_, path)| path),
        Some(manual[1].clone()),
        "the dropped manual item plays before any automatic fill"
    );
    let owner = fixture.service.lock().unwrap();
    let (next, pending, _) = owner.queue_view();
    assert_eq!(
        next.map(|item| item.path),
        Some(manual[1].clone()),
        "the dropped claim is no longer shown as next"
    );
    assert!(pending.is_empty());
    crate::ALLOW_NON_FUNKOT.store(previous, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn failed_startup_restore_then_select_preserves_the_durable_normal_tail() {
    if isolated_source_fixture("playlist_service::tests::failed_startup_restore_then_select_preserves_the_durable_normal_tail") { return; }

    for has_legacy_current_reservation in [true, false] {
        let fixture = Fixture::new();
        let current_path = fixture.file(if has_legacy_current_reservation {
            "startup-overlap-current.wav"
        } else {
            "startup-current.wav"
        });
        let current = QueueItem::manual(current_path.clone());
        let tail = if has_legacy_current_reservation {
            QueueItem::manual(current_path.clone())
        } else {
            QueueItem::manual(fixture.file("startup-tail.wav"))
        };
        let playlist = fixture.install("after-startup-failure", vec![]);
        let saved_current = CurrentOccurrence {
            playlist_id: None,
            run_id: 0,
            entry_id: None,
            track_ref: Fixture::track(&current_path),
            origin: PlaybackOrigin::Normal,
            queue_origin: Some(current.origin),
            queue_item: Some(current.clone()),
        };
        fixture
            .service
            .lock()
            .unwrap()
            .disk
            .update(|state| {
                state.catalog.current = Some(saved_current);
                state.queue = vec![tail.clone()];
                state.session = store::Session {
                    in_flight: if has_legacy_current_reservation {
                        vec![current.clone()]
                    } else {
                        vec![]
                    },
                    paused: false,
                };
                Ok(())
            })
            .unwrap();
        let state_file = fixture.data.path().join("playback-state.json");
        let bytes_before = fs::read(&state_file).unwrap();
        let snapshot_before = crate::playback_state::PlaybackStore::open(fixture.data.path())
            .snapshot()
            .unwrap();

        let live_queue = queue::new_shared_queue();
        let service = Arc::new(Mutex::new(Service::new(
            fixture.data.path(),
            fixture.cache.path(),
            live_queue.clone(),
        )));
        assert!(
            queue::pending_snapshot(&live_queue).is_empty(),
            "the startup service begins before the queue-tab preload hydrates live work"
        );

        crate::playback_state::set_fail_persist_stage(2);
        let restore_error = match service.lock().unwrap().restore_saved_queue() {
            Ok(_) => panic!("injected startup persistence failure unexpectedly restored the queue"),
            Err(error) => error,
        };
        assert_eq!(restore_error.code, "persist_failed");
        assert_eq!(fs::read(&state_file).unwrap(), bytes_before);
        assert_eq!(
            crate::playback_state::PlaybackStore::open(fixture.data.path())
                .snapshot()
                .unwrap(),
            snapshot_before
        );
        assert!(
            queue::pending_snapshot(&live_queue).is_empty(),
            "a failed preload leaves the live queue empty"
        );

        let request = Request {
            request_id: if has_legacy_current_reservation {
                "select-after-failed-preload-overlap".into()
            } else {
                "select-after-failed-preload".into()
            },
            target: service.lock().unwrap().target(),
            action: Action::Select { id: Some(playlist) },
        };
        command_with(&service, request, None).unwrap();

        let durable = crate::playback_state::PlaybackStore::open(fixture.data.path())
            .snapshot()
            .unwrap();
        let expected_current_path_count = 1 + usize::from(has_legacy_current_reservation);
        assert_eq!(durable.queue.iter().filter(|item| item.path == current.path).count(), expected_current_path_count,
            "source choice retains the intentional same-path tail without replaying the original current");
        assert!(
            !durable
                .queue
                .iter()
                .any(|item| item.entry_id == current.entry_id),
            "the pre-choice current occurrence must not replay beside the fresh source choice"
        );
        assert_eq!(
            durable
                .queue
                .iter()
                .find(|item| item.entry_id == tail.entry_id),
            Some(&tail),
            "the command retains the exact queued tail after failed startup normalization",
        );
        let live = queue::pending_snapshot(&live_queue);
        assert_eq!(
            live.iter().filter(|item| item.path == current.path).count(),
            expected_current_path_count
        );
        assert!(!live.iter().any(|item| item.entry_id == current.entry_id));
        assert_eq!(
            live.iter().find(|item| item.entry_id == tail.entry_id),
            Some(&tail),
            "the exact durable tail is rehydrated into the live queue",
        );
    }
}

#[test]
fn failed_startup_restore_then_deselect_publishes_unchanged_canonical_tail() {
    if isolated_source_fixture("playlist_service::tests::failed_startup_restore_then_deselect_publishes_unchanged_canonical_tail") { return; }

    let fixture = Fixture::new();
    let tail = QueueItem::manual(fixture.file("unchanged-canonical-tail.wav"));
    let playlist = fixture.install("startup-active", vec![]);
    fixture
        .command(
            "select-startup-active",
            Action::Select {
                id: Some(playlist.clone()),
            },
        )
        .unwrap();
    {
        let mut owner = fixture.service.lock().unwrap();
        owner.catalog.normal = Some(NormalResume {
            items: vec![tail.clone()],
            folder_pos: None,
        });
        owner.disk.persist(&owner.catalog).unwrap();
    }

    let live_queue = queue::new_shared_queue();
    let service = Arc::new(Mutex::new(Service::new(
        fixture.data.path(),
        fixture.cache.path(),
        live_queue.clone(),
    )));
    crate::playback_state::set_fail_persist_stage(2);
    let restore_error = match service.lock().unwrap().restore_saved_queue() {
        Ok(_) => panic!("injected startup persistence failure unexpectedly restored the queue"),
        Err(error) => error,
    };
    assert_eq!(restore_error.code, "persist_failed");
    assert!(queue::pending_snapshot(&live_queue).is_empty());

    let request = Request {
        request_id: "deselect-after-failed-preload".into(),
        target: service.lock().unwrap().target(),
        action: Action::Select { id: None },
    };
    command_with(&service, request, None).unwrap();

    let durable = crate::playback_state::PlaybackStore::open(fixture.data.path())
        .snapshot()
        .unwrap();
    assert_eq!(durable.queue, vec![tail.clone()]);
    assert_eq!(
        queue::pending_snapshot(&live_queue),
        vec![tail],
        "an accepted source change must publish an unchanged canonical normal tail"
    );
}

#[test]
fn failed_startup_restore_then_idle_off_retires_session_reservation_before_rehydration() {
    if isolated_source_fixture("playlist_service::tests::failed_startup_restore_then_idle_off_retires_session_reservation_before_rehydration") { return; }

    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let previous_allow = crate::ALLOW_NON_FUNKOT.swap(true, std::sync::atomic::Ordering::Relaxed);
    let previous_session = crate::control()
        .session
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let _restore_session = SessionRestore(previous_session);

    let fixture = Fixture::new();
    let rejected = fixture.file("startup-session-non-funkot.wav");
    fixture.store_analysis(&rejected, false);
    let accepted = fixture.file("startup-session-tail.wav");
    let reserved = QueueItem::manual(rejected);
    let tail = QueueItem::manual(accepted);
    fixture
        .service
        .lock()
        .unwrap()
        .disk
        .update(|state| {
            state.queue = vec![tail.clone()];
            state.session = store::Session {
                in_flight: vec![reserved.clone()],
                paused: false,
            };
            Ok(())
        })
        .unwrap();

    let live_queue = queue::new_shared_queue();
    let service = Arc::new(Mutex::new(Service::new(
        fixture.data.path(),
        fixture.cache.path(),
        live_queue.clone(),
    )));
    crate::playback_state::set_fail_persist_stage(2);
    let restore_error = match service.lock().unwrap().restore_saved_queue() {
        Ok(_) => panic!("injected startup persistence failure unexpectedly restored the queue"),
        Err(error) => error,
    };
    assert_eq!(restore_error.code, "persist_failed");
    assert!(queue::pending_snapshot(&live_queue).is_empty());

    reconfigure_admission(&service, false, None, |_| Ok(())).unwrap();
    let after_off = crate::playback_state::PlaybackStore::open(fixture.data.path())
        .snapshot()
        .unwrap();
    assert_eq!(
        after_off.queue,
        vec![tail.clone()],
        "OFF filters the actual admitted non-Funkot occurrence from canonical pending work"
    );

    service.lock().unwrap().restore_saved_queue().unwrap();
    let durable_reservation = after_off
        .session
        .in_flight
        .into_iter()
        .find(|item| item.entry_id == reserved.entry_id);
    let restored_reservation = queue::pending_snapshot(&live_queue)
        .into_iter()
        .find(|item| item.entry_id == reserved.entry_id);
    assert_eq!(
        (durable_reservation, restored_reservation),
        (None, None),
        "OFF must retire the exact session reservation and restore must not reintroduce it",
    );
    crate::ALLOW_NON_FUNKOT.store(previous_allow, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn failed_startup_restore_then_queue_move_keeps_the_committed_order_after_restart() {
    if isolated_source_fixture("playlist_service::tests::failed_startup_restore_then_queue_move_keeps_the_committed_order_after_restart") { return; }

    let fixture = Fixture::new();
    let a = QueueItem::manual(fixture.file("startup-move-a.wav"));
    let b = QueueItem::manual(fixture.file("startup-move-b.wav"));
    fixture
        .service
        .lock()
        .unwrap()
        .disk
        .update(|state| {
            state.queue = vec![b.clone()];
            state.session = store::Session {
                in_flight: vec![a.clone()],
                paused: false,
            };
            Ok(())
        })
        .unwrap();

    let live_queue = queue::new_shared_queue();
    let service = Arc::new(Mutex::new(Service::new(
        fixture.data.path(),
        fixture.cache.path(),
        live_queue.clone(),
    )));
    crate::playback_state::set_fail_persist_stage(2);
    let restore_error = match service.lock().unwrap().restore_saved_queue() {
        Ok(_) => panic!("injected startup persistence failure unexpectedly restored the queue"),
        Err(error) => error,
    };
    assert_eq!(restore_error.code, "persist_failed");
    assert!(queue::pending_snapshot(&live_queue).is_empty());

    let request = Request {
        request_id: "move-a-after-failed-preload".into(),
        target: service.lock().unwrap().target(),
        action: Action::QueueMove {
            from: 0,
            to: 1,
            expect: a.clone(),
        },
    };
    command_with(&service, request, None).unwrap();
    let after_move = crate::playback_state::PlaybackStore::open(fixture.data.path())
        .snapshot()
        .unwrap();
    assert_eq!(after_move.queue, vec![b.clone(), a.clone()]);

    service.lock().unwrap().restore_saved_queue().unwrap();
    assert_eq!(queue::pending_snapshot(&live_queue), vec![b, a],
        "restart preserves the accepted offline queue order instead of prefixing an old reservation");
}

#[test]
fn failed_startup_restore_then_idle_off_retains_saved_current_before_play() {
    if isolated_source_fixture("playlist_service::tests::failed_startup_restore_then_idle_off_retains_saved_current_before_play") { return; }

    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let previous_allow = crate::ALLOW_NON_FUNKOT.load(std::sync::atomic::Ordering::Relaxed);
    let mut observed = Vec::new();
    let mut expected = Vec::new();

    for kind in ["normal", "playlist"] {
        crate::ALLOW_NON_FUNKOT.store(true, std::sync::atomic::Ordering::Relaxed);
        let fixture = Fixture::new();
        let current_path = fixture.file(&format!("saved-{kind}-current.wav"));
        let tail = QueueItem::manual(fixture.file(&format!("saved-{kind}-tail.wav")));
        let saved_current = if kind == "normal" {
            let item = QueueItem::manual(current_path.clone());
            CurrentOccurrence {
                playlist_id: None,
                run_id: 0,
                entry_id: None,
                track_ref: Fixture::track(&current_path),
                origin: PlaybackOrigin::Normal,
                queue_origin: Some(item.origin),
                queue_item: Some(item),
            }
        } else {
            let id = fixture.install(
                "saved-playlist-current",
                vec![Fixture::track(&current_path)],
            );
            fixture
                .command(
                    "select-saved-playlist-current",
                    Action::Select {
                        id: Some(id.clone()),
                    },
                )
                .unwrap();
            let owner = fixture.service.lock().unwrap();
            let run_id = owner.catalog.run(&id).unwrap().run_id;
            let entry = owner.catalog.definition(&id).unwrap().entries[0].clone();
            CurrentOccurrence {
                playlist_id: Some(id),
                run_id,
                entry_id: Some(entry.entry_id),
                track_ref: entry.track,
                origin: PlaybackOrigin::Playlist,
                queue_origin: None,
                queue_item: None,
            }
        };
        fixture
            .service
            .lock()
            .unwrap()
            .disk
            .update(|state| {
                state.catalog.current = Some(saved_current.clone());
                state.queue = vec![tail];
                state.session = store::Session::new();
                Ok(())
            })
            .unwrap();

        let live_queue = queue::new_shared_queue();
        let service = Arc::new(Mutex::new(Service::new(
            fixture.data.path(),
            fixture.cache.path(),
            live_queue,
        )));
        assert_eq!(
            service.lock().unwrap().restored,
            Some(saved_current.clone()),
            "startup takes the saved current into Service::restored before preload"
        );
        crate::playback_state::set_fail_persist_stage(2);
        let restore_error = match service.lock().unwrap().restore_saved_queue() {
            Ok(_) => panic!("injected startup persistence failure unexpectedly restored the queue"),
            Err(error) => error,
        };
        assert_eq!(restore_error.code, "persist_failed");

        reconfigure_admission(&service, false, None, |_| Ok(())).unwrap();
        let durable_current = crate::playback_state::PlaybackStore::open(fixture.data.path())
            .snapshot()
            .unwrap()
            .catalog
            .current;
        drop(service);
        let reopened = Service::new(
            fixture.data.path(),
            fixture.cache.path(),
            queue::new_shared_queue(),
        );
        observed.push((kind, durable_current, reopened.restored));
        expected.push((kind, Some(saved_current.clone()), Some(saved_current)));
    }

    crate::ALLOW_NON_FUNKOT.store(previous_allow, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(observed, expected,
        "offline admission must retain a saved current across a failed preload before playback starts");
}

#[test]
fn online_idle_off_before_first_loader_next_retains_playlist_current() {
    if isolated_source_fixture("playlist_service::tests::online_idle_off_before_first_loader_next_retains_playlist_current") { return; }

    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let previous_allow = crate::ALLOW_NON_FUNKOT.swap(true, std::sync::atomic::Ordering::Relaxed);
    let previous_session = crate::control()
        .session
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let _restore_session = SessionRestore(previous_session);

    let fixture = Fixture::new();
    let current_path = fixture.file("online-saved-playlist-current.wav");
    let tail = QueueItem::manual(fixture.file("online-saved-playlist-tail.wav"));
    let id = fixture.install("online-current", vec![Fixture::track(&current_path)]);
    fixture
        .command(
            "select-online-current",
            Action::Select {
                id: Some(id.clone()),
            },
        )
        .unwrap();
    let saved_current = {
        let owner = fixture.service.lock().unwrap();
        let run_id = owner.catalog.run(&id).unwrap().run_id;
        let entry = owner.catalog.definition(&id).unwrap().entries[0].clone();
        CurrentOccurrence {
            playlist_id: Some(id),
            run_id,
            entry_id: Some(entry.entry_id),
            track_ref: entry.track,
            origin: PlaybackOrigin::Playlist,
            queue_origin: None,
            queue_item: None,
        }
    };
    fixture
        .service
        .lock()
        .unwrap()
        .disk
        .update(|state| {
            state.catalog.current = Some(saved_current.clone());
            state.queue = vec![tail];
            state.session = store::Session::new();
            Ok(())
        })
        .unwrap();

    let live_queue = queue::new_shared_queue();
    let service = Arc::new(Mutex::new(Service::new(
        fixture.data.path(),
        fixture.cache.path(),
        live_queue.clone(),
    )));
    service.lock().unwrap().restore_saved_queue().unwrap();
    assert_eq!(
        service.lock().unwrap().restored,
        Some(saved_current.clone())
    );

    let _source = configure(
        &service,
        HostSource::new(
            live_queue,
            queue::DrainPolicy::ContinueFolder {
                tracks: vec![],
                pos: 0,
            },
        ),
    );
    {
        let owner = service.lock().unwrap();
        assert!(owner.normal_source.is_some());
        assert!(owner.claims.is_empty());
        assert!(owner.current_index.is_none());
    }
    let player = playback(&[], 64);
    reconfigure_admission(&service, false, Some(&player), |_| Ok(())).unwrap();

    let durable_current = crate::playback_state::PlaybackStore::open(fixture.data.path())
        .snapshot()
        .unwrap()
        .catalog
        .current;
    drop(service);
    let reopened = Service::new(
        fixture.data.path(),
        fixture.cache.path(),
        queue::new_shared_queue(),
    );
    crate::ALLOW_NON_FUNKOT.store(previous_allow, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(
        (durable_current, reopened.restored),
        (Some(saved_current.clone()), Some(saved_current)),
        "online OFF before the first loader reservation must retain the saved playlist current",
    );
}

#[test]
fn restored_normal_current_is_offered_once_before_any_start_observation() {
    if isolated_source_fixture("playlist_service::tests::restored_normal_current_is_offered_once_before_any_start_observation") { return; }
    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let previous_session = crate::control()
        .session
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let fixture = Fixture::new();
    let path = fixture.file("repeated-current.wav");
    let current = QueueItem::manual(path.clone());
    let next = QueueItem::manual(path.clone());
    let saved_current = CurrentOccurrence {
        playlist_id: None,
        run_id: 0,
        entry_id: None,
        track_ref: Fixture::track(&path),
        origin: PlaybackOrigin::Normal,
        queue_origin: Some(current.origin),
        queue_item: Some(current.clone()),
    };
    fixture
        .service
        .lock()
        .unwrap()
        .disk
        .update(|state| {
            state.catalog.current = Some(saved_current);
            state.queue = vec![next.clone()];
            state.session = store::Session {
                in_flight: vec![current.clone()],
                paused: false,
            };
            Ok(())
        })
        .unwrap();
    let queue = queue::new_shared_queue();
    let service = Arc::new(Mutex::new(Service::new(
        fixture.data.path(),
        fixture.cache.path(),
        queue.clone(),
    )));
    service.lock().unwrap().restore_saved_queue().unwrap();
    let normal = HostSource::new(
        queue,
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![],
            pos: 0,
        },
    );
    let mut source = configure(&service, normal);
    let (first, _) = source.next().unwrap();
    let (second, _) = source.next().unwrap();
    let owner = service.lock().unwrap();
    assert_eq!(owner.claims[&first].item.entry_id, current.entry_id);
    assert_eq!(owner.claims[&second].item.entry_id, next.entry_id);
    assert_ne!(
        owner.claims[&first].item.entry_id,
        owner.claims[&second].item.entry_id
    );
    let saved = crate::playback_state::PlaybackStore::open(fixture.data.path())
        .snapshot()
        .unwrap();
    let restored = store::restored_pending(&saved.session.in_flight, &saved.queue);
    assert_eq!(
        restored
            .iter()
            .filter(|item| item.entry_id == current.entry_id)
            .count(),
        1
    );
    drop(owner);
    *crate::control()
        .session
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = previous_session;
}

#[test]
fn restore_transfer_uses_latest_successful_edits_and_publishes_after_commit() {
    if isolated_source_fixture("playlist_service::tests::restore_transfer_uses_latest_successful_edits_and_publishes_after_commit") { return; }
    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let previous_session = crate::control()
        .session
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let fixture = Fixture::new();
    let a = QueueItem::manual(fixture.file("restore-a.wav"));
    let b = QueueItem::manual(fixture.file("restore-b.wav"));
    fixture
        .service
        .lock()
        .unwrap()
        .disk
        .update(|state| {
            state.queue = vec![a.clone(), b.clone()];
            Ok(())
        })
        .unwrap();
    fixture
        .service
        .lock()
        .unwrap()
        .restore_saved_queue()
        .unwrap();
    fixture
        .command(
            "delete-before-start",
            Action::QueueRemove {
                index: 0,
                expect: a.clone(),
            },
        )
        .unwrap();
    fixture
        .service
        .lock()
        .unwrap()
        .restore_saved_queue()
        .unwrap();
    assert_eq!(queue::pending_snapshot(&fixture.queue), vec![b.clone()]);
    let path = fixture.file("restore-added.wav");
    fixture
        .command(
            "append-before-start",
            Action::Append {
                tracks: vec![TrackTarget {
                    path: path.to_string_lossy().into(),
                    expected_hash: None,
                }],
                mode: "single".into(),
            },
        )
        .unwrap();
    let accepted = queue::pending_snapshot(&fixture.queue);
    fixture
        .service
        .lock()
        .unwrap()
        .restore_saved_queue()
        .unwrap();
    assert_eq!(queue::pending_snapshot(&fixture.queue), accepted);
    let durable_only = QueueItem::manual(fixture.file("durable-session.wav"));
    fixture
        .service
        .lock()
        .unwrap()
        .disk
        .update(|state| {
            state.session.in_flight = vec![durable_only];
            Ok(())
        })
        .unwrap();
    let before = crate::playback_state::PlaybackStore::open(fixture.data.path())
        .snapshot()
        .unwrap();
    let live = crate::control()
        .session
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    crate::playback_state::set_fail_persist_stage(3);
    assert!(fixture
        .service
        .lock()
        .unwrap()
        .restore_saved_queue()
        .is_err());
    assert_eq!(queue::pending_snapshot(&fixture.queue), accepted);
    assert_eq!(
        *crate::control()
            .session
            .lock()
            .unwrap_or_else(|e| e.into_inner()),
        live
    );
    assert_eq!(
        crate::playback_state::PlaybackStore::open(fixture.data.path())
            .snapshot()
            .unwrap(),
        before
    );
    *crate::control()
        .session
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = previous_session;
}

fn prepared_automatic_next(fixture: &Fixture) -> (ManagedSource, crate::Playback, PathBuf) {
    let current = fixture.file("current.wav");
    let automatic = fixture.file("automatic.wav");
    queue::replace_pending(&fixture.queue, vec![QueueItem::manual(current)]);
    let normal = HostSource::new(
        fixture.queue.clone(),
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![automatic.clone()],
            pos: 0,
        },
    );
    let mut source = configure(&fixture.service, normal);
    let current_claim = source.next().expect("current occurrence");
    let automatic_claim = source.next().expect("automatic next");
    assert_eq!(automatic_claim.1, automatic);
    // Forty seconds before the transition: past the swap deadline.
    let player = playback(&[current_claim, automatic_claim], 48_000 * 40);
    fixture
        .service
        .lock()
        .unwrap()
        .reconcile_with(Some(&player));
    crate::control()
        .next_prepared
        .store(true, std::sync::atomic::Ordering::Relaxed);
    (source, player, automatic)
}

#[test]
fn a_manual_addition_replaces_a_prepared_automatic_next() {
    if isolated_source_fixture(
        "playlist_service::tests::a_manual_addition_replaces_a_prepared_automatic_next",
    ) {
        return;
    }
    let _globals = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let _restore_session = SessionRestore(
        crate::control()
            .session
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone(),
    );
    let fixture = Fixture::new();
    let (_source, player, _) = prepared_automatic_next(&fixture);
    let manual = fixture.file("manual.wav");
    append_to_playlist(&fixture, &player, "add-manual", &manual);
    assert_eq!(wait_for_live_future_claim(&fixture.service).2.path, manual);
}

#[test]
fn a_manual_addition_during_an_audition_replaces_the_automatic_next_afterwards() {
    if isolated_source_fixture("playlist_service::tests::a_manual_addition_during_an_audition_replaces_the_automatic_next_afterwards") { return; }
    let _globals = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let _restore_session = SessionRestore(
        crate::control()
            .session
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone(),
    );
    let fixture = Fixture::new();
    let (_source, player, automatic) = prepared_automatic_next(&fixture);
    let manual = fixture.file("manual.wav");
    crate::control().set_auditioning(true);
    append_to_playlist(&fixture, &player, "add-manual", &manual);
    retry_manual_priority(&fixture.service, Some(&player));
    assert_eq!(
        wait_for_live_future_claim(&fixture.service).2.path,
        automatic,
        "an audition keeps the prepared automatic next"
    );

    crate::control().set_auditioning(false);
    retry_manual_priority(&fixture.service, Some(&player));
    assert_eq!(
        wait_for_live_future_claim(&fixture.service).2.path,
        manual,
        "once the swap is safe, the manual addition plays next"
    );
    let saved = crate::playback_state::PlaybackStore::open(fixture.data.path())
        .snapshot()
        .unwrap();
    let order: Vec<_> = saved
        .queue
        .iter()
        .map(|item| item.path.clone())
        .filter(|path| *path == manual || *path == automatic)
        .collect();
    assert_eq!(
        order,
        vec![manual, automatic],
        "the durable queue keeps the order that plays"
    );
}

#[test]
fn bulk_append_releases_the_loader_during_admission() {
    if isolated_source_fixture(
        "playlist_service::tests::bulk_append_releases_the_loader_during_admission",
    ) {
        return;
    }
    crate::ALLOW_NON_FUNKOT.store(false, Ordering::Relaxed);
    let fixture = Fixture::new();
    let first = fixture.file("first.wav");
    let blocked = fixture.file("blocked.wav");
    fixture.store_analysis(&blocked, false);
    let mut tracks: Vec<_> = (0..500)
        .map(|i| TrackTarget {
            path: fixture
                .data
                .path()
                .join(format!("{i}.wav"))
                .to_string_lossy()
                .into(),
            expected_hash: None,
        })
        .collect();
    tracks.push(tracks[0].clone());
    tracks.push(TrackTarget {
        path: blocked.to_string_lossy().into(),
        expected_hash: None,
    });
    let request = fixture.request(
        "bulk",
        Action::Append {
            tracks,
            mode: "many".into(),
        },
    );
    queue::replace_pending(&fixture.queue, vec![QueueItem::manual(first.clone())]);
    let mut source = configure(
        &fixture.service,
        HostSource::new(
            fixture.queue.clone(),
            queue::DrainPolicy::ContinueFolder {
                tracks: vec![],
                pos: 0,
            },
        ),
    );
    let service = fixture.service.clone();
    DURING_APPEND.with(|slot| {
        slot.replace(Some(Box::new(move || {
            assert!(
                service.try_lock().is_ok(),
                "bulk admission blocks the next track"
            );
            assert_eq!(source.next().unwrap().1, first);
        })))
    });
    let result = command_with(&fixture.service, request.clone(), None).unwrap();
    assert_eq!((result.added, result.skipped, result.rejected), (500, 1, 1));
    let replay = command_with(&fixture.service, request, None).unwrap();
    assert_eq!(replay.added, 500);
    let pending = queue::pending_snapshot(&fixture.queue);
    assert_eq!(pending.len(), 501);
    for (i, item) in pending.iter().skip(1).enumerate() {
        assert_eq!(item.path, fixture.data.path().join(format!("{i}.wav")));
    }
}

#[test]
fn only_bulk_queue_additions_yield_to_first_track_preparation() {
    if isolated_source_fixture(
        "playlist_service::tests::only_bulk_queue_additions_yield_to_first_track_preparation",
    ) {
        return;
    }
    let fixture = Fixture::new();
    let request = |mode: &str| {
        fixture.request(
            "startup",
            Action::Append {
                tracks: vec![TrackTarget {
                    path: "track.wav".into(),
                    expected_hash: None,
                }],
                mode: mode.into(),
            },
        )
    };
    crate::control()
        .first_track_preparing
        .store(true, Ordering::Relaxed);
    crate::control().set_phase(crate::Phase::Playing);
    wait_for_first_track(&request("single"), || panic!("single add delayed"));
    let bulk = request("many");
    wait_for_first_track(&bulk, || {
        assert!(crate::control()
            .first_track_preparing
            .swap(false, Ordering::Relaxed));
    });
    assert!(!crate::control()
        .first_track_preparing
        .load(Ordering::Relaxed));
    wait_for_first_track(&bulk, || panic!("full audio already ready"));
    crate::control()
        .first_track_preparing
        .store(true, Ordering::Relaxed);
    crate::control().set_phase(crate::Phase::Paused);
    wait_for_first_track(&bulk, || panic!("waiting for paused playback"));
}

#[test]
fn automatic_picks_that_fail_to_prepare_leave_the_queue_instead_of_piling_up() {
    if isolated_source_fixture("playlist_service::tests::automatic_picks_that_fail_to_prepare_leave_the_queue_instead_of_piling_up") { return; }
    let _allow_lock = crate::arrivals_settings_rmw_tests::ALLOW_NON_FUNKOT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous = crate::ALLOW_NON_FUNKOT.swap(false, std::sync::atomic::Ordering::Relaxed);
    let fixture = Fixture::new();
    let folder: Vec<_> = ["folder-a.wav", "folder-b.wav", "folder-c.wav"]
        .iter()
        .map(|name| fixture.file(name))
        .collect();
    let normal = HostSource::new(
        fixture.queue.clone(),
        queue::DrainPolicy::ContinueFolder {
            tracks: folder.clone(),
            pos: 0,
        },
    );
    let mut source = configure(&fixture.service, normal);

    // The share is unreachable: every preparation fails, twice around the folder.
    for round in 0..2 {
        for expected in &folder {
            let (index, path) = source.next().unwrap();
            assert_eq!(&path, expected, "round {round} walks the folder in order");
            fixture
                .service
                .lock()
                .unwrap()
                .failed(index, "cannot open file");
        }
    }
    assert!(
        queue::snapshot(&fixture.queue).is_empty(),
        "an automatic pick that failed to prepare does not stay waiting: {:?}",
        queue::snapshot(&fixture.queue)
    );

    // The share is back: the next pick starts, and no failed pick remains behind it.
    let (index, path) = source.next().unwrap();
    assert_eq!(path, folder[0]);
    fixture.service.lock().unwrap().observe_started(index, None);
    assert!(queue::snapshot(&fixture.queue).is_empty());
    crate::ALLOW_NON_FUNKOT.store(previous, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn adopted_core_cache_v16_reanalyzes_without_losing_manual_bars() {
    use funkot_core::{cache, decode};
    use sha2::{Digest, Sha256};
    let fixture = Fixture::new();
    let path = fixture.beat_wav("beat.wav", 40);
    let bytes = fs::read(&path).unwrap();
    let mut digest = Sha256::new();
    digest.update((bytes.len() as u64).to_le_bytes());
    digest.update(&bytes[..65536]);
    digest.update(&bytes[bytes.len() - 65536..]);
    let hash = cache::content_hash(&path).unwrap();
    assert_eq!(
        hash,
        crate::navigation_capture::hex_digest(&digest.finalize())
    );
    let pcm = decode::decode_file(&path).unwrap();
    assert!(decode::decode_file_unless(&path, &|| true)
        .unwrap()
        .is_none());
    let full = decode::decode_file_unless(&path, &|| false)
        .unwrap()
        .unwrap();
    assert_eq!(
        (full.frames, full.sample_rate),
        (pcm.frames, pcm.sample_rate)
    );
    assert_eq!(full.samples, pcm.samples);
    let dir = fixture.cache.path();
    let (first, written) = cache::fill_missing(&path, dir, &pcm).unwrap();
    assert!(written);
    assert_eq!(first.version, 16);
    assert!(!cache::fill_missing(&path, dir, &pcm).unwrap().1);
    cache::edit_bars(dir, &hash, Some(8), None, true).unwrap();
    assert_eq!(cache::purge_auto(dir).unwrap().cleared, 1);
    let pending = cache::load(dir, &hash).unwrap();
    assert!(pending.needs_reanalysis && pending.intro_bars_manual);
    let (refilled, written) = cache::fill_missing(&path, dir, &pcm).unwrap();
    assert!(written && refilled.intro_bars_manual && !refilled.needs_reanalysis);
    assert_eq!(refilled.intro_bars, 8);
}

#[test]
fn adopted_core_forward_only_uses_supplied_pcm_instead_of_decoding_again() {
    use funkot_core::{
        decode,
        engine::{Engine, EngineEvent},
        EngineOptions,
    };
    let fixture = Fixture::new();
    let audio = decode::decode_file(&fixture.beat_wav("audio.wav", 40)).unwrap();
    // The identity has a valid cache entry but is deliberately not a WAV.
    let identity = fixture.file("identity.wav");
    let mut item = Some((37, identity.clone(), Some(audio)));
    let source = EngineSource(
        funkot_player_core::supply_queue::SupplyQueue::start(move || item.take()).unwrap(),
    );
    let options = EngineOptions {
        cache_dir: fixture.cache.path().to_owned(),
        loop_playlist: false,
        ..Default::default()
    };
    let mut engine = Engine::new_forward_only(options, Box::new(source)).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let mut out = [0.; 1024];
        engine.render(&mut out);
        if engine
            .poll_events()
            .into_iter()
            .any(|e| matches!(e,EngineEvent::TrackStarted{index:37,path,..} if path==identity))
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "supplied PCM did not start"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    engine.stop();
}

#[test]
fn supply_pop_preserves_unstarted_occurrence_across_restart() {
    use funkot_core::engine::TrackSource;
    if isolated_source_fixture(
        "playlist_service::tests::supply_pop_preserves_unstarted_occurrence_across_restart",
    ) {
        return;
    }
    let fixture = Fixture::new();
    let path = fixture.file("same.wav");
    let items = vec![
        QueueItem::manual(path.clone()),
        QueueItem::manual(path.clone()),
    ];
    queue::replace_pending(&fixture.queue, items.clone());
    let caller = std::thread::current().id();
    let (tx, rx) = std::sync::mpsc::channel();
    let normal = HostSource::new(
        fixture.queue.clone(),
        queue::DrainPolicy::ContinueFolder {
            tracks: vec![],
            pos: 0,
        },
    )
    .on_reserved(Box::new(move |item| {
        tx.send((std::thread::current().id(), item.clone()))
            .unwrap()
    }));
    let mut source = configure(&fixture.service, normal)
        .into_engine_source()
        .unwrap();
    let (_, selected, _) = source.next_with_audio().unwrap();
    assert_eq!(selected, path);
    let (worker, reserved) = rx.recv().unwrap();
    assert_ne!(caller, worker);
    assert_eq!(reserved, items[0]);
    assert!(rx.try_recv().is_err());
    assert_eq!(queue::pending_snapshot(&fixture.queue), items);
    drop(source);
    drop(fixture.service);
    // Waiting for the observer to close ensures the producer released the service.
    assert!(matches!(
        rx.recv_timeout(std::time::Duration::from_secs(5)),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
    ));
    let restored = crate::playback_state::PlaybackStore::open(fixture.data.path())
        .snapshot()
        .unwrap();
    assert_eq!(
        store::restored_pending(&restored.session.in_flight, &restored.queue),
        items
    );
    assert!(restored.catalog.current.is_none());
}

#[test]
fn player_state_shows_the_labeling_mode_of_the_created_engine() {
    use funkot_core::engine::Engine;
    const RATE: u32 = 48_000;
    if isolated_source_fixture(
        "playlist_service::tests::player_state_shows_the_labeling_mode_of_the_created_engine",
    ) {
        return;
    }
    let labeling = || {
        let state = crate::runtime().player_state(|_| None);
        (state.active_labeling_mode, state.next_labeling_mode)
    };
    // Labeling repeats the first 20 seconds. A normal start also begins with a short preview, so
    // only playing past that length tells the two apart.
    let plays_only_the_head = |engine: &mut Engine| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let mut played = 0;
        while played < 25 * RATE as usize {
            let written = engine.render(&mut [0.; 2048]);
            if engine.frames_until_transition().is_some() {
                played += written;
            } else {
                assert!(std::time::Instant::now() < deadline, "no track started");
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
        engine.frames_until_transition().expect("a track plays") <= 20 * u64::from(RATE)
    };
    assert_eq!(labeling(), (None, false));
    for mode in [true, false] {
        let fixture = Fixture::new();
        let settings = store::Settings {
            labeling_mode: mode,
            ..Default::default()
        };
        store::save_settings(fixture.data.path(), &settings).unwrap();
        fixture
            .service
            .lock()
            .unwrap()
            .restore_saved_queue()
            .unwrap();
        assert_eq!(labeling().1, mode);

        // The same steps as `start_impl` and `audio_thread`, without an output device.
        let start = crate::control().start_labeling_mode();
        let options =
            crate::playback_options(start, RATE, fixture.cache.path().to_path_buf(), false);
        // Labeling repeats a track only while another one follows.
        let track = fixture.beat_wav("long.wav", 120);
        let mut items = (0..).map(move |index| (index, track.clone(), None));
        let source = EngineSource(
            funkot_player_core::supply_queue::SupplyQueue::start(move || items.next()).unwrap(),
        );
        let mut engine = crate::create_playback_engine(start, options, Box::new(source)).unwrap();
        assert_eq!(plays_only_the_head(&mut engine), mode);
        assert_eq!(labeling(), (Some(mode), mode));

        // A change waits for the next start, so the state still describes this engine.
        crate::with_settings_rmw_then(
            fixture.data.path(),
            |settings| settings.labeling_mode = !mode,
            crate::publish_labeling_setting,
        )
        .unwrap();
        assert_eq!(labeling(), (Some(mode), !mode));
        engine.stop();
    }
}

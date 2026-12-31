# Bounds and existing proofs

## Sync

`sync_commit` is `2d9a5f7bb46e97fb0e26b9a2c4006b1fda417963`.

`src-tauri/src/engine_observation.rs` blob is `110c9df1085c3b8639ef87461bc83590b32201b9`.

The proof was run against that blob with `rustc 1.93.0 (254b59607 2026-01-19)` and Loom 0.7.2. The official script returned `PASS`. A copy that drops the `before == after` recheck made the three concurrent tests fail. The restored production file passed again. The script's `source_sha256` for that blob is `44546ac5dd779cdb8ba7a31d8e7715eee4ee2db69f9a9471ab7c643bb8094167`.

Move `sync_commit` only by the Sync record rule in `SKILL.md`.

## Property

`EngineObservation::read` returns `None`, the snapshot from the last completed `publish` visible to that read, or the snapshot `new` stored before that `publish`. It does not return `current` from one publication and `finished` from another.

`publish` is one writer function. Its indivisible steps are the `SeqCst` operations in order: increment `sequence`, store `current_present`, store `current` only when the index is `Some`, store `finished`, increment `sequence`. `read` loads `sequence`, returns `None` on an odd value, loads the three fields, loads `sequence` again, and returns the pair only when the two sequence values match.

## What the tests quantify

Loom's default preemption bound is unlimited. `max_branches` stays at Loom's default of 1_000, which is above the atomic steps in these tests. The official script fails when `LOOM_MAX_PREEMPTIONS`, `LOOM_MAX_PERMUTATIONS`, `LOOM_MAX_DURATION`, `LOOM_MAX_BRANCHES`, or `LOOM_CHECKPOINT_FILE` is set. Unsetting one of those to obtain a pass changes the recorded bounds.

- `index_and_finished_move_together`: one reader overlaps one publish from `(Some(1), false)` to `(Some(2), true)`.
- `absent_current_hides_the_stale_index`: one reader overlaps one publish from `(Some(1), false)` to `(None, true)`, the path that skips the `current` store.
- `reader_can_span_two_serialized_publishes`: one reader overlaps two publishes on the same writer thread, `(Some(1), false)` then `(None, true)` then `(Some(2), false)`.
- `quiescent_publish_is_exactly_the_written_pair`: after `publish` returns, `read` returns that pair, including `usize::MAX` and a later `None` current.

These concrete indexes stand for absent, one stored index, and a different stored index. An `AtomicUsize` load returns a whole stored word. The tests do not explore a `u64` sequence wrap.

## Single writer

Production `publish` runs while the render mutex is held. Current callers:

- `Playback::publish_engine_observation` and `resume_finished_engine` in `src-tauri/src/lib.rs`
- the main-engine publish in `RenderStep::pull` in `player-core/src/render_step.rs`, after `render.try_lock`, and only when this buffer is not auditioning
- `publish_engine_observation` in `src-tauri/src/playlist_service.rs` on the save-failure and stale-token paths, each after `playback.render.lock`
- `commit_future_update_on` in `src-tauri/src/lib.rs`, the source-replacement commit for both `playlist_service.rs` callers, after `playback.render.lock`
- `Playback::publish_paused_engine` in `src-tauri/src/lib.rs`, from `switch_while_paused` with the guard `dispatch_manual_next` holds, and from `refresh_next_while_paused` after `playback.render.try_lock`

A new caller that publishes without that mutex makes this proof blocked. Two overlapping writers are outside the model.

`WRITER_COUNTS` in `verification/engine_snapshot/check.py` is the executable record of every `publish_engine_observation(` and `observation.publish(` under `src-tauri` and `player-core`. The production callers above are in that set. So are the tests in `engine_observation.rs` and `playlist_service/tests.rs`. Those tests are not production writers. A different file or a different count fails the official script. That failure is not a completed mutex review and is not a passing proof. Update the count only after re-reading each call. The count does not notice a deleted lock that leaves the call in place. `--applies` selects that edit when it falls in the 200 lines above the publish. The farthest production lock found at the sync commit is the audio callback, 86 lines above its publish. A lock farther than 200 lines above its publish is outside that selection.

## Writer review for crash recovery

At product commit `a79a0c1a31797e8740a118eeff2bfd593ba8739d`, the observation module and its blob above are unchanged. The service writer count changes from nine to six because failed multi-file save rollback branches were removed. Every remaining production publish in `lib.rs` and `playlist_service.rs` was re-read and remains inside the render mutex. `WRITER_COUNTS` records that reviewed set; the official four-test Loom run passes. This is writer-inventory drift, not a change to the seqlock model or its sync commit.

At the funkot-player #154 fix, the two source-replacement commits in `playlist_service.rs` moved into `commit_future_update_on` in `lib.rs`, and `lib.rs` gained a test callback in `manual_next_discard_tests`. The counts change from 4 to 6 in `lib.rs` and from 6 to 4 in `playlist_service.rs`. Each production publish was re-read and still runs while its function holds the render mutex guard; the test callback holds its own test mutex guard. The observation module is unchanged, so this is writer-inventory drift and `sync_commit` stays.

At the funkot-player #171 change, `lib.rs` gained `publish_paused_engine` and one test publish, so its count changes from 6 to 8. Both callers of `publish_paused_engine` were read and pass the state behind a live render mutex guard; the test publish holds the same mutex. The observation module is unchanged, so this is writer-inventory drift and `sync_commit` stays.

A test copy with the final quiescent `#[test]` removed returned `FAIL` for the missing named test even though its remaining tests passed. The production check and all four tests remain intact.

## Tool

Kani 0.68 compiles concurrent code as sequential code, and its own documentation says atomic proofs must not be trusted. A sequential Kani run of `publish` then `read` still passes after the sequence recheck is removed, so it cannot guard this property.

TLA+ can check a seqlock model. It does not compile `engine_observation.rs`, so deleting the recheck in Rust would not fail TLC.

Loom runs `publish` and `read`. `build.rs` rewrites only the atomic import to `loom::sync::atomic` and drops the module's unit tests. Any other atomic operation fails the build. The official script refuses `ENGINE_OBSERVATION_RS`.

## Already proved elsewhere

`verification/check.py` and `verification/README.md` own the Kani proofs. Their harnesses and cover counts:

- `proofs::occurrence_update` cover count 8, unwind 8
- `proofs::initial_and_seven_occurrences` cover count 2, unwind 8
- `proofs::membership_update` cover count 12
- `proofs::distinct_occurrences` cover count 2
- `proofs::automatic_fill_requires_exhausted_selection` cover count 3

Those proofs quantify the pure playlist and queue transitions. They assume the observation they receive is one real engine state. This check is that assumption for the published pair. It does not prove `NowTracker`, `observe_started`, catalog edits, or that `Engine::current_index` and `Engine::is_finished` are the audible track.

The next unverified boundary in this area is `PlaylistOwner::observe_started`: a lagging `TrackStarted` may consume its own occurrence, and the newer snapshot decides `current_index`.

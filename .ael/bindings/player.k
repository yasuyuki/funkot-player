import ael.impl
import ael.ref

impl.Bind(ref.component("player_core")) {owns = [impl.glob("player-core/src/**")]}
impl.Bind(ref.component("output_suspension")) {owns = [impl.glob("player-core/src/audio_power.rs")]}

impl.Bind(ref.component("native_player").operation("open_output")) {
    code = [impl.symbol("output_buffer_sizes")]
    unverified = [impl.Gap {reason = "No test runs a device that rejects the fixed buffer size."}]
}

impl.Bind(ref.requirement("FP-AUD-001")) {
    verified_by = [
        impl.file("verification/output_guard/check.py", purpose = "Runs the guard on every f32 value and checks that each device stream is wrapped in it.")
        impl.symbol("test_seal_bits", file = "tck/conformance.py")
    ]
}

impl.Bind(ref.requirement("FP-AUD-002")) {
    verified_by = [
        impl.symbol("test_render_envelopes", file = "tck/conformance.py")
        impl.file("tck/audio.json", purpose = "Binary32 vectors for both audio levels.")
    ]
}

impl.Bind(ref.requirement("FP-AUD-003")) {
    verified_by = [
        impl.symbol("test_early_return", file = "tck/conformance.py")
        impl.symbol("test_lock_miss", file = "tck/conformance.py")
        impl.symbol("test_lock_miss_after_reopen", file = "tck/conformance.py")
    ]
    unverified = [impl.Gap {reason = "The headless pull detects lock waits but cannot detect file I/O or logging in a device adapter."}]
}

impl.Bind(ref.requirement("FP-AUD-004")) {
    verified_by = [
        impl.symbol("test_stream_sleep", file = "tck/conformance.py")
        impl.symbol("test_event_overflow_is_reported", file = "tck/conformance.py")
        impl.symbol("callback_progress_clears_only_recoverable_errors")
        impl.symbol("overflow_counts_every_dropped_event")
        impl.symbol("pause_right_after_resume_waits_for_the_callback_in_progress")
    ]
    unverified = [impl.Gap {reason = "The TCK drives a virtual output. It cannot suspend or reopen a physical one."}]
}

impl.Bind(ref.requirement("FP-PLAT-002")) {
    verified_by = [impl.file("scripts/check-release-invariants.sh", purpose = "Checks the JNI names, distribution identity, minimum SDK, page alignment, context setup and import guards.")]
}

impl.Bind(ref.requirement("FP-DATA-001")) {
    verified_by = [
        impl.symbol("source_switch_persist_failure_aborts_the_real_fence_without_retargeting_future")
        impl.symbol("set_bars_impl_returns_error_when_library_replacement_fails")
        impl.symbol("set_label_impl_keeps_label_when_mirror_is_unreadable")
    ]
}

impl.Bind(ref.requirement("FP-DATA-002")) {
    verified_by = [
        impl.symbol("test_unsaved_session", file = "tck/conformance.py")
        impl.symbol("test_progress_save_retry", file = "tck/conformance.py")
        impl.symbol("session_retry_saves_latest_live_progress_and_stops_after_success")
        impl.symbol("failed_progress_save_is_retried_until_it_succeeds")
    ]
}

impl.Bind(ref.requirement("FP-DATA-003")) {
    verified_by = [
        impl.symbol("test_migration", file = "tck/conformance.py")
        impl.file("tck/persistence.json", purpose = "Legacy, corrupted and interrupted playback snapshots and expected observations.")
    ]
}

impl.Bind(ref.requirement("FP-DATA-004")) {
    verified_by = [
        impl.symbol("test_conflict", file = "tck/conformance.py")
    ]
}

impl.Bind(ref.requirement("FP-DATA-005")) {
    verified_by = [
        impl.symbol("test_corruption", file = "tck/conformance.py")
        impl.file("src/components/PlaybackRecovery.svelte", purpose = "Displays blocked recovery reason, affected store and supported generations.")
        impl.file("tests/ui/playback-recovery.spec.mjs", purpose = "Verifies blocked recovery UI displays affected store and supported generations.")
    ]
}

impl.Bind(ref.requirement("FP-DATA-006")) {
    verified_by = [
        impl.symbol("test_corrupt_maps", file = "tck/conformance.py")
        impl.symbol("corrupt_manual_maps_leave_tracks_browsable_and_unrelated_edits_writable")
    ]
}

impl.Bind(ref.requirement("FP-DATA-007")) {
    verified_by = [
        impl.symbol("test_interruption", file = "tck/conformance.py")
    ]
}

impl.Bind(ref.requirement("FP-DATA-008")) {
    verified_by = [
        impl.symbol("test_exclusive_lock", file = "tck/conformance.py")
    ]
}

impl.Bind(ref.requirement("FP-DATA-009")) {
    verified_by = [
        impl.symbol("test_feedback", file = "tck/conformance.py")
        impl.symbol("test_feedback_allowlist", file = "tck/conformance.py")
        impl.symbol("test_feedback_missing_defaults", file = "tck/conformance.py")
        impl.symbol("test_feedback_corrupt_sources", file = "tck/conformance.py")
        impl.symbol("test_feedback_write_failure", file = "tck/conformance.py")
        impl.symbol("feedback_zip_defaults_only_missing_files_and_rejects_invalid_sources", file = "player-core/src/store.rs")
        impl.symbol("feedback_zip_write_failure_leaves_no_final_name", file = "player-core/src/store.rs")
    ]
}

impl.Bind(ref.requirement("FP-DATA-020")) {
    verified_by = [
        impl.symbol("test_feedback_unknown_flags", file = "tck/conformance.py")
        impl.symbol("unknown_flag_fields_are_rejected", file = "player-core/src/store.rs")
        impl.symbol("unreadable_flags_file_is_an_error_and_is_never_overwritten")
        impl.symbol("unreadable_dismissed_file_is_an_error_and_is_never_overwritten")
    ]
}

impl.Bind(ref.requirement("FP-DATA-010")) {
    verified_by = [
        impl.symbol("reset_is_consumed_once_and_keeps_manual_edits")
        impl.symbol("test_library_analysis", file = "tck/conformance.py")
    ]
}

impl.Bind(ref.requirement("FP-ORCH-009")) {
    verified_by = [
        impl.symbol("test_progress", file = "tck/conformance.py")
        impl.file("tck/persistence_progress.json", purpose = "Decision vectors derived from the seven progress and recovery proof harnesses.")
        impl.symbol("supply_pop_preserves_unstarted_occurrence_across_restart")
    ]
}

impl.Bind(ref.requirement("FP-ORCH-002")) {
    verified_by = [
        impl.symbol("test_control_trace", file = "tck/conformance.py")
        impl.symbol("simulate", file = "tck/dst.py", purpose = "Checks every snapshot of seeded random runs.")
    ]
    unverified = [impl.Gap {reason = "The wire delivers one command at a time, so the TCK cannot interleave commands with callbacks in progress."}]
}

impl.Bind(ref.requirement("FP-ORCH-001")) {
    verified_by = [
        impl.symbol("test_phase", file = "tck/conformance.py")
        impl.file("verification/transport_phase/TransportPhaseTrace.tla", purpose = "Replays recorded commands and snapshots on the model.")
    ]
}

impl.Bind(ref.requirement("FP-ORCH-003")) {
    verified_by = [
        impl.symbol("test_event_overflow_keeps_state", file = "tck/conformance.py")
    ]
}

impl.Bind(ref.requirement("FP-ORCH-004")) {
    verified_by = [
        impl.symbol("test_transport", file = "tck/conformance.py")
    ]
}

impl.Bind(ref.requirement("FP-ORCH-005")) {
    verified_by = [
        impl.symbol("test_manual_next", file = "tck/conformance.py")
        impl.symbol("test_manual_next_while_paused", file = "tck/conformance.py")
        impl.symbol("test_manual_next_without_output", file = "tck/conformance.py")
        impl.file("verification/manual_next/ManualNextPortTrace.tla", purpose = "Replays recorded commands and snapshots on the model.")
    ]
}

impl.Bind(ref.requirement("FP-ORCH-006")) {
    verified_by = [
        impl.symbol("test_audition", file = "tck/conformance.py")
        impl.file("verification/audition/AuditionTrace.tla", purpose = "Replays recorded commands and snapshots on the model.")
    ]
}

impl.Bind(ref.requirement("FP-ORCH-007")) {
    verified_by = [
        impl.symbol("test_return_from_audition", file = "tck/conformance.py")
    ]
}

impl.Bind(ref.requirement("FP-ORCH-008")) {
    verified_by = [
        impl.symbol("test_source_switch", file = "tck/conformance.py")
        impl.symbol("Oracle.check", file = "tck/dst.py", purpose = "Checks the four source-switch rules after every step of a random run.")
        impl.file("verification/source_switch/SourceSwitchTrace.tla", purpose = "Replays recorded commands and snapshots on the model.")
    ]
}

impl.Bind(ref.requirement("FP-ORCH-010")) {
    verified_by = [
        impl.symbol("test_interruption_resume", file = "tck/conformance.py")
        impl.symbol("test_removed_output_cancels_resume", file = "tck/conformance.py")
        impl.file("verification/audio_focus/AudioFocusPortTrace.tla", purpose = "Replays recorded commands and snapshots on the model.")
    ]
}

impl.Bind(ref.requirement("FP-ORCH-011")) {
    verified_by = [
        impl.symbol("test_interruption_stops_audition", file = "tck/conformance.py")
    ]
}

impl.Bind(ref.requirement("FP-ORCH-012")) {
    verified_by = [
        impl.symbol("test_output_recovery", file = "tck/conformance.py")
        impl.symbol("test_dormant_error_recovers", file = "tck/conformance.py")
        impl.symbol("test_resume_failed_recovers", file = "tck/conformance.py")
        impl.file("verification/stream_sleep/StreamSleepPortTrace.tla", purpose = "Replays recorded commands and snapshots on the model.")
    ]
}

impl.Bind(ref.requirement("FP-ORCH-013")) {
    verified_by = [
        impl.symbol("test_library_scan", file = "tck/conformance.py")
        impl.symbol("empty_folder_establishes_a_baseline_before_the_first_arrival")
        impl.symbol("unresolved_file_keeps_baseline_pending_until_a_complete_retry")
        impl.file("verification/library_list/LibraryListPortTrace.tla", purpose = "Checks scan identity and baseline observations against the port model.")
    ]
}

impl.Bind(ref.requirement("FP-ORCH-014")) {
    verified_by = [
        impl.symbol("test_library_edits", file = "tck/conformance.py")
        impl.symbol("scan_revalidates_rows_when_an_edit_commits_after_hashing")
        impl.symbol("only_successful_edits_supersede_their_own_rows")
        impl.symbol("Oracle.check", file = "tck/dst.py", purpose = "Checks revisions and preserved edits after each simulated command.")
        impl.file("verification/library_list/LibraryListPort.tla", purpose = "Checks saved edits during overlapping scans, batch updates and undo.")
        impl.file("src/lib/library-races.test.mjs", purpose = "Delivers stale IPC replies to the real library store.")
    ]
}

impl.Bind(ref.requirement("FP-ORCH-015")) {
    verified_by = [
        impl.symbol("test_library_analysis", file = "tck/conformance.py")
        impl.symbol("a_track_that_stays_unanalyzed_is_tried_once_per_rescan")
        impl.symbol("next_waits_for_every_analysis_claim")
        impl.file("verification/library_list/LibraryListPortTrace.tla", purpose = "Checks attempts, claims and observed failures against the port model.")
    ]
}

impl.Bind(ref.requirement("FP-ORCH-016")) {
    verified_by = [
        impl.symbol("test_history_heard", file = "tck/conformance.py")
        impl.symbol("Oracle.check", file = "tck/dst.py", purpose = "Checks that an audition does not record a play.")
    ]
}

impl.Bind(ref.requirement("FP-ORCH-017")) {
    verified_by = [
        impl.symbol("test_now_playing_projection", file = "tck/conformance.py")
        impl.symbol("test_now_playing_metadata", file = "tck/conformance.py")
        impl.symbol("Oracle.check", file = "tck/dst.py", purpose = "Compares the response with the snapshot after each step of a random run.")
        impl.symbol("now_playing_is_empty_while_an_audition_is_prepared_or_plays")
        impl.symbol("now_playing_never_shows_the_audition_track_between_two_states", purpose = "Observes from a second thread while auditions begin and end.")
        impl.symbol("the_observed_track_decides_which_tags_are_read")
    ]
    unverified = [impl.Gap {reason = "No test reads the Android notification, which takes its track from the same observation."}]
}

impl.Bind(ref.requirement("FP-ORCH-018")) {
    verified_by = [
        impl.symbol("test_labeling_start", file = "tck/conformance.py")
        impl.symbol("test_labeling_change", file = "tck/conformance.py")
        impl.symbol("labeling_mode_is_fixed_at_the_start")
        impl.symbol("labeling_mode_stays_off_where_it_is_not_available")
        impl.symbol("player_state_shows_the_labeling_mode_of_the_created_engine", purpose = "Restores the saved setting, creates an engine as the app does, without an output device, and compares how much of a track it plays.")
    ]
}

impl.Bind(ref.requirement("FP-DATA-016")) {
    verified_by = [
        impl.symbol("test_history_saturation", file = "tck/conformance.py")
        impl.symbol("record_play_saturates_and_replaces_the_timestamp")
        impl.symbol("one_sided_history_failure_keeps_the_log_and_reports_both")
    ]
}

impl.Bind(ref.requirement("FP-DATA-017")) {
    verified_by = [
        impl.symbol("test_history_remove_duplicate", file = "tck/conformance.py")
        impl.symbol("test_history_clear_arrivals", file = "tck/conformance.py")
        impl.symbol("clear_play_counts_folds_played_keeps_unplayed_stamp_and_keeps_play_log")
        impl.symbol("a_failed_index_save_keeps_the_counts")
        impl.symbol("Oracle.check", file = "tck/dst.py", purpose = "Checks that a clear leaves the other store as it was.")
        impl.symbol("remove_play_log_entry_rejects_duplicate_timestamp_for_different_tracks_without_rewrite")
    ]
}

impl.Bind(ref.requirement("FP-DATA-018")) {
    verified_by = [
        impl.symbol("test_history_truncated_append", file = "tck/conformance.py")
        impl.symbol("test_history_compact_unreadable", file = "tck/conformance.py")
        impl.symbol("play_log_rewrites_keep_unreadable_lines")
        impl.symbol("append_play_log_after_a_truncated_line_keeps_the_new_entry")
    ]
}

impl.Bind(ref.requirement("FP-DATA-021")) {
    verified_by = [
        impl.symbol("test_import_same_name", file = "tck/conformance.py")
        impl.symbol("test_import_no_overwrite", file = "tck/conformance.py")
        impl.symbol("test_import_unsupported", file = "tck/conformance.py")
        impl.symbol("test_import_sanitize", file = "tck/conformance.py")
        impl.symbol("classify_import_avoids_overwriting_an_existing_file", file = "player-core/src/import_core.rs")
        impl.symbol("same_content_is_numbered_instead_of_deduplicated")
        impl.symbol("Oracle.check", file = "tck/dst_import.py", purpose = "Checks that a random share never replaces a music file.")
    ]
}

impl.Bind(ref.requirement("FP-DATA-022")) {
    verified_by = [
        impl.symbol("test_import_part_in_flight", file = "tck/conformance.py")
        impl.symbol("test_import_part_idle", file = "tck/conformance.py")
        impl.symbol("test_import_legacy", file = "tck/conformance.py")
        impl.symbol("test_import_read_dir_fail", file = "tck/conformance.py")
        impl.symbol("a_part_is_removed_only_when_no_copy_runs_after_it_was_listed", file = "player-core/src/import_core.rs")
        impl.symbol("a_failed_directory_read_keeps_the_staged_original")
        impl.symbol("staged_files_with_the_same_display_name_are_all_imported", file = "player-core/src/import_core.rs")
    ]
}

impl.Bind(ref.requirement("FP-DATA-019")) {
    verified_by = [
        impl.symbol("test_history_partial_save", file = "tck/conformance.py")
        impl.symbol("test_history_contend", file = "tck/conformance.py")
        impl.symbol("record_heard_advances_revision_when_only_the_log_saves")
        impl.symbol("a_held_lock_refuses_the_write_and_keeps_originals")
        impl.symbol("a_held_lock_refuses_every_change")
        impl.symbol("a_play_of_another_process_cannot_slip_into_a_clear")
        impl.symbol("Oracle.check", file = "tck/dst.py", purpose = "Checks revision and contention after each simulated command.")
    ]
}

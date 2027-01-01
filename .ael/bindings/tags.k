import ael.impl
import ael.ref

impl.Bind(ref.component("tag_store")) {owns = [impl.glob("player-core/src/tag_core/store.rs"), impl.glob("player-core/src/ports/driven/tag_store.rs")]}
impl.Bind(ref.component("tag_service")) {owns = [impl.glob("player-core/src/tag_core.rs"), impl.glob("player-core/src/tag_core/year.rs")]}

impl.Bind(ref.requirement("FP-DATA-011")) {
    verified_by = [
        impl.symbol("test_tag_identity", file = "tck/conformance.py")
        impl.symbol("normalization_and_validation")
    ]
}

impl.Bind(ref.requirement("FP-DATA-012")) {
    verified_by = [
        impl.symbol("test_automatic_year", file = "tck/conformance.py")
        impl.symbol("priority_and_protections_apply_to_release_fallback")
        impl.symbol("strict_year_syntax_rejects_id3_partial_dates_and_bad_calendar_dates")
    ]
}

impl.Bind(ref.requirement("FP-DATA-013")) {
    verified_by = [
        impl.symbol("test_effective_tags", file = "tck/conformance.py")
        impl.symbol("auto_tags_count_toward_the_effective_limit")
        impl.symbol("Oracle.check", file = "tck/dst_tags.py", purpose = "Compares every shown track with the rules after each step of a random run.")
    ]
}

impl.Bind(ref.requirement("FP-DATA-014")) {
    verified_by = [
        impl.symbol("test_tag_batch", file = "tck/conformance.py")
        impl.symbol("test_concurrent_tag_edits", file = "tck/conformance.py")
        impl.symbol("test_tag_save_failure", file = "tck/conformance.py")
        impl.symbol("Oracle.check", file = "tck/dst_tags.py", purpose = "Checks the error, the counts and the saved file of every random edit.")
    ]
}

impl.Bind(ref.requirement("FP-DATA-015")) {
    verified_by = [
        impl.symbol("test_tag_migration", file = "tck/conformance.py")
        impl.symbol("test_unreadable_tags", file = "tck/conformance.py")
        impl.symbol("a_failed_v1_backup_leaves_no_partial_copy_and_the_save_can_be_repeated")
    ]
}

impl.Bind(ref.component("tag_store").operation("load")) {
    code = [impl.symbol("TrackTagsStore::load_with")]
    verified_by = [
        impl.symbol("round_trip_corrupt_and_schema_are_fail_closed", purpose = "Compares the bytes of a damaged or unknown file before and after loading.")
        impl.symbol("v1_genre_and_custom_become_one_tag_and_the_original_is_kept", purpose = "Converts both kinds and checks that loading does not rewrite the file.")
        impl.symbol("a_v1_tag_without_a_known_kind_is_corrupt")
        impl.symbol("read_io_error_stays_read_only")
        impl.symbol("damaged_store_keeps_embedded_reading_but_rejects_edit")
    ]
}

impl.Bind(ref.component("tag_store").operation("apply_patch")) {
    code = [impl.symbol("TrackTagsStore::apply_patch_with_auto")]
    verified_by = [
        impl.symbol("year_and_batch_patch_are_atomic", purpose = "Counts one write for a batch and none for a rejected or empty edit.")
        impl.symbol("a_different_v1_backup_is_never_overwritten")
        impl.symbol("concurrent_edit_conflicts_instead_of_losing_the_first_write")
        impl.symbol("a_leftover_lock_refuses_the_edit_as_busy_and_is_not_deleted")
    ]
}

impl.Bind(ref.component("tag_service").operation("update_track_tags")) {
    code = [impl.symbol("TagService::update"), impl.symbol("store_error")]
    verified_by = [
        impl.symbol("source_replacement_missing_and_wrong_identity_refuse_entire_batch")
        impl.symbol("touched_source_with_same_content_can_still_be_edited")
        impl.symbol("automatic_changes_invalidate_revision_and_no_op_does_not")
        impl.symbol("duplicate_paths_share_one_transaction_and_all_displays")
    ]
}

impl.Bind(ref.invariant("tag_batch_is_atomic")) {
    verified_by = [
        impl.symbol("source_replacement_missing_and_wrong_identity_refuse_entire_batch", purpose = "Adds one missing target to a valid batch and expects no file.")
        impl.symbol("apply_patch_persistence_failure_keeps_disk_snapshot_and_revision", purpose = "Fails the write at three stages and compares the file bytes.")
    ]
}

impl.Bind(ref.invariant("manual_tags_survive")) {
    verified_by = [
        impl.symbol("round_trip_corrupt_and_schema_are_fail_closed", purpose = "Compares the bytes of a damaged or unknown file before and after loading.")
        impl.symbol("unknown_schema_is_distinguished_before_decoding_its_future_shape", purpose = "Refuses an edit to an unknown schema and compares the bytes.")
        impl.symbol("a_different_v1_backup_is_never_overwritten")
        impl.symbol("cache_cleanup_leaves_the_manual_tag_file_unchanged", purpose = "Resets the analysis cache and compares the bytes of the tag file.")
    ]
}

impl.Bind(ref.invariant("tag_edits_leave_audio_unchanged")) {
    verified_by = [impl.symbol("edits_survive_scan_restart_and_leave_sources_and_other_data_unchanged", purpose = "Compares the bytes and modification time of the source file.")]
}

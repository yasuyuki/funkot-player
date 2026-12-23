import ael
import ael.impl
import ael.ref

ael.Component("tag_store") {
    title = "Manual tag store"
    statement = "Stores the production years, added tags and excluded tags that the user chose for each track."
    forbids = [
        ael.Forbid(ref.component("native_player")) {reason = "A tag edit must not take playback, queue or cache locks."}
        ael.Forbid(ref.component("tag_service")) {reason = "The store does not know the library. The service passes it content hashes and automatic tags."}
    ]
    preserves = [ref.invariant("manual_tags_survive"), ref.invariant("tag_batch_is_atomic")]
}

ael.Component("tag_service") {
    title = "Tag service"
    statement = "Combines the committed library with manual tags and checks each edit against that library."
    uses = [
        ael.Use(ref.component("tag_store")) {purpose = "Reads and saves manual tags."}
        ael.Use(ref.component("native_player")) {purpose = "Reads the hash index and embedded metadata. The service never takes playback locks or the scan lock."}
    ]
    preserves = [ref.invariant("tag_batch_is_atomic"), ref.invariant("tag_edits_leave_audio_unchanged")]
}

impl.Bind(ref.component("tag_store")) {owns = [impl.glob("src-tauri/src/track_tags.rs")]}
impl.Bind(ref.component("tag_service")) {owns = [impl.glob("src-tauri/src/tag_service.rs")]}

ael.State(ref.component("tag_store"), "track_tags_json") {
    form = "store"
    persistence = "disk"
    access = "owner_only"
    title = "track-tags.json"
    statement = "Schema 2 stores one manual record per content hash, with each tag stored as its value."
    description = """Identical copies and renamed files share one record.
An external change to embedded metadata can change the hash. Manual tags do not move to the new hash.
While an edit runs, track-tags.lock serializes the read, change and write across processes."""
    preserves = [ref.invariant("manual_tags_survive")]
}

ael.Operation(ref.component("tag_store"), "load") {
    title = "Load manual tags"
    statement = "Reads schema 2, or converts schema 1 in memory without rewriting the file."
    description = """Conversion turns the genre and custom kinds into the same tag.
When an addition and a suppression of one track meet on one value, the addition stays, because schema 1 already showed it that way."""
    reads = [ref.component("tag_store").state("track_tags_json")]
    errors = {
        corrupt = "The file stays unchanged and edits stop. Automatic metadata stays visible."
        unsupported_schema = "The file stays unchanged and edits stop. Automatic metadata stays visible."
        io_error = "Edits stop. Automatic metadata stays visible."
    }
    preserves = [ref.invariant("manual_tags_survive")]
}

impl.Bind(ref.component("tag_store").operation("load")) {
    code = [impl.symbol("TrackTagsStore::load")]
    verified_by = [
        impl.symbol("round_trip_corrupt_and_schema_are_fail_closed", purpose = "Compares the bytes of a damaged or unknown file before and after loading.")
        impl.symbol("v1_genre_and_custom_become_one_tag_and_the_original_is_kept", purpose = "Converts both kinds and checks that loading does not rewrite the file.")
        impl.symbol("a_v1_tag_without_a_known_kind_is_corrupt")
        impl.symbol("read_io_error_stays_read_only")
        impl.symbol("damaged_store_keeps_embedded_reading_but_rejects_edit")
    ]
}

ael.Operation(ref.component("tag_store"), "apply_patch") {
    title = "Save a manual edit"
    statement = "Writes one edit for all requested content hashes, or leaves the stored file unchanged."
    description = """An edit that changes nothing does not rewrite the file or increment its generation.
The first save after a schema 1 conversion keeps the original bytes as track-tags.v1.json and then writes schema 2."""
    reads = [ref.component("tag_store").state("track_tags_json")]
    writes = [ref.component("tag_store").state("track_tags_json")]
    errors = {
        backup_differs = "When a different track-tags.v1.json exists, the save fails and neither file changes."
        busy = "Another process holds track-tags.lock, or a crashed process left it behind."
        write_failed = "The previous file and revision stay in force."
    }
    preserves = [ref.invariant("manual_tags_survive"), ref.invariant("tag_batch_is_atomic")]
}

impl.Bind(ref.component("tag_store").operation("apply_patch")) {
    code = [impl.symbol("TrackTagsStore::apply_patch_with_auto")]
    verified_by = [
        impl.symbol("year_and_batch_patch_are_atomic", purpose = "Counts one write for a batch and none for a rejected or empty edit.")
        impl.symbol("a_different_v1_backup_is_never_overwritten")
        impl.symbol("concurrent_edit_conflicts_instead_of_losing_the_first_write")
    ]
    unverified = [impl.Gap {reason = "No test leaves track-tags.lock behind and expects busy."}]
}

ael.Operation(ref.component("tag_service"), "update_track_tags") {
    title = "Update track tags"
    statement = "Checks every target against the committed library, then saves the patch for their content hashes."
    description = """Add and remove are patches, not replacements. An omitted year means no change, auto removes the manual override, and unset suppresses the automatic year.
A file whose modification time or size no longer matches the library is rehashed. A copy or sync that keeps the content can still be edited, and a replaced file is refused.
Paths with the same hash share one manual record. changed and no_op count unique content hashes, not displayed paths."""
    calls = [ref.component("tag_store").operation("apply_patch")]
    pre = ["The caller sends the revision from its latest tag list and the expected hash of every target."]
    errors = {
        invalid_input = "The patch or target list is not valid."
        identity_unavailable = "The library is not ready, or a target has no resolved content hash in it."
        identity_changed = "A target's content no longer has the expected hash."
        stale_revision = "The library, the current year or the manual tags changed after the caller's list."
        store_read_only = "The manual tag file is damaged, unreadable or has an unknown schema."
        persist_failed = "The save failed."
        busy = "Another edit holds the store."
    }
    preserves = [ref.invariant("tag_batch_is_atomic"), ref.invariant("tag_edits_leave_audio_unchanged")]
}

impl.Bind(ref.component("tag_service").operation("update_track_tags")) {
    code = [impl.symbol("update", file = "src-tauri/src/tag_service.rs"), impl.symbol("store_error")]
    verified_by = [
        impl.symbol("source_replacement_missing_and_wrong_identity_refuse_entire_batch")
        impl.symbol("touched_source_with_same_content_can_still_be_edited")
        impl.symbol("automatic_changes_invalidate_revision_and_no_op_does_not")
        impl.symbol("duplicate_paths_share_one_transaction_and_all_displays")
    ]
}

ael.Invariant("tag_batch_is_atomic") {
    category = "consistency"
    title = "All targets or none"
    statement = "An edit that returns an error changes no target."
    scope = [ref.component("tag_store"), ref.component("tag_service")]
}

impl.Bind(ref.invariant("tag_batch_is_atomic")) {
    verified_by = [
        impl.symbol("source_replacement_missing_and_wrong_identity_refuse_entire_batch", purpose = "Adds one missing target to a valid batch and expects no file.")
        impl.symbol("apply_patch_persistence_failure_keeps_disk_snapshot_and_revision", purpose = "Fails the write at three stages and compares the file bytes.")
    ]
}

ael.Invariant("manual_tags_survive") {
    title = "Manual tags survive"
    statement = "The player never replaces manual tags that it cannot read with empty data."
    description = """track-tags.json is user data. Cache cleanup and reanalysis cannot regenerate it and must leave it in place."""
    scope = [ref.component("tag_store")]
}

impl.Bind(ref.invariant("manual_tags_survive")) {
    verified_by = [
        impl.symbol("round_trip_corrupt_and_schema_are_fail_closed", purpose = "Compares the bytes of a damaged or unknown file before and after loading.")
        impl.symbol("unknown_schema_is_distinguished_before_decoding_its_future_shape", purpose = "Refuses an edit to an unknown schema and compares the bytes.")
        impl.symbol("a_different_v1_backup_is_never_overwritten")
    ]
    unverified = [impl.Gap {reason = "No test runs cache cleanup beside a manual tag file."}]
}

ael.Invariant("tag_edits_leave_audio_unchanged") {
    title = "Audio files stay unchanged"
    statement = "Reading or editing tags never writes to a music file."
    scope = [ref.component("tag_service")]
}

impl.Bind(ref.invariant("tag_edits_leave_audio_unchanged")) {
    verified_by = [impl.symbol("edits_survive_scan_restart_and_leave_sources_and_other_data_unchanged", purpose = "Compares the bytes and modification time of the source file.")]
}

ael.Decision("tags_are_a_year_or_a_name") {
    title = "Tags are a year or a name"
    statement = "A tag is either the production year or a free-form name, and the player adds no further kinds."
    description = """An embedded genre and a name that the user typed are the same tag.
A new grouping such as mood, BPM band or label is expressed as names.
An older player reads the current store as an unsupported schema and stays read-only.
Library designs that show genre as its own facet follow this decision when they are adopted."""
    rationale = """Genre and custom tags were both sets of free-form names with no structural difference.
The year stays separate because a track has exactly one, with an automatic, fixed or fixed-unset state and embedded candidates to resolve. No other tag has that shape."""
    governs = [ref.component("tag_store"), ref.component("tag_service")]
    rejected_alternatives = {
        separate_genre_and_custom = "genre:Pop from the file and custom:Pop from the user became two filter conditions with the same label."
    }
}

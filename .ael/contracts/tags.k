import ael
import ael.ref
import ext

ext.PermanentRequirement("FP-DATA-011") {
    title = "Tag identity"
    statement = "A tag is either the production year or a name, and names that differ only in surrounding white space, Unicode composition or ASCII case are one tag."
    description = """A name is trimmed and saved in NFC. An empty name, a control character and more than 128 Unicode scalar values are refused.
A year is a number from 1000 to 9999. The name 2024 is not a year."""
}

ext.PermanentRequirement("FP-DATA-012") {
    title = "Automatic year"
    statement = "The automatic year comes only from the best kind of date in the file: recording, then general, then release."
    description = """It is used when its dates are valid, name one year that is not after the current one, and come from the current extraction.
Otherwise the player shows whether the year is missing, invalid, conflicting or in the future, and a lower kind never hides that. An original release date is never used."""
}

ext.PermanentRequirement("FP-DATA-013") {
    title = "Effective tags"
    statement = "A track shows the embedded tags that the user did not exclude together with the tags that the user added."
    description = """The player tells whether a tag is embedded, added or both, and shows the spelling that the user typed.
Removing a tag excludes it in later scans too, until the user adds it again. A year that the user set or hid replaces the automatic one.
A track has at most 128 names, and an edit that would exceed the limit is refused. When a file alone exceeds it, only the added names show."""
}

ext.PermanentRequirement("FP-DATA-014") {
    title = "Tag edits"
    statement = "A tag edit changes every target or none, and never writes to a music file."
    description = """Every target must still have the content that the user saw. Files with the same content share one record.
An edit that changes nothing is not saved. An edit based on an outdated list, or made while another process holds the tags, is refused and loses no other edit."""
}

ext.PermanentRequirement("FP-DATA-015") {
    title = "Manual tag protection"
    statement = "Manual tags that the player cannot read stay unchanged and refuse edits, while embedded tags stay visible."
    description = """Schema 1 is converted in memory. The first save that changes something keeps the original as track-tags.v1.json before it writes schema 2.
An identical copy serves again. A different one is never overwritten, and the save fails."""
}

ael.Component("tag_store") {
    title = "Manual tag store"
    statement = "Stores the production years, added tags and excluded tags that the user chose for each track."
    description = "A tag edit never takes playback, queue or cache locks."
    forbids = [
        ael.Forbid(ref.component("tag_service")) {reason = "The store does not know the library. The service passes it content hashes and automatic tags."}
    ]
    satisfies = [ref.requirement("FP-DATA-011"), ref.requirement("FP-DATA-014"), ref.requirement("FP-DATA-015")]
    preserves = [ref.invariant("manual_tags_survive"), ref.invariant("tag_batch_is_atomic")]
}

ael.Component("tag_service") {
    title = "Tag service"
    statement = "Combines the committed index with manual tags and checks each edit against that index."
    description = """The committed index is an input: each file's path, content hash and embedded metadata, as published by the last finished scan.
The service never starts a scan, and never takes playback locks or the scan lock. The current year is an input too."""
    uses = [
        ael.Use(ref.component("tag_store")) {purpose = "Reads and saves manual tags."}
    ]
    satisfies = [ref.requirement("FP-DATA-012"), ref.requirement("FP-DATA-013"), ref.requirement("FP-DATA-014")]
    preserves = [ref.invariant("tag_batch_is_atomic"), ref.invariant("tag_edits_leave_audio_unchanged")]
}

ael.State(ref.component("tag_store"), "track_tags_json") {
    form = "store"
    persistence = "disk"
    access = "owner_only"
    title = "track-tags.json"
    statement = "Schema 2 stores one manual record per content hash, with each tag stored as its value."
    description = """spec/schemas/track-tags.schema.json defines the format. Identical copies and renamed files share one record.
An external change to embedded metadata can change the hash. Manual tags do not move to the new hash.
One exclusive section covers the read, the revision check, the copy of schema 1 and the replacement. Each implementation chooses how to lock."""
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

ael.Operation(ref.component("tag_store"), "apply_patch") {
    title = "Save a manual edit"
    statement = "Writes one edit for all requested content hashes, or leaves the stored file unchanged."
    description = """An edit that changes nothing does not rewrite the file or increment its generation.
The first save after a schema 1 conversion keeps the original bytes as track-tags.v1.json and then writes schema 2."""
    reads = [ref.component("tag_store").state("track_tags_json")]
    writes = [ref.component("tag_store").state("track_tags_json")]
    errors = {
        backup_differs = "When a different track-tags.v1.json exists, the save fails and neither file changes."
        busy = "Another process holds the tags, or a crashed process left its lock behind."
        write_failed = "The previous file and revision stay in force."
    }
    preserves = [ref.invariant("manual_tags_survive"), ref.invariant("tag_batch_is_atomic")]
}

ael.Operation(ref.component("tag_service"), "update_track_tags") {
    title = "Update track tags"
    statement = "Checks every target against the committed index, then saves the patch for their content hashes."
    description = """Add and remove are patches, not replacements. An omitted year means no change, auto removes the manual override, and unset suppresses the automatic year.
A file whose modification time or size no longer matches the index is rehashed. A copy or sync that keeps the content can still be edited, and a replaced file is refused.
Paths with the same hash share one manual record. changed and no_op count unique content hashes, not displayed paths."""
    calls = [ref.component("tag_store").operation("apply_patch")]
    pre = ["The caller sends the revision from its latest tag list and the expected hash of every target."]
    errors = {
        invalid_input = "The patch or target list is not valid."
        identity_unavailable = "No index is committed yet, or a target has no resolved content hash in it."
        identity_changed = "A target's content no longer has the expected hash."
        stale_revision = "The index, the current year or the manual tags changed after the caller's list."
        store_read_only = "The manual tag file is damaged, unreadable or has an unknown schema."
        persist_failed = "The save failed."
        busy = "Another edit holds the store."
    }
    preserves = [ref.invariant("tag_batch_is_atomic"), ref.invariant("tag_edits_leave_audio_unchanged")]
}

ael.Invariant("tag_batch_is_atomic") {
    category = "consistency"
    title = "All targets or none"
    statement = "An edit that returns an error changes no target."
    scope = [ref.component("tag_store"), ref.component("tag_service")]
}

ael.Invariant("manual_tags_survive") {
    title = "Manual tags survive"
    statement = "The player never replaces manual tags that it cannot read with empty data."
    description = """track-tags.json is user data. Cache cleanup and reanalysis cannot regenerate it and must leave it in place."""
    scope = [ref.component("tag_store")]
}

ael.Invariant("tag_edits_leave_audio_unchanged") {
    title = "Audio files stay unchanged"
    statement = "Reading or editing tags never writes to a music file."
    scope = [ref.component("tag_service")]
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

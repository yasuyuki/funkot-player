import ext

ext.PermanentRequirement("FP-DATA-001") {
    title = "Saved edits"
    statement = "An edit by the user takes effect only after it is saved, and a failed save leaves the previous state in force."
    description = "This covers playlists, the playback source, corrections and labels."
}

ext.PermanentRequirement("FP-DATA-002") {
    title = "Unsaved progress"
    statement = "When saving playback progress or a pause fails, sound continues, the failure is observable and the save is tried again."
}

ext.PermanentRequirement("FP-DATA-003") {
    title = "One-generation migration"
    statement = "The player converts data from the previous schema generation and keeps the original bytes unchanged."
    description = """Data under a new file name is written when it is first read, and the old files stay in place.
Data under the same file name is converted in memory. Its original is backed up at the first save, and a different existing backup is never overwritten.
The player neither writes two generations, converts backwards nor chains conversions."""
}

ext.PermanentRequirement("FP-DATA-004") {
    title = "Conflicting sources"
    statement = "When older files disagree about the playback order, nothing is written until the user chooses one of them."
    description = "A recovery token is valid only for the conflicting originals it identifies. A stale choice leaves them unchanged."
}

ext.PermanentRequirement("FP-DATA-005") {
    title = "Unreadable data"
    statement = "Data that is damaged, unreadable or of an unsupported generation stays unchanged, and the player reports the reason."
    description = "The report names the affected store and supported generations. The player refuses writes to that store and never replaces its data with empty data."
}

ext.PermanentRequirement("FP-DATA-006") {
    title = "Limited degradation"
    statement = "When library.json or labels.json is unreadable, startup, playback and browsing continue and only edits to that store are refused."
}

ext.PermanentRequirement("FP-DATA-007") {
    title = "Atomic replacement"
    statement = "After a failed write or a crash at any point, the next start reads either the complete old data or the complete new data."
}

ext.PermanentRequirement("FP-DATA-008") {
    title = "Exclusive access"
    statement = "A second process that opens the same data is refused, and a leftover lock is never deleted without asking the user."
}

ext.PermanentRequirement("FP-DATA-009") {
    title = "Feedback export"
    description = """Validate library.json, labels.json and flags.json before writing the archive. Only absent maps count as empty.
The archive contains library.json, flags.json and metadata, and never labels.json.
library.json carries the Funkot verdict of each corrected track, including a manual funkot override.
The archive is written atomically, and a failed write leaves no file under the final name."""
    statement = "The feedback export fails with a reason when one of its source files is unreadable, and never exports empty data instead."
}

ext.PermanentRequirement("FP-DATA-020") {
    title = "Flags and dismissed maps"
    statement = "flags.json and dismissed.json that are damaged, unreadable or of an unknown shape stay unchanged, and writes to that store are refused."
    description = "A TransitionFlag with an unknown field is unreadable. Only an absent file counts as empty. The original bytes are never replaced with empty data."
}

ext.PermanentRequirement("FP-DATA-010") {
    title = "Analysis reset"
    statement = "Resetting the analysis removes automatic results only, and keeps manual corrections and the record of new arrivals."
}

ext.PermanentRequirement("FP-DATA-016") {
    title = "Play counts"
    statement = "Each heard play adds one to the count of that track, stops at the maximum, and replaces the last play time."
    description = "history.json and play-log.jsonl are local state. They are not migrated. An unreadable store stays unchanged and refuses writes."
}

ext.PermanentRequirement("FP-DATA-017") {
    title = "Independent history clears"
    statement = "Clearing the play log, every count, or one track's count leaves the other history store as it was, and a cleared play does not become a new arrival again."
    description = "Removing a log row whose time appears twice changes nothing. A clear saves the record of new arrivals before the counts, so a failed save keeps the counts. The log is shown newest first, at most 5,000 rows. Counts are shown by last play, then title, then hash."
}

ext.PermanentRequirement("FP-DATA-018") {
    title = "Play log retention"
    statement = "When the play log exceeds 1,000,000 bytes, the newest 5,000 readable rows are kept by copying the original bytes, including unreadable lines among them."
    description = "A truncated last line is closed with a newline before the next append. An unreadable line is skipped with a warning in the app log. A failed read never rewrites the log."
}

ext.PermanentRequirement("FP-DATA-019") {
    title = "Partial history save"
    statement = "When only the log or only the counts can be saved, playback continues, the successful side is kept, the failure is written to the app log, and the history revision advances."
    description = """Recording a play returns one result for each side. A failure appears only in the app log, not in the player state. When neither side is saved, the revision stays.
One history lock covers each recorded play, clear, removal and compaction from the first read to the last write. A second process that cannot take it is refused as busy and leaves both originals unchanged. The audio callback never reads or writes these files."""
}

ext.PermanentRequirement("FP-DATA-021") {
    title = "Share import"
    statement = "A shared audio file is copied into the music folder under a sanitized name, a colliding name is numbered (2), (3) and so on, and an existing file is never replaced."
    description = """The accepted extensions are wav, mp3, flac, m4a and ogg, ignoring case. A name loses /, \\, a . or .. component and leading dots. An unsupported extension is skipped. Sharing the same bytes again still numbers a collision; content is not used to drop a file."""
}

ext.PermanentRequirement("FP-DATA-022") {
    title = "Import staging"
    statement = "Each shared file is staged in its own directory, a leftover .part is removed only when no copy is running, and a failed listing leaves the original files unchanged."
    description = """A completed share is <id>/<name>. A copy still writing is <id>.part/<name>. A flat file left by an earlier version is imported under its own name. The in-flight count is read before the staging directory is listed, and again before a .part is removed. A listing or copy-status error keeps the .part. Counts report tracks, skipped, failed and in_flight."""
}

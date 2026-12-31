import ael.impl
import ael.ref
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
}

ext.PermanentRequirement("FP-DATA-005") {
    title = "Unreadable data"
    statement = "Data that is damaged, unreadable or of an unsupported generation stays unchanged, and the player reports the reason."
    description = "The report names the supported generations. The player never replaces such data with empty data."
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
    statement = "The feedback export fails with a reason when one of its source files is unreadable, and never exports empty data instead."
}

ext.PermanentRequirement("FP-DATA-010") {
    title = "Analysis reset"
    statement = "Resetting the analysis removes automatic results only, and keeps manual corrections and the record of new arrivals."
}

persistence_gaps = [impl.Bind(ref.requirement(r)) {
    unverified = [impl.Gap {reason = "The TCK has no persistence commands or fixtures, so it cannot detect a violation."}]
} for r in [
    "FP-DATA-001", "FP-DATA-002", "FP-DATA-003", "FP-DATA-004", "FP-DATA-005"
    "FP-DATA-006", "FP-DATA-007", "FP-DATA-008", "FP-DATA-009", "FP-DATA-010"
]]

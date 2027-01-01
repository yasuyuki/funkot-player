import ext

ext.PermanentRequirement("FP-ORCH-001") {
    title = "Playback state and phase"
    statement = "User intent, sound supply, output state and audition state are separate, and the visible phase is derived from them."
    description = """The user's intent is to play, paused by the user, paused by an interruption, or ended.
The output is running, dormant, reopening or lost.
The phase is idle, starting, playing, paused, stalled, failed or disconnected.
A dormant output saves power. It never appears as a state of its own to the user."""
}

ext.PermanentRequirement("FP-ORCH-002") {
    title = "Ordered observation"
    statement = "An observer receives one consistent snapshot, then every meaningful event in the order in which it happened."
    description = "Position updates may be merged. No snapshot combines values from two different moments."
}

ext.PermanentRequirement("FP-ORCH-003") {
    title = "Event loss"
    statement = "When events overflow, the observer learns that some are missing and the player state stays consistent."
    description = "After a lost track change, the displayed item catches up to the item that plays."
}

ext.PermanentRequirement("FP-ORCH-004") {
    title = "Play and pause"
    statement = "Play, pause, resume and toggle name their origin, and an accepted command that changes nothing still produces an event."
    description = "The origin is the app, the operating system's media session or the notification."
}

ext.PermanentRequirement("FP-ORCH-005") {
    title = "Manual Next"
    statement = "A manual Next request reports whether it was accepted, ignored, waiting, sent or discarded, and applies at most once."
    description = """While playback is paused, the player switches to the next item at once and stays paused.
While the output is lost, failed or not started, the request is discarded and the result says so."""
}

ext.PermanentRequirement("FP-ORCH-006") {
    title = "Isolated audition"
    statement = "A transition audition leaves the main playback order, position and play counts as they were."
    description = "Main rendering and its events stop during an audition. An audition may also start before any main playback."
}

ext.PermanentRequirement("FP-ORCH-007") {
    title = "Return from audition"
    statement = "Returning from an audition to normal playback starts playing, even if playback was paused before the audition."
}

ext.PermanentRequirement("FP-ORCH-008") {
    title = "Playback source switch"
    statement = "A source switch is saved before it is published, applies at most once, and changes nothing when it fails."
    description = "A track prepared for the previous source never starts after the switch."
}

ext.PermanentRequirement("FP-ORCH-009") {
    title = "Reservation and start"
    statement = "Taking an item from the supply queue only reserves it, and the item counts as played once its playback starts."
    description = "After a crash between the two, the item is still unplayed."
}

ext.PermanentRequirement("FP-ORCH-010") {
    title = "Resume after an interruption"
    statement = "Only a pause caused by an interruption resumes by itself, and only while no later event has cancelled that resumption."
    description = """The user's play or pause, removal of the output device and loss of the operating system's observation each cancel it.
The player keeps observing output removal while a resumption is owed. A manual Next request keeps it. No fixed time limit applies."""
}

ext.PermanentRequirement("FP-ORCH-011") {
    title = "Interruption during audition"
    statement = "A transient or permanent focus loss or a removed output device stops an audition, and playback stays paused afterwards."
}

ext.PermanentRequirement("FP-ORCH-012") {
    title = "Output recovery"
    statement = "The player distinguishes reopening the output from losing it, and shows a lost output only after reopening fails."
    description = """An error from a dormant output starts recovery at once, before the user next presses play.
This also applies when an error is still outstanding as the output falls asleep.
If the first open fails, playback has failed. On Windows, a lost device is replaced by the default device.
On Android, removing the output device pauses playback.
The output may suspend only after a pause fade has finished, and only while no audition is playing or preparing.
When waking a suspended stream fails, the disconnect and reopen path recovers the output."""
}

ext.PermanentRequirement("FP-ORCH-013") {
    title = "Library scan"
    statement = "A scan reports unreadable folders and files separately from an empty library, and never fixes the first baseline from a failed read."
}

ext.PermanentRequirement("FP-ORCH-014") {
    title = "Edits during a scan"
    statement = "A saved correction or label is never replaced by the result of a scan or analysis that began before it."
    description = "Each scan has an ID. A successful single label, folder label, undo or bar correction advances the affected row revisions. A delayed reply cannot replace newer revisions."
}

ext.PermanentRequirement("FP-ORCH-015") {
    title = "Analysis outcome"
    statement = "Every song ends up analyzed or visibly failed, and each new scan retries a failed song once."
}

ext.PermanentRequirement("FP-ORCH-016") {
    title = "Heard plays"
    statement = "A play is recorded only when Control Core reports that the main playback heard a track."
    description = """An audition never records a play. A duplicate end records nothing. Elapsed time and completion ratio are not used.
A transition keeps the correction that names the track that became audible."""
}

ext.PermanentRequirement("FP-ORCH-017") {
    title = "Current track"
    statement = "Every outside view of the current track comes from one observation of the track, the audition and the phase, taken at one moment."
    description = """It is empty and not playing before a track is known, and while an audition plays or is being prepared.
It is playing only while the phase is playing. A paused, stalled or lost track stays current. In a transition the track changes at the end, not when the next one is first heard.
The title is the embedded one, or the filename without one. The artist is empty without one. Surrounding white space is dropped, and a blank tag counts as absent."""
}

ext.PermanentRequirement("FP-ORCH-018") {
    title = "Labeling mode"
    statement = "The labeling mode is fixed when playback starts, and an observer sees the mode in use apart from the mode of the next start."
    description = """In this mode each track plays only its first 20 seconds, the player keeps the audio of earlier tracks, and it does not show that the first track is being prepared.
A change is saved first and takes effect at the next start. When the save fails, nothing changes. Android does not offer the mode."""
}

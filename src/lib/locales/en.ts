export const en = {
  playTabsLabel: "Playback tabs",
  editTabsLabel: "Edit tabs",
  queueHeading: "Up next",
  libraryHeading: "Library",
  tabFlags: "Transitions to fix",
  tabAllTracks: "All tracks",

  start: "Start",
  nextTrack: "⏭ Next track",
  playbackControlsLabel: "Playback controls",
  resumeLabel: "Resume",
  pauseLabel: "Pause",
  nextTrackLabel: "Next track",

  playbackRecoveryTitle: "Choose the current queue",
  playbackRecoverySummary: "Two saved queue orders differ. Choose one before starting playback.",
  playbackRecoveryReview: "Review saved queues",
  playbackRecoveryDialog: "Choose the current queue",
  playbackRecoveryExplain: "We cannot tell which saved queue is newer. Choose the order that should become the current queue.",
  playbackRecoveryQueueFile: (count: number) => `Player queue (${count} ${count === 1 ? "item" : "items"})`,
  playbackRecoveryCatalogNormal: (count: number) => `Playlist-saved queue (${count} ${count === 1 ? "item" : "items"})`,
  playbackRecoveryPreserved: "Both original saved queues are preserved.",
  playbackRecoveryFailed: "Could not save that choice. Review the queues and try again.",

  phaseIdle: "Idle",
  phaseStarting: "Starting",
  phasePlaying: "Playing",
  phasePaused: "Paused",
  phaseStalled: "Preparing next track",
  phaseFailed: "Cannot play",
  phaseDisconnected: "Reconnecting output",

  auditioning: (from: string, to: string) => `Auditioning “${from}” → “${to}”`,
  autoplayInterrupted: "Auto-play interrupted",
  resumeAction: "〔Resume〕",
  auditioningShort: "Auditioning",

  funkot: "Funkot",
  notFunkot: "Non-Funkot",
  noLabel: "—",
  labeledFunkot: "Labeled Funkot",
  labeledNotFunkot: "Labeled non-Funkot",
  labelMenuLabel: "Track label",
  bulkLabeled: (n: number, verdict: boolean) =>
    `Labeled ${n} ${n === 1 ? "track" : "tracks"} as ${verdict ? "Funkot" : "non-Funkot"}`,

  undo: "Undo",
  retry: "Retry",
  changed: "Changed",
  deleted: "Deleted",

  queueNewArrivals: (count: number, playlistName: string | null) =>
    playlistName
      ? `Append ${count} new ${count === 1 ? "track" : "tracks"} to ${playlistName}`
      : `Put ${count} new ${count === 1 ? "track" : "tracks"} at the front of the queue`,

  logTitle: "Log",
  close: "Close",
  musicFolderLabel: "Music folder",
  cacheLabel: "Cache",
  arrivalsInspect: (listed: number, gated: number, banner: number) =>
    `New: listed ${listed} / after gate ${gated} / banner ${banner}`,
  historyRevLine: (rev: string, applied: string) => `history rev ${rev} / applied ${applied}`,
  arrivalsPathsLabel: "New paths",
  showLog: "Show log",

  lastAutoTransition: "Last automatic transition",
  secondsAgo: (s: number) => `${s}s ago`,
  minutesAgo: (m: number) => `${m}m ago`,
  noTransitionYet: "No transitions yet",
  flagBadTransition: "⚑ This transition is wrong",
  flagRecorded: (from: string, to: string) => `Recorded ${from} → ${to}`,
  toEditModeLabel: "Go to edit mode",
  toPlayModeLabel: "Go to playback mode",
  editMode: "Edit",
  playMode: "Play",

  queueEmpty: "Queue is empty — auto-select keeps going",
  queuePreparing: "Preparing",
  queuePrepared: "Ready",
  automaticSelection: "Automatic selection",
  transitionIn: (clock: string) => `Switch in ${clock}`,
  moveUpLabel: "Move up",
  moveDownLabel: "Move down",
  removeLabel: "Remove",
  queueErrTooLate: "Too late to change this one",
  queueErrStale: "The queue changed",
  queueErrAuditioning: "Cannot edit while auditioning",
  queueErrOriginBoundary: "Manual and automatic tracks cannot be reordered across each other",
  queueErrGeneric: "Could not update the queue",
  queueHeadLocked: "The next track can be moved or removed only once it is ready and more than 30 seconds remain before the switch.",
  queueBelowHeadLocked: "The track above plays next and cannot be swapped right now.",
  playlistNormal: "Queue",
  favoritesTitle: "Favorites",
  favoriteAddLabel: (title: string) => `Add ${title} to Favorites`,
  favoriteRemoveLabel: (title: string) => `Remove ${title} from Favorites`,
  playlistLoading: "Loading playlist…",
  playlistTrackCount: (count: number) => `${count} ${count === 1 ? "track" : "tracks"}`,
  playlistDestination: (name: string) => `Adding to: ${name}`,
  playlistAddLabel: (title: string, destination: string) => `Add ${title} to ${destination}`,
  addToDestination: (destination: string) => `Add to ${destination}`,
  playlistAddResult: (summary: string, destination: string) => `To ${destination}: ${summary}`,
  playlistChoose: "Choose what plays next",
  playlistSearch: "Search playlists",
  playlistNewName: "New playlist name",
  playlistCreateUse: "Create and use",
  playlistCount: (remaining: number, total: number) => `${remaining} remaining / ${total} total`,
  playlistDuration: (time: string, unanalyzed: number) => (unanalyzed ? `${time}+ (${unanalyzed} not analyzed)` : time),
  playlistDurationLabel: (time: string, unanalyzed: number) =>
    unanalyzed
      ? `Plays for at least ${time}; ${unanalyzed} ${unanalyzed === 1 ? "track is" : "tracks are"} not analyzed yet`
      : `Plays for ${time} with transitions`,
  playlistMenu: "Playlist actions",
  playlistEditAll: "Show and edit all tracks",
  playlistShowRemaining: "Show remaining tracks",
  playlistRestart: "Play the playlist from the top (after the current song)",
  playlistEnded: "Playback ended",
  playlistEmpty: "No tracks in this playlist",
  playlistRemoveLabel: (title: string) => `Remove ${title} from this playlist`,
  playlistRemoved: "Removed from playlist",
  playlistError: (code: string) => ({ stale: "This list changed. Refreshed it for review.", invalid_input: "Check the playlist name.", not_found: "That playlist no longer exists.", store_read_only: "Playlists are read-only.", persist_failed: "Could not save the playlist.", busy: "Playlist editing is busy.", transition_in_progress: "Cannot switch while tracks are changing.", transition_paused: "The track change is paused. Resume playback, then try again after the change finishes.", active_upgrade_pending: "Wait for the current track to finish preparing, then try again.", navigation_pending: "Wait for the next track change, then try again.", no_runway: "Too close to the next track to change the list. Try again after it starts.", auditioning: "Cannot change playlists while auditioning.", identity_unavailable: "This track cannot be identified for a playlist.", identity_changed: "The track changed on disk. Refresh the library and try again.", duplicate_undo: "This removal was already undone." })[code] ?? "Could not update the playlist.",
  playlistBrowse: "Browse all tracks",
  playlistBrowseLabel: (name: string) => `Browse ${name}`,
  playlistRename: "Rename",
  playlistDuplicate: "Duplicate",
  playlistDelete: "Delete",
  playlistDeleteSourceNote: "Playback will switch to the queue.",
  playlistSaveQueue: "Save queue as playlist",
  playlistSaveQueueScope: "Copies the upcoming tracks shown here, including prepared and automatic picks. The current song is excluded; the queue and playback source stay as they are.",
  playlistSave: "Save",
  playlistConfirmName: (name: string) => `Type “${name}” to delete this playlist`,
  playlistReadOnly: "Playlists are read-only because saved data could not be loaded. Queue playback remains available.",
  playlistSaveFailedRetry: "The latest playlist change could not be saved. Check storage and try again.",
  playlistSkipped: (count: number) => `${count} skipped`,
  playlistStatus: (status: string) => ({ pending: "Next", preparing: "Preparing", prepared: "Ready", missing: "Missing", unplayable: "Cannot play", played: "Played", current: "Playing" })[status] ?? status,
  playlistFailureReason: (reason: string) => ({ missing: "The file is missing.", non_funkot: "Excluded by the Funkot-only setting.", identity_changed: "The file changed since it was added.", identity_unavailable: "This track could not be identified.", load_failed: "The track could not be loaded.", loader_failure: "The track could not be loaded." })[reason] ?? "The track could not be loaded.",
  playlistCreateSavedSelectionFailed: (name: string, reason: string) => `Created “${name}”, but could not switch to it: ${reason}`,

  newOnly: "New only",
  sortRecent: "Newest▾",
  sortTitle: "Title▾",
  sortArtist: "Artist▾",
  scanningWalking: "Scanning…",
  scanningHashing: (found: number, done: number) =>
    `Scanning — checking ${found} tracks, ${done}/${found}`,
  analyzing: (done: number, total: number, name: string) =>
    `Analyzing ${done}/${total}: ${name}`,
  noTracks: "No tracks",
  addToQueueLabel: (title: string) => `Add ${title} to the queue`,
  tagEditorTitle: (title: string) => `Edit tags: ${title}`,
  tagEditorScope: (count: number) =>
    count === 1 ? "This track" : `${count} displayed selected tracks`,
  tagEdit: "Edit tags",
  editBars: "Edit intro/outro",
  tagEditSelected: "Edit tags",
  tagEditCount: (count: number) => `Edit visible selected (${count})`,
  tagEnqueueCount: (count: number) => `Add to queue (${count})`,
  tagIdentityUnavailable:
    "A resolved content identity is needed before tags can be edited.",
  tagYear: "Production year",
  tagNoChange: "Do not change",
  tagYearAuto: "Use automatic year",
  tagYearUnset: "Keep year unset",
  tagYearSet: "Set year",
  tagAdd: "Add tag",
  tagSave: "Save",
  tagSaving: "Saving…",
  tagReload: "Reload tags",
  tagError: (code: string) =>
    ({
      stale_revision: "Tags changed elsewhere. Reload, check the same tracks, then save again; your draft is kept.",
      store_read_only: "Tags cannot be saved right now because the tag store is read-only. Restart the app; if it stays read-only, rescan the library.",
      busy: "Another tag save is still running. Wait a moment, then save again.",
      identity_changed: "A track changed on disk, so these tags were not saved. Rescan the library, then edit again.",
      identity_unavailable: "This track is still being identified. Wait for the scan to finish, then edit again.",
      persist_failed: "Could not write the tags. Check free disk space, then save again; your draft is kept.",
      invalid_input: "A tag or year is not valid. Check the highlighted value, then save again.",
    })[code] ?? "Could not save tags. Save again; your draft is kept.",
  tagSaved: (count: number) =>
    count === 1 ? "Tag saved" : `Tags saved for ${count} tracks`,
  tagNoop: "No tag changes",
  tagFileUntouched:
    "Tags classify tracks in this player. Audio files are not changed.",
  tagSharedIdentity: (count: number) => `Copies of the same audio share tags; ${count} distinct tracks will be updated.`,
  tagSnapshotChanged: "Tags changed elsewhere",
  tagReloading: "Reloading tags…",
  tagReloaded: "Tags reloaded",
  tagEffectiveYear: "Effective year",
  tagMixed: "Mixed",
  tagUnset: "Unset",
  tagEmpty: "None",
  tagManualMode: (mode: string) =>
    `Year mode: ${{ auto: "automatic", set: "set", unset: "unset" }[mode] ?? "automatic"}`,
  tagOrigin: (origin: string) =>
    `Source: ${{ embedded: "embedded metadata", manual: "manual", both: "both" }[origin] ?? "unknown"}`,
  tagMetadataStatus: (status: string) =>
    ({
      pending: "Metadata pending",
      ready: "Metadata ready",
      error: "Metadata error",
    })[status] ?? "Metadata unavailable",
  tagYearStatus: (status: string) =>
    ({
      resolved: "Year resolved",
      missing: "Year missing",
      invalid: "Year invalid",
      future: "Future year",
      conflict: "Conflicting years",
    })[status] ?? "Year unavailable",
  tagSemantic: (semantic: string) =>
    ({
      recording: "Recording",
      generic: "Date/year",
      release: "Release",
      original: "Original release",
    })[semantic] ?? "Other",
  tagYearCandidates: "Year candidates",
  tagAdoptYear: (year: number) => `Use ${year}`,
  tagCurrentTags: "Current tags",
  tagPresent: (count: number, total: number) =>
    count === total
      ? `Common to all ${total}`
      : `Present in ${count} of ${total} / mixed`,
  tagSuppressed: "Suppressed",
  tagRestore: "Restore",
  tagUndo: "Undo",
  tagRemove: (value: string) => `Remove ${value}`,
  tagDiagnostics: "Metadata details",
  tagFilterLoadFailed: "Tags could not be loaded. Existing results may be out of date; rescan to retry.",
  emptyHintDesktop:
    "Open the Music folder, put audio files in it, then pick “Rescan” from the ⋮ menu to bring them into the library.",
  emptyHintAndroid:
    "Put audio files in the Music folder, then pick “Rescan” from the ⋮ menu to bring them into the library. The ⋮ menu’s “Show log” tells you where that folder is.",

  selectMode: "Select",
  selectModeLabel: "Select several tracks",
  selectTrackLabel: (title: string) => `Select ${title}`,
  selectAll: "Select all",
  selectNone: "Clear",
  selectedCount: (n: number) => `${n} selected`,
  addSelected: "Add to queue",
  enqueueManyAdded: (n: number) =>
    n === 1 ? "Added 1 track" : `Added ${n} tracks`,
  enqueueManySkipped: (n: number) =>
    n === 1 ? "1 already queued" : `${n} already queued`,
  enqueueManyRejected: (n: number) =>
    n === 1 ? "1 not Funkot" : `${n} not Funkot`,
  enqueueManyNotes: (notes: string) => ` (${notes})`,
  listSeparator: ", ",

  historyHeading: "History",
  historyByTrack: "By track",
  historyByTime: "In order",
  historyEmpty: "Nothing played yet",
  historyLogEmpty:
    "No plays recorded yet. The order tracks played in is kept from here on; play counts from before it are on the “By track” tab.",
  playCount: (n: number) => (n === 1 ? "1 play" : `${n} plays`),
  playedToday: (time: string) => `Today ${time}`,
  playedYesterday: (time: string) => `Yesterday ${time}`,
  clearTrackPlayCountItem: "Clear play count for this song",
  confirmClearTrackPlayCount: (title: string) =>
    `Clear the play count for “${title}”? Play order history will remain. This cannot be undone.`,
  confirmRemovePlayLogEntry: (title: string, time: string) =>
    `Remove the play of “${title}” at ${time} from play order history? The song's play count will remain. This cannot be undone.`,
  clearedTrackPlayCount: "Cleared play count for this song",
  clearTrackPlayCountFailed: "Could not clear play count",
  removeTrackFromPlayLogItem: "Remove this song from play order",
  removedTrackFromPlayLog: "Removed this song from play order",
  removeTrackFromPlayLogFailed: "Could not remove from play order",

  pickMusicFolderPrompt: "Pick a Music folder",
  pickMusicFolder: "Pick Music folder",
  changeMusicFolder: "Change Music folder",
  openMusicFolder: "Open Music folder",
  musicDirUnchanged: "Nothing changed",
  musicDirChanged: (path: string) => `Music folder changed: ${path}`,
  musicDirChangedRestart: (path: string) =>
    `Music folder changed: ${path} (auto-select switches over after a restart)`,
  musicDirUnavailable: (path: string) => `Cannot open the configured music folder: ${path}`,
  musicDirErrNotAbsolute: "Pick a folder with an absolute path",
  musicDirErrNotFound: "That folder does not exist",
  musicDirErrNotADirectory: "Pick a folder, not a file",
  musicDirErrNotReadable: "That folder cannot be read",
  musicDirErrContainsAppData: "A folder containing the app’s data folder cannot be used",
  musicDirErrUnsupportedPlatform: "This device cannot change it",
  musicDirErrGeneric: "Could not change the Music folder",

  rescan: "Rescan",
  scanFound: (count: number) => `Found ${count} ${count === 1 ? "track" : "tracks"}`,
  scanBusy: "A scan is already running",
  allowNonFunkotItem: (on: boolean) => `Play non-Funkot too: ${on ? "ON" : "OFF"}`,
  allowNonFunkotToast: (on: boolean) =>
    on
      ? "Non-Funkot tracks can be queued and auto-selected"
      : "Non-Funkot tracks are excluded from queueing and auto-select",
  labelingModeItem: (on: boolean, pending: boolean) =>
    `Labeling mode: ${on ? "ON" : "OFF"}${pending ? " (from the next start)" : ""}`,
  labelingModeToast: (on: boolean, pending: boolean) =>
    pending
      ? `Labeling mode: ${on ? "ON" : "OFF"} (takes effect from the next start)`
      : on
        ? "Labeling mode: ON (plays the first 20 seconds only)"
        : "Labeling mode: OFF",
  clearLabelsItem: "Clear labels",
  confirmClearLabels: "Clear all labels?",
  clearedLabels: "Cleared labels",
  clearLabelsFailed: "Could not clear labels",
  clearPlayLogItem: "Clear play order history",
  confirmClearPlayLog: "Clear play order history?",
  clearedPlayLog: "Cleared play order history",
  clearPlayLogFailed: "Could not clear play order history",
  clearPlayCountsItem: "Clear per-song play counts",
  confirmClearPlayCounts: "Clear per-song play counts?",
  clearedPlayCounts: "Cleared per-song play counts",
  clearPlayCountsFailed: "Could not clear per-song play counts",
  sendFeedback: "Send feedback",
  languageItem: (name: string) => `Language: ${name}`,
  densityPreferenceLabel: "Control size",
  densityAuto: "Automatic",
  densityMouse: "For mouse",
  densityTouch: "For touch",
  themePreferenceLabel: "Theme",
  themeDark: "Dark",
  themeLight: "Light",
  themeSystem: "System",

  editImmediate: "Changes apply immediately",
  playlistEditing: "Editing playlist",
  playlistPlaybackSource: "Playback source",
  playlistRemainingScope: "Remaining tracks",
  playlistAllScope: "All tracks",

  flaggedApplyHint: "Bars apply immediately. Confirm resolves the flag; Cancel restores the starting values. Back keeps changes.",
  flaggedBack: "Back · keep changes",
  flaggedCancel: "Cancel · restore starting values",
  flaggedConfirm: "Confirm · resolve flag",
  transitionPartner: "Transition partner",
  editTrack: "Edit track",
  folderActions: "Folder actions",

  roleOutgoing: "Outgoing",
  roleIncoming: "Incoming",
  noFlagged: "No transitions to fix",
  seeAllTracks: "See all tracks",
  dismissFlag: "〔Dismiss〕",
  unanalyzed: "Not analyzed",
  missingTrack: "Track not in the library",

  backToList: "← Back to list",
  flagCount: (n: number) => `${n}×`,
  listenTransitionTo: (title: string) => `Listen to the transition into “${title}”`,
  listenTransitionFrom: (title: string) => `Listen to the transition out of “${title}”`,
  listenAgain: "Listen again",
  confirmAction: "〔Confirm〕",
  cancelAction: "〔Cancel〕",

  intro: "Intro",
  outro: "Outro",
  chipScale: "short ←──────→ long",
  outroHint: "Longer means the switch starts earlier",
  introHint: "Longer skips more of the intro and comes in on a short run-up",

  rootFolder: "(root)",
  colLabel: "label",

  importedSummary: (tracks: number, skipped: number, failed: number) => {
    const notes: string[] = [];
    if (skipped > 0) notes.push(`${skipped} unsupported`);
    if (failed > 0) notes.push(`${failed} failed`);
    const suffix = notes.length > 0 ? ` (${notes.join(", ")})` : "";
    return `Imported ${tracks} ${tracks === 1 ? "track" : "tracks"}${suffix}`;
  },
  importProblems: (skipped: number, failed: number) => {
    const notes: string[] = [];
    if (skipped > 0) notes.push(`Could not import ${skipped} file(s) in an unsupported format`);
    if (failed > 0) notes.push(`Failed to import ${failed} file(s)`);
    return notes.join(". ");
  },

  // One entry search (#199, #200)
  viewOptions: "View",
  searchEntryLabel: "Search by year, tag or text",
  searchEntryPlaceholder: "Year, tag or text",
  searchOptionsLabel: "Search options",
  searchKindYear: "Year",
  searchKindTag: "Tag",
  searchKindText: "Text",
  searchTextOption: (value: string) => `Title or artist contains “${value}”`,
  searchYearValue: (value: string) => value,
  searchSimilar: (value: string) => `Similar name, a different tag from “${value}”`,
  searchInUse: "Already a condition",
  searchInUsePaused: "Already a paused condition",
  searchTextEmpty: "No title or artist contains this",
  searchColumnAll: "Whole library",
  searchColumnAfter: "If added",
  searchTracks: (count: number) => `${count} ${count === 1 ? "track" : "tracks"}`,
  searchOptionLabel: (kind: string, value: string, total: number, after: number | null, note: string) =>
    `${kind} ${value}, ${note || `${total} in the library${after === null ? "" : `, ${after} if added`}`}`,
  conditionText: (value: string) => `contains “${value}”`,
  conditionUnset: "No production year",
  joinAnd: "and",
  joinOr: "or",
  conditionsLabel: (count: number) => `${count} search ${count === 1 ? "condition" : "conditions"}`,
  conditionsButton: (count: number, paused: number, any: boolean) =>
    `Conditions ${count}${any ? " · any" : ""}${paused ? ` · ${paused} paused` : ""}`,
  conditionsAllPaused: "Every condition is paused",
  conditionsMore: (count: number) => `+${count} more`,
  conditionShow: (label: string) => `Condition ${label}: open the condition list`,
  conditionRemove: (label: string) => `Remove ${label}`,
  conditionsClear: "Remove every condition",
  searchSentence: (years: string[], tags: string[], mode: string, text: string, unset: boolean) => {
    const parts: string[] = [];
    if (mode === "all") {
      if (years.length) parts.push(`from ${years.join(" or ")}`);
      if (tags.length) parts.push(`tagged ${tags.join(" and ")}`);
    } else if (years.length + tags.length) parts.push(`matching any of ${[...years, ...tags].join(", ")}`);
    if (text) parts.push(`with “${text}” in the title or artist`);
    if (unset) parts.push("without a production year");
    return parts.length ? `Tracks ${parts.join(", ")}` : "All tracks (every condition is paused)";
  },
  searchAdded: (label: string, count: number) => `Added ${label}. ${count} ${count === 1 ? "track" : "tracks"}.`,
  searchRemoved: (label: string, count: number) => `Removed ${label}. ${count} ${count === 1 ? "track" : "tracks"}.`,
  searchPaused: (label: string, count: number) => `Paused ${label}; it stays in the list. ${count} ${count === 1 ? "track" : "tracks"}.`,
  searchResumed: (label: string, count: number) => `Resumed ${label}. ${count} ${count === 1 ? "track" : "tracks"}.`,
  searchCleared: (count: number) => `Removed every condition. ${count} ${count === 1 ? "track" : "tracks"}.`,
  searchRestored: (count: number) => `Put the conditions back. ${count} ${count === 1 ? "track" : "tracks"}.`,
  searchModeChanged: (any: boolean, count: number) => `Now matching ${any ? "any one" : "all"}. ${count} ${count === 1 ? "track" : "tracks"}.`,
  feedbackDismiss: "Dismiss this message",
  sheetTitle: (count: number, paused: number) => `Conditions ${count}${paused ? ` (${paused} paused)` : ""}`,
  sheetClose: "Close the condition list",
  conditionPause: "Pause",
  conditionResume: "Resume",
  conditionPausedState: "Paused",
  conditionIfPaused: (count: number) => `If paused: ${count}`,
  conditionIfResumed: (count: number) => `If resumed: ${count}`,
  conditionPauseLabel: (label: string, count: number) => `Pause ${label} (${count} ${count === 1 ? "track" : "tracks"} when paused)`,
  conditionResumeLabel: (label: string, count: number) => `Resume ${label} (${count} ${count === 1 ? "track" : "tracks"} when resumed)`,
  conditionRemoveCount: (label: string, count: number | null) => `Remove ${label}${count === null ? "" : ` (${count} ${count === 1 ? "track" : "tracks"} without it)`}`,
  sheetMode: "Join conditions",
  sheetModeAll: "Match all",
  sheetModeAllHint: (count: number) => `${count} · years match any one`,
  sheetModeAny: "Match any one",
  sheetUnset: "Only tracks without a production year",
  sheetUnsetHint: (count: number) => `${count} · always joined with “and”`,
  sheetClearAll: "Remove all",
  sheetShow: (count: number) => `Show ${count} ${count === 1 ? "track" : "tracks"}`,
  zeroNone: "No track matches these conditions.",
  zeroUnsetVsYear: (years: string) => `“No production year” cannot match ${years} at the same time; it always joins with “and”.`,
  zeroHowResume: "A paused condition can be resumed from the condition list.",
  zeroNoFix: "Remove a condition or search with other words.",
  zeroPause: (label: string) => `Pause ${label}`,
  zeroPauseYears: (count: number) => `Pause the ${count} years`,
  zeroAny: "Match any one",
  zeroNewOnly: "Only new tracks are shown. Turn off “New” to search the whole library.",
  pendingNoYear: (count: number) => `${count} ${count === 1 ? "track whose year is" : "tracks whose years are"} still loading ${count === 1 ? "is" : "are"} not included yet.`,

  // Track panel (#200)
  detailOpen: (title: string) => `Show details of ${title}`,
  detailBack: (count: number) => `Back to the list of ${count} ${count === 1 ? "track" : "tracks"}`,
  detailHeading: "Track details",
  detailArtist: "Artist",
  detailDuration: "Length",
  detailUnknown: "Unknown",
  detailYear: "Production year",
  detailYearAuto: "from the file",
  detailYearManual: "set in the player",
  detailYearUnsetManual: "kept unset in the player",
  detailTags: "Tags",
  detailNoTags: "No tags",
  detailTagSearch: (label: string) => `Search by ${label}`,
  detailMoreTags: (count: number) => `Show ${count} more`,
  detailFewerTags: "Show fewer",
  detailEdit: "Edit tags and year",
  detailAdd: (destination: string) => `Add to ${destination}`,
  detailCopies: (count: number) => `${count} copies of this audio share the same tags.`,
  detailTech: "File and analysis",
  detailFile: "File",
  detailAnalysis: "Analysis",
  detailAnalyzed: (funkot: boolean) => (funkot ? "Funkot" : "Not Funkot"),
  detailNotAnalyzed: "Not analyzed yet",
  detailBars: (intro: number | null, outro: number | null) => `Intro ${intro ?? "-"} bars · outro ${outro ?? "-"} bars`,
  detailGone: "This track is no longer in the library.",
  panelResize: "Resize the track panel",
  panelFullScreen: "Track panel",

  // Tag editor in the panel (#199 B, #200)
  tagEntryLabel: "Find or create a tag",
  tagEntryPlaceholder: "Tag name",
  tagEntryOptions: "Tags",
  tagEntryNew: (value: string) => `Create a new tag “${value}”`,
  tagEntryHas: "Already on every track",
  tagEntryPartial: (count: number, total: number) => `On ${count} of ${total}`,
  tagEntryAdding: "To be added",
  tagEntryRemoving: "To be removed",
  tagEntryLibrary: (count: number) => `${count} in the library`,
  tagEntryChoose: "Choose a tag from the list. A new tag is created only when you choose “Create a new tag”.",
  tagEntryNoMatch: "No tag matches. Choose “Create a new tag” to create it.",
  tagEntryTooLong: (max: number) => `A tag can have up to ${max} characters. Shorten it.`,
  tagEntryFull: (max: number) => `A track can have up to ${max} tags. Remove one first.`,
  tagEntryAdded: (value: string) => `Will add ${value}.`,
  tagChipRemove: (value: string) => `Remove ${value}`,
  tagChipAddAll: (value: string, total: number) => `Add ${value} to all ${total}`,
  tagChipRemoveAll: (value: string, total: number) => `Remove ${value} from all ${total}`,
  tagChipKeep: (value: string) => `Keep ${value} as it is`,
  tagChipUndo: (value: string) => `Undo the change to ${value}`,
  tagYearKeep: "Keep as is",
  tagYearNow: (value: string) => `Now: ${value}`,
  tagYearInvalid: "Enter a four-digit year such as 2015.",
  tagDiff: "Changes to save",
  tagDiffNone: "No changes yet.",
  tagDiffYear: (from: string, to: string) => `Year: ${from} → ${to}`,
  tagDiffAdd: (value: string, count: number) => `+ ${value}${count > 1 ? ` (${count} tracks)` : ""}`,
  tagDiffRemove: (value: string, count: number) => `− ${value}${count > 1 ? ` (${count} tracks)` : ""}`,
  tagSaveCount: (count: number) => `Save ${count} ${count === 1 ? "change" : "changes"}`,
  tagFrozen: (count: number) => `Editing these ${count} tracks. Changing the selection or the search does not change the targets.`,
  tagCancelled: "Closed without saving.",
  tagDraftBack: "Back to the draft",
  tagSavedNear: (count: number) => (count === 1 ? "Saved the tags." : `Saved the tags of ${count} tracks.`),
  tagSuppressedHint: "Automatic tags you removed. Restore one to show it again.",
};

type MessageValue<T> = T extends (...args: infer Args) => unknown
  ? (...args: Args) => string
  : string;

export type Messages = {
  [Key in keyof typeof en]: MessageValue<(typeof en)[Key]>;
};

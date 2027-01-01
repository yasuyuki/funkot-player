import {
  appDirs,
  playerState,
  queueState as queueStateCmd,
  refreshLibrary,
  listTrackTags,
  updateTrackTags,
  start as startCmd,
  togglePause as togglePauseCmd,
  skipNext as skipNextCmd,
  flagLastTransition as flagLastTransitionCmd,
  undoLastFlag as undoLastFlagCmd,
  playlistCatalog as playlistCatalogCmd,
  playlistEntries as playlistEntriesCmd,
  playlistCommand as playlistCommandCmd,
  listFlaggedTracks as listFlaggedTracksCmd,
  dismissFlags as dismissFlagsCmd,
  undoLastDismiss as undoLastDismissCmd,
  setBars as setBarsCmd,
  auditionTransition as auditionTransitionCmd,
  auditionAgain as auditionAgainCmd,
  resumeAutodj as resumeAutodjCmd,
  setMusicDir as setMusicDirCmd,
  getAllowNonFunkot as getAllowNonFunkotCmd,
  setAllowNonFunkot as setAllowNonFunkotCmd,
  getLabelingMode as getLabelingModeCmd,
  setLabelingMode as setLabelingModeCmd,
  getLocale as getLocaleCmd,
  setLocale as setLocaleCmd,
  playbackRecoveryStatus as playbackRecoveryStatusCmd,
  resolvePlaybackRecovery as resolvePlaybackRecoveryCmd,
  takePendingImport as takePendingImportCmd,
  setLabel as setLabelCmd,
  setFolderLabel as setFolderLabelCmd,
  undoLastFolderLabel as undoLastFolderLabelCmd,
  clearLabels as clearLabelsCmd,
  clearPlayLog as clearPlayLogCmd,
  clearPlayCounts as clearPlayCountsCmd,
  clearTrackPlayCount as clearTrackPlayCountCmd,
  removePlayLogEntry as removePlayLogEntryCmd,
  listNewArrivals as listNewArrivalsCmd,
  listPlayHistory,
  listen,
  FAVORITES_PLAYLIST_ID,
} from "./tauri";
import type {
  AnalysisProgress,
  AppDirs,
  PlaylistCatalogSnapshot,
  PlaylistCommandErrorCode,
  PlaylistCommandResult,
  PlaylistAction,
  PlaybackRecoveryChoice,
  PlaybackRecoveryStatus,
  FlaggedTrackRow,
  FlagResult,
  ImportResult,
  LibraryScanProgress,
  NewArrival,
  PlayerState,
  PlayHistory,
  QueueItem,
  QueueSnapshot,
  TrackRow,
  TrackTagsSnapshot,
  TagUpdateRequest,
  TagUpdateResult,
} from "./tauri";
import {
  actionableArrivals,
  arrivalPathSet,
  arrivalsPullDecision,
  gatedArrivals,
  nextLibraryRefreshOwed,
  type RefreshAttempt,
} from "./arrivals";
import { applyAnalysisProgressBatch, keepShownLabel, preserveLibraryAddedOrder, superseded } from "./library-sort";
import { observationSchedule } from "./observation-policy";
import { TrackTagsClient } from "./track-tags-client";
import { canSkipNext } from "./transportMode";
import { addedPosition } from "./up-next";
import { toast } from "./toast.svelte";
import { i18n } from "./i18n.svelte";
import { isLocale, type Locale } from "./locale";

const ANALYSIS_FLUSH_MS = 250;

const PLAY_HISTORY_LIMIT = 200;

const IMPORT_RETRY_MS = 1500;

class PlayerStore {
  dirs = $state.raw<AppDirs | null>(null);
  player = $state.raw<PlayerState | null>(null);
  queue = $state.raw<QueueSnapshot | null>(null);
  catalog = $state.raw<PlaylistCatalogSnapshot | null>(null);
  favoriteBusy = $state.raw<Set<string>>(new Set());
  favoriteHashes = $derived<ReadonlySet<string>>(new Set(this.catalog?.favorite_hashes ?? []));
  browsedPlaylist = $state.raw<import("./tauri").PlaylistDetails | null>(null);
  library = $state.raw<Map<string, TrackRow>>(new Map());
  trackTags = $state.raw<TrackTagsSnapshot | null>(null);
  trackTagsError = $state<unknown>(null);
  #tagClient = new TrackTagsClient({
    list: listTrackTags,
    update: updateTrackTags,
    changed: (snapshot) => { this.trackTags = snapshot; this.trackTagsError = null; },
    failed: (error) => { this.trackTagsError = error; },
  });

  async reloadTrackTags(): Promise<void> { await this.#tagClient.reload(); }
  async saveTrackTags(request: TagUpdateRequest): Promise<TagUpdateResult> {
    return this.#tagClient.save(request);
  }
  analysis = $state.raw<{ done: number; total: number; name: string } | null>(null);
  libraryScan = $state.raw<LibraryScanProgress | null>({
    phase: "walking",
    found: 0,
    done: 0,
  });
  lastError = $state<string | null>(null);
  flaggedRows = $state.raw<FlaggedTrackRow[]>([]);
  allowNonFunkot = $state(true);
  labelingMode = $state(false);
  playbackRecovery = $state.raw<PlaybackRecoveryStatus | null>(null);
  localeReady = $state(false);
  arrivals = $state.raw<NewArrival[]>([]);
  playHistory = $state.raw<PlayHistory | null>(null);

  #polledAt = $state(0);
  #tickNow = $state(Date.now());
  #pollTimer: ReturnType<typeof setTimeout> | null = null;
  #tickTimer: ReturnType<typeof setInterval> | null = null;
  #tickIntervalMs: number | null = null;
  #pollInFlight = false;
  #pollQueued = false;
  #lastPlayerJson: string | null = null;
  #lastQueueJson: string | null = null;
  #pendingAnalysis: AnalysisProgress[] = [];
  #analysisFlushTimer: ReturnType<typeof setTimeout> | null = null;
  #libraryBusy = false;
  #libraryReloadOwed = false;
  /** Labels that the scan under way may have read before they were saved. */
  #labelEdits = new Map<string, { saving: boolean }>();
  #importBusy = false;
  #importPending = false;
  #libraryRefreshOwed = false;
  #libraryRefreshOwedEpoch = 0;
  #pendingLibraryMutationError: string | null = null;
  #refreshGen = 0;
  #queueGen = 0;
  #catalogGen = 0;
  #catalogRevision: number | null = null;
  #browseGen = 0;
  #browseTarget: import("./tauri").SourceTarget | null = null;
  #arrivalsGen = 0;
  #processedHistoryRevision: number | null = null;
  #arrivalsPullBusy = false;
  #flaggedGen = 0;
  #playHistoryGen = 0;
  #playHistoryBusy = false;
  #appliedPlayHistoryRevision: number | null = null;
  #labelSkipBusy = false;
  skipNextPending = $state<{ startedFrames: number | null } | null>(null);
  #folderLabelUndoRows: TrackRow[] | null = null;

  constructor() {
    void this.#init();
  }

  async #init() {
    await this.#loadLocale();
    try {
      this.dirs = await appDirs();
      if (this.dirs.music_dir_needed && this.dirs.music_dir_unavailable) {
        this.lastError = i18n.t.musicDirUnavailable(this.dirs.music_dir_custom ?? "");
      }
      void this.#loadPlaybackRecovery();
    } catch (e) {
      this.lastError = String(e);
    }
    await this.doTakePendingImport();
    try {
      this.allowNonFunkot = await getAllowNonFunkotCmd();
    } catch (e) {
      this.lastError = String(e);
    }
    try {
      this.labelingMode = await getLabelingModeCmd();
    } catch (e) {
      this.lastError = String(e);
    }

    try {
      await listen<LibraryScanProgress>("library-scan", (event) => {
        if (event.payload.scanId === undefined || event.payload.scanId > this.#lastScanId) this.libraryScan = event.payload;
      });
      await listen<AnalysisProgress>("analysis-progress", (event) => {
        this.#pendingAnalysis.push(event.payload);
        if (this.#analysisFlushTimer === null) {
          this.#analysisFlushTimer = setTimeout(() => this.#flushAnalysisProgress(), ANALYSIS_FLUSH_MS);
        }
      });
      await listen("analysis-done", () => {
        this.#flushAnalysisProgress();
        this.analysis = null;
        void this.#reloadLibraryQuiet();
        void this.#refreshCatalog();
      });
      await listen("playback-changed", () => {
        if (document.visibilityState === "visible") {
          void this.#pollNow();
        }
      });
    } catch (e) {
      this.lastError = String(e);
    }

    document.addEventListener("visibilitychange", () => {
      this.#rescheduleTimers();
      if (document.visibilityState === "visible") {
        void this.#pollNow();
        void this.doTakePendingImport();
        if (this.#libraryRefreshOwed) void this.doRefreshLibrary();
      }
    });

    void this.#refreshCatalog();
    void this.#pollNow();

    this.#markLibraryRefreshOwed();
    await this.doRefreshLibrary();
  }

  #flushAnalysisProgress(): void {
    if (this.#analysisFlushTimer !== null) {
      clearTimeout(this.#analysisFlushTimer);
      this.#analysisFlushTimer = null;
    }
    if (this.#pendingAnalysis.length === 0) return;
    const batch = this.#pendingAnalysis;
    this.#pendingAnalysis = [];
    const update = applyAnalysisProgressBatch(this.library, batch);
    this.library = update.library;
    this.analysis = update.analysis;
  }

  #applyPlayer(state: PlayerState): void {
    const json = JSON.stringify(state);
    if (json !== this.#lastPlayerJson) {
      this.#lastPlayerJson = json;
      this.player = state;
    }
  }

  #applyQueue(q: QueueSnapshot): void {
    const json = JSON.stringify(q);
    if (json !== this.#lastQueueJson) {
      this.#lastQueueJson = json;
      this.queue = q;
    }
  }

  #clearPollTimer(): void {
    if (this.#pollTimer !== null) {
      clearTimeout(this.#pollTimer);
      this.#pollTimer = null;
    }
  }

  #rescheduleTimers(): void {
    const schedule = observationSchedule({
      visible: document.visibilityState === "visible",
      phase: this.player?.phase ?? "idle",
      paused: this.player?.paused ?? false,
      auditioning: this.player?.auditioning ?? false,
      skipPending: this.skipNextPending !== null,
    });
    if (schedule.tickMs !== this.#tickIntervalMs) {
      if (this.#tickTimer !== null) {
        clearInterval(this.#tickTimer);
        this.#tickTimer = null;
      }
      this.#tickIntervalMs = schedule.tickMs;
      if (schedule.tickMs !== null) {
        this.#tickNow = Date.now();
        this.#tickTimer = setInterval(() => {
          this.#tickNow = Date.now();
        }, schedule.tickMs);
      }
    }
    this.#clearPollTimer();
    if (schedule.pollMs !== null && !this.#pollInFlight) {
      this.#pollTimer = setTimeout(() => {
        this.#pollTimer = null;
        void this.#poll();
      }, schedule.pollMs);
    }
  }

  #pollNow(): Promise<void> {
    this.#clearPollTimer();
    if (this.#pollInFlight) {
      this.#pollQueued = true;
      return Promise.resolve();
    }
    return this.#poll();
  }

  async #poll() {
    this.#pollInFlight = true;
    const queueGen = this.#queueGen;
    try {
      const [playerRes, queueRes] = await Promise.allSettled([
        playerState(),
        queueStateCmd(),
      ]);
      if (playerRes.status === "fulfilled") {
        const state = playerRes.value;
        this.#applyPlayer(state);
        this.#reconcileSkipNextPending();
        const now = Date.now();
        this.#polledAt = now;
        this.#tickNow = now;
        const rev = state.history_revision;
        if (this.#processedHistoryRevision !== rev) {
          void this.#pullArrivals(rev);
        }
      } else {
        this.lastError = String(playerRes.reason);
      }
      if (queueRes.status === "fulfilled") {
        const q = queueRes.value;
        if (queueGen === this.#queueGen) {
          this.#applyQueue(q);
          this.#reconcileSkipNextPending();
          if (q.catalog_revision !== undefined && q.catalog_revision !== this.#catalogRevision) {
            void this.#refreshCatalog();
          }
        }
      } else {
        this.lastError = String(queueRes.reason);
      }
    } finally {
      this.#pollInFlight = false;
      if (this.#pollQueued && document.visibilityState === "visible") {
        this.#pollQueued = false;
        void this.#poll();
      } else {
        this.#pollQueued = false;
        this.#rescheduleTimers();
      }
    }
  }

  async #loadPlaybackRecovery(): Promise<void> {
    try {
      this.playbackRecovery = await playbackRecoveryStatusCmd();
    } catch (e) {
      this.lastError = String(e);
    }
  }

  #markLibraryRefreshOwed(): void {
    this.#libraryRefreshOwed = true;
    this.#libraryRefreshOwedEpoch += 1;
  }

  #requestArrivalsPull(): void {
    this.#processedHistoryRevision = null;
    this.#arrivalsGen += 1;
    void this.#pullArrivals(this.player?.history_revision ?? 0);
  }

  async #pullArrivals(revision: number): Promise<void> {
    if (this.#arrivalsPullBusy) return;
    this.#arrivalsPullBusy = true;
    const gen = ++this.#arrivalsGen;
    try {
      const list = await listNewArrivalsCmd();
      const d = arrivalsPullDecision(gen, this.#arrivalsGen, true, revision);
      if (!d.apply) return;
      this.arrivals = list;
      this.#processedHistoryRevision = d.processedRevision;
    } catch (e) {
      arrivalsPullDecision(gen, this.#arrivalsGen, false, revision);
      const msg = String(e);
      if (!msg.includes("arrivals_index_unavailable")) {
        this.lastError = msg;
      }
    } finally {
      this.#arrivalsPullBusy = false;
    }
  }

  #beginLibraryScan(): void {
    this.#libraryBusy = true;
    this.#libraryReloadOwed = false;
    for (const [path, edit] of this.#labelEdits) {
      if (!edit.saving) this.#labelEdits.delete(path);
    }
  }

  #lastScanId = 0;

  #applyLibraryScan(rows: TrackRow[], scanId: number): void {
    if (scanId < this.#lastScanId) return;
    this.#lastScanId = scanId;
    const next = new Map<string, TrackRow>();
    for (const row of rows) {
      const shown = this.library.get(row.path);
      if (shown && superseded(shown, row)) {
        next.set(row.path, shown);
      } else {
        next.set(row.path, this.#labelEdits.has(row.path) ? keepShownLabel(shown, row) : row);
      }
    }
    this.library = next;
  }

  async #reloadLibraryQuiet(refreshFlaggedBars = false): Promise<void> {
    if (this.#libraryBusy) {
      this.#libraryReloadOwed = true;
      return;
    }
    this.#beginLibraryScan();
    const gen = ++this.#refreshGen;
    this.libraryScan = { phase: "walking", found: 0, done: 0 };
    let applied = false;
    try {
      const { rows, persistence_error, scanId } = await refreshLibrary(false);
      if (gen !== this.#refreshGen) return;
      this.#applyLibraryScan(rows, scanId);
      if (refreshFlaggedBars) {
        for (const row of rows) this.#applyFlaggedBarUpdate(row);
      }
      if (persistence_error !== null) this.lastError = persistence_error;
      await this.reloadTrackTags();
      applied = persistence_error === null;
    } catch (e) {
      this.lastError = String(e);
    } finally {
      this.libraryScan = null;
      this.#libraryBusy = false;
      if (applied) this.#requestArrivalsPull();
      const mutationError = this.#pendingLibraryMutationError;
      this.#pendingLibraryMutationError = null;
      if (mutationError !== null) {
        queueMicrotask(() => void this.#reloadLibraryAfterMutationFailure(mutationError));
      } else if (this.#libraryRefreshOwed) {
        queueMicrotask(() => void this.doRefreshLibrary());
      } else if (this.#libraryReloadOwed) {
        queueMicrotask(() => void this.#reloadLibraryQuiet());
      }
    }
  }

  async #reloadLibraryAfterMutationFailure(error: string): Promise<void> {
    this.lastError = error;
    if (this.#libraryBusy) {
      this.#pendingLibraryMutationError = error;
      return;
    }
    await this.#reloadLibraryQuiet(true);
    this.lastError = error;
  }

  #replaceLibraryRow(row: TrackRow): void {
    const next = new Map(this.library);
    const previous = next.get(row.path);
    if (superseded(previous, row)) return;
    next.set(row.path, preserveLibraryAddedOrder(previous, row));
    this.library = next;
  }

  libraryList = $derived(Array.from(this.library.values()));

  newArrivalPaths = $derived(arrivalPathSet(this.arrivals));

  activePlaylist = $derived(this.queue?.playlist ?? null);

  actionableNewArrivals = $derived.by(() => {
    const id = this.queue?.source?.playlist_id;
    const activeRows = id !== undefined && id !== null && this.activePlaylist?.id === id
      ? this.activePlaylist.rows
      : [];
    const activePlaylistPaths = activeRows
      .filter((row) => ["pending", "preparing", "prepared"].includes(row.status))
      .map((row) => row.path);
    return actionableArrivals(
      this.arrivals,
      this.library,
      this.allowNonFunkot,
      this.player?.now_playing ?? null,
      this.queue?.reserved?.path ?? null,
      this.queue?.pending.map((item) => item.path) ?? [],
      this.queue?.in_flight.map((item) => item.path) ?? [],
      activePlaylistPaths,
    );
  });

  actionableNewArrivalCount = $derived(this.actionableNewArrivals.length);

  get activeArrivalPlaylistName(): string | null {
    return this.queue?.source?.playlist_id === null ? null : this.destinationName;
  }

  isNewArrival(path: string): boolean {
    return this.newArrivalPaths.has(path);
  }

  get arrivalsInspect(): {
    historyRevision: number | null;
    processedRevision: number | null;
    listed: number;
    gated: number;
    banner: number;
    nowPlaying: string | null;
    reserved: string | null;
    pending: number;
    names: string[];
  } {
    const listed = this.arrivals;
    return {
      historyRevision: this.player?.history_revision ?? null,
      processedRevision: this.#processedHistoryRevision,
      listed: listed.length,
      gated: gatedArrivals(listed, this.library, this.allowNonFunkot)
        .length,
      banner: this.actionableNewArrivalCount,
      nowPlaying: this.player?.now_playing ?? null,
      reserved: this.queue?.reserved?.path ?? null,
      pending: this.queue?.pending?.length ?? 0,
      names: listed.map((a) => this.relName(a.path)),
    };
  }

  get labelingPath(): string | null {
    return this.player?.now_playing ?? null;
  }

  labelProgress = $derived.by(() => {
    const total =
      this.queue?.folder_len && this.queue.folder_len > 0
        ? this.queue.folder_len
        : this.libraryList.length;
    const path = this.player?.now_playing ?? null;
    if (!path) return { current: 0, total };
    const idx = this.libraryList.findIndex((r) => r.path === path);
    return { current: idx >= 0 ? idx + 1 : 0, total };
  });

  get canStart(): boolean {
    return this.playbackRecovery?.kind === "ready" && !this.dirs?.music_dir_needed && this.libraryList.length >= 1;
  }

  get elapsed(): number | null {
    const p = this.player;
    if (!p || p.position_secs === null) return null;
    let value = p.position_secs;
    if (p.phase === "playing") {
      value += Math.max(0, (this.#tickNow - this.#polledAt) / 1000);
    }
    if (p.duration_secs !== null) {
      value = Math.min(Math.max(value, 0), p.duration_secs);
    }
    return value;
  }

  pathBasename(path: string): string {
    const i = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
    return i >= 0 ? path.slice(i + 1) : path;
  }

  relName(path: string): string {
    const musicDir = this.dirs?.music_dir;
    if (!musicDir || !path.startsWith(musicDir)) return this.pathBasename(path);
    const rest = path.slice(musicDir.length).replace(/^[/\\]+/, "");
    if (!rest) return this.pathBasename(path);
    return rest.replace(/\\/g, "/");
  }

  trackForPath(path: string): TrackRow | undefined {
    return this.library.get(path);
  }

  titleForPath(path: string): string {
    return this.trackForPath(path)?.title ?? this.pathBasename(path);
  }

  artistForPath(path: string): string {
    return this.trackForPath(path)?.artist ?? "";
  }

  get nowTitle(): string | null {
    const path = this.player?.now_playing;
    if (!path) return null;
    return this.titleForPath(path);
  }

  get nowArtist(): string {
    const path = this.player?.now_playing;
    if (!path) return "";
    return this.artistForPath(path);
  }

  get activeLabelingMode(): boolean | null {
    return this.player?.active_labeling_mode ?? null;
  }

  async doStart(): Promise<void> {
    if (!this.dirs || !this.canStart) {
      this.lastError = "app directories are not resolved yet";
      return;
    }
    try {
      await startCmd(this.dirs.music_dir, this.dirs.cache_dir);
      void this.#pollNow();
    } catch (e) {
      this.lastError = String(e);
    }
  }

  async doTogglePause(): Promise<void> {
    if (this.playbackRecovery?.kind !== "ready") return;
    try {
      await togglePauseCmd();
      void this.#pollNow();
    } catch (e) {
      this.lastError = String(e);
    }
  }

  #reconcileSkipNextPending(): void {
    const pending = this.skipNextPending;
    if (pending === null) return;
    const player = this.player;
    if (player && player.playback_started_frames !== pending.startedFrames) {
      this.skipNextPending = null;
      return;
    }
    if (this.queue && !canSkipNext(player?.phase ?? "idle", player?.auditioning ?? false, this.queue)) {
      this.skipNextPending = null;
    }
  }

  async doSkipNext(): Promise<boolean> {
    if (this.playbackRecovery?.kind !== "ready") return false;
    const player = this.player;
    if (
      this.skipNextPending !== null ||
      !player ||
      player.playback_started_frames === null ||
      !canSkipNext(player.phase, player.auditioning, this.queue)
    ) return false;
    this.skipNextPending = { startedFrames: player.playback_started_frames };
    try {
      await skipNextCmd();
      void this.#pollNow();
      return true;
    } catch (e) {
      this.skipNextPending = null;
      this.lastError = String(e);
      return false;
    }
  }

  async doLabelAndSkip(verdict: boolean | null): Promise<void> {
    const path = this.player?.now_playing ?? null;
    if (!path) return;
    if (!this.labelingMode) {
      if (verdict !== null) void this.doSetLabel(path, verdict);
      return;
    }
    if (this.#labelSkipBusy) return;
    const phase = this.player?.phase ?? "idle";
    const auditioning = this.player?.auditioning ?? false;
    if (this.skipNextPending !== null || this.player?.playback_started_frames == null || !canSkipNext(phase, auditioning, this.queue)) {
      if (verdict !== null) void this.doSetLabel(path, verdict);
      return;
    }
    this.#labelSkipBusy = true;
    if (verdict !== null) void this.doSetLabel(path, verdict);
    try {
      await this.doSkipNext();
    } finally {
      this.#labelSkipBusy = false;
    }
  }

  async doSetLabel(
    path: string,
    verdict: boolean | null,
  ): Promise<TrackRow | null> {
    const edit = { saving: true };
    this.#labelEdits.set(path, edit);
    const prev = this.library.get(path);
    if (prev) {
      const patched: TrackRow = { ...prev };
      if (verdict === true) {
        patched.label = true;
        patched.is_funkot = true;
      } else if (verdict === false) {
        patched.label = false;
        patched.is_funkot = false;
      } else {
        patched.label = null;
      }
      this.#replaceLibraryRow(patched);
    }
    try {
      const updated = await setLabelCmd(path, verdict);
      edit.saving = false;
      this.#replaceLibraryRow(updated);
      void this.#refreshCatalog();
      return updated;
    } catch (e) {
      if (this.#labelEdits.get(path) === edit) this.#labelEdits.delete(path);
      const error = String(e);
      toast.notify(error);
      await this.#reloadLibraryAfterMutationFailure(error);
      return null;
    }
  }

  async doClearLabels(): Promise<boolean> {
    try {
      await clearLabelsCmd();
      this.#labelEdits.clear();
      await this.#reloadLibraryQuiet();
      return true;
    } catch (e) {
      this.lastError = String(e);
      return false;
    }
  }

  async doClearPlayLog(): Promise<boolean> {
    try {
      await clearPlayLogCmd();
      this.invalidatePlayHistory();
      await this.loadPlayHistory(null);
      return true;
    } catch (e) {
      this.lastError = String(e);
      return false;
    }
  }

  async doClearPlayCounts(): Promise<boolean> {
    try {
      await clearPlayCountsCmd();
      this.invalidatePlayHistory();
      await this.loadPlayHistory(null);
      return true;
    } catch (e) {
      this.lastError = String(e);
      return false;
    }
  }

  async doClearTrackPlayCount(hash: string): Promise<boolean> {
    try {
      await clearTrackPlayCountCmd(hash);
      this.invalidatePlayHistory();
      await this.loadPlayHistory(null);
      return true;
    } catch (e) {
      this.lastError = String(e);
      return false;
    }
  }

  async doRemovePlayLogEntry(atMs: number): Promise<boolean> {
    try {
      await removePlayLogEntryCmd(atMs);
      this.invalidatePlayHistory();
      await this.loadPlayHistory(null);
      return true;
    } catch (e) {
      this.lastError = String(e);
      return false;
    }
  }

  async doSetFolderLabel(
    dir: string,
    verdict: boolean,
  ): Promise<number | null> {
    const prevRows: TrackRow[] = [];
    const next = new Map(this.library);
    for (const row of next.values()) {
      const under =
        row.path === dir ||
        row.path.startsWith(`${dir}/`) ||
        row.path.startsWith(`${dir}\\`);
      if (!under) continue;
      prevRows.push(row);
      this.#labelEdits.delete(row.path);
      next.set(row.path, { ...row, label: verdict, is_funkot: verdict });
    }
    this.library = next;
    try {
      const batch = await setFolderLabelCmd(dir, verdict);
      this.#applyLabelBatch(batch, prevRows);
      this.#folderLabelUndoRows = prevRows;
      return batch.count;
    } catch (e) {
      this.#folderLabelUndoRows = null;
      const error = String(e);
      toast.notify(error);
      await this.#reloadLibraryAfterMutationFailure(error);
      return null;
    }
  }

  async doUndoLastFolderLabel(): Promise<boolean> {
    const rows = this.#folderLabelUndoRows;
    if (!rows) return false;
    try {
      this.#applyLabelBatch(await undoLastFolderLabelCmd(), rows);
      this.#folderLabelUndoRows = null;
      return true;
    } catch (e) {
      this.lastError = String(e);
      return false;
    }
  }

  #applyLabelBatch(batch: Awaited<ReturnType<typeof setFolderLabelCmd>>, before: TrackRow[]): void {
    const next = new Map(this.library);
    const original = new Map(before.map(row => [row.path, row]));
    for (const row of next.values()) {
      if (!row.content_hash || (row.revision ?? 0) > batch.revision) continue;
      const label = batch.labels[row.content_hash];
      const old = original.get(row.path);
      if (label === undefined) {
        if (old?.content_hash === row.content_hash) {
          next.set(row.path, { ...row, label: old.label, is_funkot: old.is_funkot });
        }
        continue;
      }
      // Undo changes labels only. Keep corrections saved after the batch.
      next.set(row.path, {
        ...row,
        revision: batch.revision,
        label,
        is_funkot: label ?? old?.is_funkot ?? row.is_funkot,
      });
    }
    this.library = next;
  }

  async doFlagLastTransition(): Promise<FlagResult | null> {
    try {
      return await flagLastTransitionCmd();
    } catch (e) {
      this.lastError = String(e);
      return null;
    }
  }

  async doUndoLastFlag(): Promise<boolean> {
    try {
      await undoLastFlagCmd();
      return true;
    } catch (e) {
      this.lastError = String(e);
      return false;
    }
  }

  async #refreshQueueNow(): Promise<void> {
    this.#queueGen += 1;
    const gen = this.#queueGen;
    try {
      const q = await queueStateCmd();
      if (gen === this.#queueGen) {
        this.#applyQueue(q);
        this.#reconcileSkipNextPending();
        if (q.catalog_revision !== undefined && q.catalog_revision !== this.#catalogRevision) await this.#refreshCatalog();
      }
    } catch (e) {
      this.lastError = String(e);
    }
  }

  async #refreshCatalog(): Promise<void> {
    const gen = ++this.#catalogGen;
    try {
      const catalog = await playlistCatalogCmd();
      if (gen === this.#catalogGen) { this.catalog = catalog; this.#catalogRevision = catalog.revision; }
    } catch (e) { this.lastError = String(e); }
  }

  #target(): import("./tauri").SourceTarget | null {
    return this.queue?.source ?? null;
  }

  #requestId(): string { return crypto.randomUUID?.() ?? `${Date.now()}-${Math.random()}`; }

  #errorCode(error: unknown): PlaylistCommandErrorCode | string {
    if (typeof error === "object" && error && "code" in error) return String((error as { code: unknown }).code);
    const text = String(error);
    try { const parsed = JSON.parse(text); return typeof parsed.code === "string" ? parsed.code : text; } catch { return text; }
  }

  async #command(action: PlaylistAction, target = this.#target()): Promise<PlaylistCommandResult | null> {
    if (this.playbackRecovery?.kind !== "ready") {
      this.lastError = "playback_recovery_required";
      return null;
    }
    if (!target) { this.lastError = "busy"; return null; }
    try {
      const result = await playlistCommandCmd({ request_id: this.#requestId(), target, action });
      await this.#refreshQueueNow();
      if (action.kind === "set_favorite") await this.#refreshCatalog();
      if (action.kind === "delete" && this.browsedPlaylist?.id === action.id) this.closeBrowsedPlaylist();
      else if (this.browsedPlaylist && ((action.kind === "set_favorite" && this.browsedPlaylist.id === FAVORITES_PLAYLIST_ID) || action.kind === "undo_remove" || ("id" in action && action.id === this.browsedPlaylist.id) || (action.kind === "append" && target.playlist_id === this.browsedPlaylist.id)))
        await this.browsePlaylist(this.browsedPlaylist.id);
      return result;
    } catch (e) {
      this.lastError = this.#errorCode(e);
      await this.#refreshQueueNow();
      if (action.kind === "set_favorite") await this.#refreshCatalog();
      if (this.browsedPlaylist && ((action.kind === "set_favorite" && this.browsedPlaylist.id === FAVORITES_PLAYLIST_ID) || action.kind === "undo_remove" || ("id" in action && action.id === this.browsedPlaylist.id) || (action.kind === "append" && target.playlist_id === this.browsedPlaylist.id)))
        await this.browsePlaylist(this.browsedPlaylist.id);
      return null;
    }
  }

  destinationName = $derived.by(() => {
    const id = this.queue?.source?.playlist_id;
    if (id === undefined) return i18n.t.playlistLoading;
    if (id === null) return i18n.t.playlistNormal;
    const name = (this.activePlaylist?.id === id ? this.activePlaylist.name : null)
      ?? this.catalog?.lists.find((list) => list.id === id)?.name;
    return name ? this.playlistName(id, name) : i18n.t.playlistLoading;
  });
  playlistName(id: string, name: string): string {
    return id === FAVORITES_PLAYLIST_ID ? i18n.t.favoritesTitle : name;
  }
  isFavorite(contentHash: string | null): boolean { return contentHash !== null && this.favoriteHashes.has(contentHash); }
  isFavoriteBusy(path: string, contentHash: string | null): boolean {
    return this.favoriteBusy.has(contentHash ?? path);
  }
  destinationLabel = $derived(this.destinationName);
  /** 1-based place of the last entry the user added for `path` among what is still to play at the add target, or null. */
  positionInDestination(path: string): number | null {
    const playlist = this.activePlaylist;
    if (!playlist) return addedPosition(this.queue, path);
    const paths = playlist.rows.filter((row) => row.status === "pending" || row.status === "preparing" || row.status === "prepared").map((row) => row.path);
    const index = paths.lastIndexOf(path);
    return index < 0 ? null : index + 1;
  }
  playlistStoreStatus = $derived(this.queue?.playlist_store_status ?? this.catalog?.store_status ?? "ready");
  canPlaylistMutate = $derived(this.playbackRecovery?.kind === "ready" && this.queue?.source !== undefined && ["ready", "missing", "persist_failed"].includes(this.playlistStoreStatus));
  canAddToSource = $derived.by(() => {
    const id = this.queue?.source?.playlist_id;
    return this.playbackRecovery?.kind === "ready" && (id === null || (id !== undefined && this.canPlaylistMutate && (this.activePlaylist?.id === id || !!this.catalog?.lists.some((list) => list.id === id))));
  });
  canFavoriteMutate = $derived(this.catalog !== null && this.canPlaylistMutate);

  async doPlaylist(action: PlaylistAction): Promise<PlaylistCommandResult | null> {
    const anchored = ["rename", "duplicate", "delete", "move", "remove"].includes(action.kind)
      && "id" in action && action.id === this.browsedPlaylist?.id;
    return this.#command(action, anchored ? this.#browseTarget : this.#target());
  }
  async doSetFavorite(path: string, favorite: boolean, expectedHash: string | null): Promise<PlaylistCommandResult | null> {
    const key = expectedHash ?? path;
    if (this.favoriteBusy.has(key)) return null;
    this.favoriteBusy = new Set(this.favoriteBusy).add(key);
    try {
      return await this.#command({ kind: "set_favorite", track: { path, expected_hash: expectedHash }, favorite });
    } finally {
      const next = new Set(this.favoriteBusy);
      next.delete(key);
      this.favoriteBusy = next;
    }
  }
  closeBrowsedPlaylist(): void { ++this.#browseGen; this.browsedPlaylist = null; this.#browseTarget = null; }
  async browsePlaylist(id: string): Promise<void> {
    const gen = ++this.#browseGen;
    const target = this.#target();
    const browseTarget = target ? { ...target } : null;
    try {
      const details = await playlistEntriesCmd(id);
      if (gen === this.#browseGen && details.id === id) {
        this.browsedPlaylist = details;
        this.#browseTarget = browseTarget;
      }
    }
    catch (e) { if (gen === this.#browseGen) this.lastError = this.#errorCode(e); }
  }
  async doEnqueue(path: string): Promise<PlaylistCommandResult | null> { return this.#command({ kind: "append", tracks: [{ path, expected_hash: this.trackForPath(path)?.content_hash ?? null }], mode: "single" }); }

  async doEnqueueMany(paths: string[], mode: "many" | "arrivals" = "many"): Promise<PlaylistCommandResult | null> {
    const target = this.#target();
    return this.#command({ kind: "append", tracks: paths.map((path) => ({ path, expected_hash: this.trackForPath(path)?.content_hash ?? null })), mode }, target);
  }

  async loadPlayHistory(revision: number | null): Promise<void> {
    if (this.#playHistoryBusy) return;
    if (revision !== null && revision === this.#appliedPlayHistoryRevision) return;
    this.#playHistoryBusy = true;
    this.#playHistoryGen += 1;
    const gen = this.#playHistoryGen;
    try {
      const view = await listPlayHistory(PLAY_HISTORY_LIMIT);
      if (gen === this.#playHistoryGen) {
        this.playHistory = view;
        this.#appliedPlayHistoryRevision = revision;
      }
    } catch (e) {
      this.lastError = String(e);
    } finally {
      this.#playHistoryBusy = false;
    }
  }

  invalidatePlayHistory(): void {
    this.#appliedPlayHistoryRevision = null;
  }

  async #loadLocale(): Promise<void> {
    try {
      const stored = await getLocaleCmd();
      if (isLocale(stored)) i18n.setLocale(stored);
    } catch (e) {
      console.warn("get_locale failed; keeping the platform locale", e);
    } finally {
      this.localeReady = true;
    }
  }

  async resolvePlaybackRecovery(choice: PlaybackRecoveryChoice): Promise<boolean> {
    const current = this.playbackRecovery;
    if (!current || current.kind !== "legacy_normal_conflict") return false;
    try {
      const status = await resolvePlaybackRecoveryCmd({ token: current.token, choice });
      this.playbackRecovery = status;
      if (status.kind !== "ready") return false;

      await this.#loadLocale();
      try {
        this.allowNonFunkot = await getAllowNonFunkotCmd();
      } catch (e) {
        this.lastError = String(e);
      }
      try {
        this.labelingMode = await getLabelingModeCmd();
      } catch (e) {
        this.lastError = String(e);
      }
      await this.#refreshQueueNow();
      await this.#refreshCatalog();
      const refreshed = await this.doRefreshLibrary();
      if (!refreshed.ok && "busy" in refreshed) await this.reloadTrackTags();
      return true;
    } catch (e) {
      this.lastError = String(e);
      return false;
    }
  }

  async doSetLocale(locale: Locale): Promise<void> {
    if (!this.localeReady || this.playbackRecovery?.kind !== "ready") return;
    i18n.setLocale(locale);
    try {
      await setLocaleCmd(locale);
    } catch (e) {
      this.lastError = String(e);
    }
  }

  async doSetAllowNonFunkot(allow: boolean): Promise<boolean> {
    if (this.playbackRecovery?.kind !== "ready") return false;
    try {
      this.allowNonFunkot = await setAllowNonFunkotCmd(allow);
      void this.#refreshCatalog();
      return true;
    } catch (e) {
      this.lastError = String(e);
      return false;
    }
  }

  async doSetLabelingMode(on: boolean): Promise<void> {
    if (this.playbackRecovery?.kind !== "ready") return;
    try {
      this.labelingMode = await setLabelingModeCmd(on);
    } catch (e) {
      this.lastError = String(e);
    }
  }

  async doDequeue(index: number, expect: QueueItem): Promise<string | null> {
    try {
      const result = await this.#command({ kind: "queue_remove", index, expect });
      return result ? null : this.lastError ?? "busy";
    } catch { return this.lastError ?? "busy"; }
  }

  async doReorder(from: number, to: number, expect: QueueItem): Promise<string | null> {
    try {
      const result = await this.#command({ kind: "queue_move", from, to, expect });
      return result ? null : this.lastError ?? "busy";
    } catch { return this.lastError ?? "busy"; }
  }

  async doRefreshLibrary(): Promise<
    { ok: true; count: number } | { ok: false; error: string } | { ok: false; busy: true }
  > {
    if (this.#libraryBusy) return { ok: false, busy: true };
    this.#beginLibraryScan();
    this.libraryScan = { phase: "walking", found: 0, done: 0 };
    let attempt: RefreshAttempt = "error";
    const consume = this.#libraryRefreshOwed;
    const owedEpoch = this.#libraryRefreshOwedEpoch;
    const gen = ++this.#refreshGen;
    try {
      const { rows, persistence_error, scanId } = await refreshLibrary();
      if (gen !== this.#refreshGen) {
        attempt = "stale";
        this.#libraryRefreshOwed = nextLibraryRefreshOwed(
          this.#libraryRefreshOwed,
          "stale",
          consume,
          owedEpoch,
          this.#libraryRefreshOwedEpoch,
        );
        return { ok: false, error: "stale" };
      }
      this.#applyLibraryScan(rows, scanId);
      if (persistence_error !== null) this.lastError = persistence_error;
      await this.reloadTrackTags();
      attempt = persistence_error === null ? "success" : "error";
      this.#libraryRefreshOwed = nextLibraryRefreshOwed(
        this.#libraryRefreshOwed,
        attempt,
        consume,
        owedEpoch,
        this.#libraryRefreshOwedEpoch,
      );
      if (persistence_error === null) this.#requestArrivalsPull();
      return { ok: true, count: rows.length };
    } catch (e) {
      const error = String(e);
      this.lastError = error;
      attempt = "error";
      this.#libraryRefreshOwed = nextLibraryRefreshOwed(
        this.#libraryRefreshOwed,
        "error",
        consume,
        owedEpoch,
        this.#libraryRefreshOwedEpoch,
      );
      return { ok: false, error };
    } finally {
      this.libraryScan = null;
      this.#libraryBusy = false;
      const mutationError = this.#pendingLibraryMutationError;
      this.#pendingLibraryMutationError = null;
      if (mutationError !== null) {
        queueMicrotask(() => void this.#reloadLibraryAfterMutationFailure(mutationError));
      } else if (attempt !== "error" && this.#libraryRefreshOwed) {
        queueMicrotask(() => void this.doRefreshLibrary());
      } else if (this.#libraryReloadOwed) {
        queueMicrotask(() => void this.#reloadLibraryQuiet());
      }
    }
  }

  async doQueueNewArrivals(): Promise<PlaylistCommandResult | null> {
    return this.doEnqueueMany(this.actionableNewArrivals.map((row) => row.path), "arrivals");
  }

  async doTakePendingImport(): Promise<void> {
    if (this.#importBusy) {
      this.#importPending = true;
      return;
    }
    this.#importBusy = true;
    let result: ImportResult | null = null;
    try {
      result = await takePendingImportCmd();
      if (result.tracks > 0) {
        toast.notify(i18n.t.importedSummary(result.tracks, result.skipped, result.failed));
      } else if (result.skipped > 0 || result.failed > 0) {
        toast.notify(i18n.t.importProblems(result.skipped, result.failed));
      }
      if (result.tracks > 0 || this.#libraryRefreshOwed) {
        this.#markLibraryRefreshOwed();
        await this.doRefreshLibrary();
      }
    } catch (e) {
      this.lastError = String(e);
    } finally {
      this.#importBusy = false;
      if (this.#importPending) {
        this.#importPending = false;
        void this.doTakePendingImport();
      } else if (result?.in_flight) {
        setTimeout(() => void this.doTakePendingImport(), IMPORT_RETRY_MS);
      }
    }
  }

  async loadFlaggedTracks(): Promise<void> {
    const gen = ++this.#flaggedGen;
    try {
      const rows = await listFlaggedTracksCmd();
      if (gen !== this.#flaggedGen) return;
      this.flaggedRows = rows;
    } catch (e) {
      if (gen !== this.#flaggedGen) return;
      this.lastError = String(e);
    }
  }

  #applyFlaggedBarUpdate(updated: TrackRow): void {
    let touched = false;
    const next = this.flaggedRows.map((row) => {
      if (row.path !== updated.path) return row;
      touched = true;
      return {
        ...row,
        intro_bars: updated.intro_bars,
        outro_structure_bars: updated.outro_structure_bars,
        outro_bars: updated.outro_bars,
        intro_manual: updated.intro_manual,
        outro_manual: updated.outro_manual,
        analyzed: updated.analyzed,
      };
    });
    if (touched) this.flaggedRows = next;
  }

  async doSetBars(
    path: string,
    introBars: number | null,
    outroStructureBars: number | null,
    markManual?: boolean,
  ): Promise<TrackRow | null> {
    try {
      const updated = await setBarsCmd(
        path,
        introBars,
        outroStructureBars,
        markManual,
      );
      this.#replaceLibraryRow(updated);
      this.#applyFlaggedBarUpdate(updated);
      void this.#refreshCatalog();
      return updated;
    } catch (e) {
      const error = String(e);
      toast.notify(error);
      await this.#reloadLibraryAfterMutationFailure(error);
      return null;
    }
  }

  async doDismissFlags(trackHash: string, role: string): Promise<number | null> {
    try {
      const n = await dismissFlagsCmd(trackHash, role);
      await this.loadFlaggedTracks();
      return n;
    } catch (e) {
      this.lastError = String(e);
      return null;
    }
  }

  async doUndoLastDismiss(): Promise<boolean> {
    try {
      await undoLastDismissCmd();
      await this.loadFlaggedTracks();
      return true;
    } catch (e) {
      this.lastError = String(e);
      return false;
    }
  }

  async #refreshPlayerNow(): Promise<void> {
    try {
      this.#applyPlayer(await playerState());
      const now = Date.now();
      this.#polledAt = now;
      this.#tickNow = now;
      this.#rescheduleTimers();
    } catch (e) {
      this.lastError = String(e);
    }
  }

  async doAuditionTransition(fromPath: string, toPath: string): Promise<boolean> {
    if (this.playbackRecovery?.kind !== "ready") return false;
    if (!this.dirs) {
      this.lastError = "app directories are not resolved yet";
      return false;
    }
    try {
      await auditionTransitionCmd(
        fromPath,
        toPath,
        this.dirs.music_dir,
        this.dirs.cache_dir,
      );
      await this.#refreshPlayerNow();
      return true;
    } catch (e) {
      this.lastError = String(e);
      return false;
    }
  }

  async doAuditionAgain(): Promise<boolean> {
    if (this.playbackRecovery?.kind !== "ready") return false;
    if (!this.dirs) {
      this.lastError = "app directories are not resolved yet";
      return false;
    }
    try {
      await auditionAgainCmd(this.dirs.music_dir, this.dirs.cache_dir);
      await this.#refreshPlayerNow();
      return true;
    } catch (e) {
      this.lastError = String(e);
      return false;
    }
  }

  async doResumeAutodj(): Promise<boolean> {
    try {
      await resumeAutodjCmd();
      await this.#refreshPlayerNow();
      void this.#pollNow();
      return true;
    } catch (e) {
      this.lastError = String(e);
      return false;
    }
  }

  async doSetMusicDir(): Promise<
    { ok: true; changed: boolean; restartRequired: boolean } | { ok: false; error: string }
  > {
    if (this.playbackRecovery?.kind !== "ready") {
      return { ok: false, error: "playback_recovery_required" };
    }
    try {
      const result = await setMusicDirCmd(i18n.t.pickMusicFolder);
      this.dirs = result.dirs;
      if (result.changed) {
        this.#markLibraryRefreshOwed();
        await this.doRefreshLibrary();
      }
      return { ok: true, changed: result.changed, restartRequired: result.restart_required };
    } catch (e) {
      const message = String(e);
      this.lastError = message;
      return { ok: false, error: message };
    }
  }
}

export const store = new PlayerStore();

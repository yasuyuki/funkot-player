<script lang="ts">
  import { formatDuration } from "../lib/playlist-duration";
  import { store } from "../lib/state.svelte";
  import { openMusicDir, type TrackRow } from "../lib/tauri";
  import { showLibraryEmpty } from "../lib/library-empty";
  import {
    nextLibrarySortKey,
    sortLibraryRows,
    type LibrarySortKey,
  } from "../lib/library-sort";
  import { toast } from "../lib/toast.svelte";
  import { i18n } from "../lib/i18n.svelte";
  import { enqueueManyMessage, musicDirErrorMessage } from "../lib/messages";
  import {
    addAll,
    clearSelection,
    selectAllState,
    toggleSelected,
  } from "../lib/selection";
  import SelectionBar from "./SelectionBar.svelte";
  import { WindowedList } from "../lib/list-window.svelte";
  import PlaylistSource from "./PlaylistSource.svelte";
  import TrackMenu from "./TrackMenu.svelte";
  import { createLongPress, type MenuPoint } from "../lib/track-menu";
  import { tagTargets, tagEditSelection, enqueueSelection } from "../lib/tag-edit";
  import { tagEditorSession } from "../lib/tag-editor.svelte";
  import { buildTagIndex } from "../lib/tag-filter";
  import { active, counter, hasActive, matches, textHaystack, type Searchable } from "../lib/search-query";
  import { libraryView } from "../lib/library-view.svelte";
  import SearchEntry from "./SearchEntry.svelte";
  import SearchConditions from "./SearchConditions.svelte";
  import NearFeedback from "./NearFeedback.svelte";
  import { rowMarks } from "../lib/row-marks";

  let t = $derived(i18n.t);

  let toolbar = $state<HTMLElement | null>(null);
  let toolbarHeight = $state(0);
  let paneHeight = $state(0);
  $effect(() => {
    const pane = toolbar?.closest<HTMLElement>(".pane");
    if (!pane) return;
    const observer = new ResizeObserver(() => (paneHeight = pane.clientHeight));
    observer.observe(pane);
    return () => observer.disconnect();
  });
  // The toolbar stays in view only while the list keeps most of the pane (large text, short
  // screens); otherwise it scrolls away with the list so the list and the condition list stay reachable.
  let sticky = $derived(paneHeight > 0 && toolbarHeight <= paneHeight * 0.4);
  // Rows scrolled into view (focus, results next to a row) land below the sticky toolbar.
  $effect(() => {
    const pane = toolbar?.closest<HTMLElement>(".pane");
    if (pane) pane.style.scrollPaddingTop = sticky ? `${toolbarHeight + 4}px` : "";
  });
  let sortKey = $state<LibrarySortKey>("recent");
  let newOnly = $state(false);
  let tagIndex = $derived(buildTagIndex(store.libraryList, store.trackTags));
  let searchable = $derived(store.libraryList.map((row): Searchable & { row: TrackRow } => ({ row, path: row.path, hay: textHaystack(row.title, row.artist, store.relName(row.path)) })));
  let shownBase = $derived(newOnly ? searchable.filter((s) => store.newArrivalPaths.has(s.path)) : searchable);
  let countAll = $derived(counter(tagIndex, searchable));
  let countShown = $derived(counter(tagIndex, shownBase));
  let pendingNoYear = $derived(shownBase.filter((s) => {
    const state = tagIndex.tracks.get(s.path)?.state;
    return !!state && state.metadata_status === "pending" && state.manual.year.mode !== "unset" && !state.effective.some((tag) => tag.kind === "year");
  }).length);
  let busy = $state<Record<string, boolean>>({});
  let selectMode = $state(false);
  let selected = $state<Set<string>>(new Set());
  let addManyBusy = $state(false);
  let openMusicBusy = $state(false);
  let setMusicBusy = $state(false);
  let menu = $state<{ path: string; at: MenuPoint } | null>(null);
  const press = createLongPress<string>((path, at) => {
    menu = { path, at };
  });

  let analysis = $derived(store.analysis);
  let libraryScan = $derived(store.libraryScan);
  let musicDirNeeded = $derived(!!store.dirs?.music_dir_needed);
  let libraryEmpty = $derived(
    showLibraryEmpty(store.libraryList.length, musicDirNeeded, libraryScan),
  );
  let musicDirConfigurable = $derived(!!store.dirs?.music_dir_configurable);

  let marks = $derived(rowMarks(store.libraryList));
  let rows = $derived.by(() => {
    const a = active(libraryView.query);
    return sortLibraryRows(shownBase.filter((s) => matches(tagIndex, s, a)).map((s) => s.row), sortKey);
  });
  $effect(() => { libraryView.resultCount = rows.length; });
  let filtered = $derived(newOnly || hasActive(active(libraryView.query)));
  // Hundreds of tracks: mount only the rows near the view.
  const win = new WindowedList(48);
  let shown = $derived(win.range(rows.map((row) => row.path)));
  function yearOf(path: string): string | null {
    return tagIndex.tracks.get(path)?.state?.effective.find((tag) => tag.kind === "year")?.value ?? null;
  }

  const firstRowOpen = () => document.querySelector<HTMLElement>('.library li.row[aria-posinset="1"] .row-open');

  function focusFirstRow() {
    if (rows.length > 0 && !firstRowOpen()) {
      // Only rows near the view are mounted: bring the top of the list back first.
      document.querySelector(".library .list")?.scrollIntoView({ block: "start" });
      requestAnimationFrame(() => requestAnimationFrame(() => (firstRowOpen() ?? document.querySelector<HTMLElement>(".library .search"))?.focus()));
      return;
    }
    (firstRowOpen() ?? document.querySelector<HTMLElement>(".library .search"))?.focus();
  }

  let enqueuePaths = $derived(enqueueSelection(sortLibraryRows(store.libraryList, sortKey), selected, store.allowNonFunkot));

  let visiblePaths = $derived(rows.map((r) => r.path));

  let selectedCount = $derived(selected.size);
  let tagSelectedRows = $derived(tagEditSelection(rows, selected));
  let enqueueCount = $derived(enqueuePaths.length);
  let visibleTagCount = $derived(tagSelectedRows.filter((row) => {
    const state = store.trackTags?.tracks[row.path];
    return !!state?.content_hash && state.content_hash === row.content_hash;
  }).length);
  let allState = $derived(selectAllState(selected, visiblePaths));

  function toggleSort() {
    sortKey = nextLibrarySortKey(sortKey);
  }

  function toggleNewOnly() {
    newOnly = !newOnly;
  }

  function toggleSelectMode() {
    selectMode = !selectMode;
    if (!selectMode) selected = clearSelection();
  }

  function onToggleRow(path: string) {
    selected = toggleSelected(selected, path);
  }
  function openTagEditor(rowsToEdit: TrackRow[], title: string, opener: HTMLElement | null) {
    const snapshot = store.trackTags;
    const unavailable = () => libraryView.show({ at: "selection", tone: "error", message: t.tagError("identity_unavailable") });
    if (!snapshot) { unavailable(); return; }
    const targets = tagTargets(rowsToEdit, snapshot);
    if (targets.length !== rowsToEdit.length) { unavailable(); return; }
    tagEditorSession.open({ targets, revision: snapshot.revision, title, initialStates: targets.map((target) => snapshot.tracks[target.path]!), opener });
  }

  async function onAddSelected() {
    if (addManyBusy) return;
    const paths = enqueuePaths;
    if (paths.length === 0) return;
    const destination = store.destinationLabel;
    addManyBusy = true;
    try {
      const result = await store.doEnqueueMany(paths);
      if (result) {
        libraryView.show({ at: "selection", tone: "ok", message: t.playlistAddResult(enqueueManyMessage(t, result), destination) });
        selected = clearSelection();
      } else libraryView.show({ at: "selection", tone: "error", message: t.playlistError(store.lastError ?? "busy") });
    } finally {
      addManyBusy = false;
    }
  }

  async function onAdd(path: string) {
    if (busy[path]) return;
    const destination = store.destinationLabel;
    const sourceId = store.queue?.source?.playlist_id;
    busy = { ...busy, [path]: true };
    try {
      const result = await store.doEnqueue(path);
      const landed = result?.added === 1 && result.rejected === 0 && result.skipped === 0 && store.queue?.source?.playlist_id === sourceId;
      const position = landed ? store.positionInDestination(path) : null;
      libraryView.show(result
        ? { at: "row", path, tone: "ok", message: position ? t.playlistAddedAt(destination, position) : t.playlistAddResult(enqueueManyMessage(t, result), destination) }
        : { at: "row", path, tone: "error", message: t.playlistError(store.lastError ?? "busy") });
    } finally {
      const next = { ...busy };
      delete next[path];
      busy = next;
    }
  }

  function isNonFunkot(row: TrackRow): boolean {
    return row.analyzed && !row.is_funkot;
  }

  function gated(row: TrackRow): boolean {
    return isNonFunkot(row) && !store.allowNonFunkot;
  }

  function addDisabled(row: TrackRow): boolean {
    return !!busy[row.path] || gated(row) || !store.canAddToSource;
  }

  async function onSetMusicDir() {
    if (setMusicBusy) return;
    setMusicBusy = true;
    try {
      const result = await store.doSetMusicDir();
      if (!result.ok) {
        toast.notify(musicDirErrorMessage(t, result.error));
      } else if (!result.changed) {
        toast.notify(t.musicDirUnchanged);
      } else if (result.restartRequired) {
        toast.notify(t.musicDirChangedRestart(store.dirs?.music_dir ?? ""));
      } else {
        toast.notify(t.musicDirChanged(store.dirs?.music_dir ?? ""));
      }
    } finally {
      setMusicBusy = false;
    }
  }

  async function onOpenMusicDir() {
    if (openMusicBusy) return;
    openMusicBusy = true;
    try {
      const path = await openMusicDir();
      toast.notify(path);
    } catch (err) {
      toast.notify(String(err));
    } finally {
      openMusicBusy = false;
    }
  }
</script>

<section class="library">
  <div class="toolbar" class:sticky bind:this={toolbar} bind:clientHeight={toolbarHeight}>
    <h2 class="sr-only">{t.libraryHeading}</h2>
    <SearchEntry index={tagIndex} {countAll} {countShown} />
    <div class="count-line">
      <p class="count" aria-live="off"><span class="count-num">{rows.length.toLocaleString(i18n.locale)}</span><span class="count-unit">{t.countUnit}</span><span class="count-scope">{filtered ? t.countScopeFiltered : t.countScopeAll}</span></p>
      <div class="views">
        <button type="button" class="quiet filter" aria-pressed={newOnly} onclick={toggleNewOnly}>{t.newOnly}</button>
        <button type="button" class="quiet sort" onclick={toggleSort}>{sortKey === "recent" ? t.sortRecent : sortKey === "title" ? t.sortTitle : t.sortArtist}</button>
        <button type="button" class="quiet filter select" aria-pressed={selectMode} aria-label={t.selectModeLabel} onclick={toggleSelectMode}>{t.selectMode}</button>
      </div>
    </div>
    <div class="dest"><PlaylistSource compact /></div>
    {#if selectMode}
      <SelectionBar
        totalSelected={selectedCount}
        {enqueueCount}
        {visibleTagCount}
        tagUnavailable={visibleTagCount !== tagSelectedRows.length}
        {allState}
        busy={addManyBusy}
        addDisabled={!store.canAddToSource}
        addLabel={t.playlistAddLabel(t.playlistTrackCount(enqueueCount), store.destinationLabel)}
        onSelectAll={() => (selected = addAll(selected, visiblePaths))}
        onClear={() => (selected = clearSelection())}
        onAdd={onAddSelected}
        onEditTags={(event) => openTagEditor(
          tagSelectedRows,
          tagSelectedRows.length === 1
            ? (tagSelectedRows[0]?.title || store.relName(tagSelectedRows[0]?.path ?? ""))
            : t.selectedCount(tagSelectedRows.length),
          event.currentTarget as HTMLElement,
        )}
      />
    {/if}
  </div>
  <NearFeedback at="selection" />

  <SearchConditions {countShown} resultCount={rows.length} {pendingNoYear} {newOnly} onshow={focusFirstRow} />

  {#if !store.trackTags || !store.trackTags.ready}<p class="progress" role="status">{t.tagMetadataStatus("pending")}</p>{/if}
  {#if store.trackTagsError}<p class="progress" role="alert">{t.tagFilterLoadFailed}</p>{/if}

  {#if libraryScan && !musicDirNeeded}
    <p class="progress">
      {#if libraryScan.phase === "walking"}
        {t.scanningWalking}
      {:else}
        {t.scanningHashing(libraryScan.found, libraryScan.done)}
      {/if}
    </p>
  {/if}
  {#if analysis}
    <p class="progress">{t.analyzing(analysis.done, analysis.total, analysis.name)}</p>
  {/if}

  {#if musicDirNeeded}
    <div class="empty">
      <p class="empty-title">{t.pickMusicFolderPrompt}</p>
      <div class="empty-actions">
        {#if musicDirConfigurable}
          <button
            type="button"
            class="set-music primary"
            disabled={setMusicBusy}
            onclick={onSetMusicDir}
          >{t.pickMusicFolder}</button>
        {/if}
      </div>
    </div>
  {:else if libraryEmpty}
    <div class="empty">
      <p class="empty-title">{t.noTracks}</p>
      {#if musicDirConfigurable}
        <p class="empty-hint">{t.emptyHintDesktop}</p>
        <button
          type="button"
          class="open-music"
          disabled={openMusicBusy}
          onclick={onOpenMusicDir}
        >{t.openMusicFolder}</button>
      {:else}
        <p class="empty-hint">{t.emptyHintAndroid}</p>
      {/if}
    </div>
  {:else}
    <ul class="list" {@attach win.list} style:padding-top="{shown.before}px" style:padding-bottom="{shown.after}px">
      {#each rows.slice(shown.first, shown.last) as row, offset (row.path)}
        {@const mark = marks.get(row.path)}
        {@const year = yearOf(row.path)}
        <li
          {@attach win.row(row.path)}
          aria-setsize={rows.length}
          aria-posinset={shown.first + offset + 1}
          class="row"
          class:non-funkot={isNonFunkot(row)}
          class:current={libraryView.detailPath === row.path}
          data-path={row.path}
          onpointerdown={(e) => press.down(e, row.path)}
          onpointermove={press.move}
          onpointerup={press.cancel}
          onpointercancel={press.cancel}
          oncontextmenu={(e) => press.context(e, row.path)}
        >
          {#if selectMode}
            <input
              type="checkbox"
              class="pick"
              checked={selected.has(row.path)}
              onchange={() => onToggleRow(row.path)}
              aria-label={t.selectTrackLabel(row.title)}
            />
          {/if}
          <button type="button" class="quiet text row-open" aria-current={libraryView.detailPath === row.path ? "true" : undefined}
            onclick={() => (selectMode ? onToggleRow(row.path) : libraryView.openDetail(row.path))}>
            <div class="title">
              <span class="title-text">{row.title}</span>
              {#if store.isNewArrival(row.path)}
                <span class="new-badge">NEW</span>
              {/if}
            </div>
            {#if selectMode && (!row.content_hash || store.trackTags?.tracks[row.path]?.content_hash !== row.content_hash)}
              <span class="identity-unavailable">{t.tagIdentityUnavailable}</span>
            {/if}
            <div class="sub">
              <span class="artist">{row.artist || t.noLabel}</span>
              {#if mark?.sameName}<span class="mark name">{t.rowSameName(mark.format, mark.sameName)}</span>{/if}
              {#if mark?.sameContent}<span class="mark copy">{t.rowSameContent(mark.sameContent)}</span>{/if}
              <span class="year" aria-label={year ? undefined : t.tagUnset}>{year ?? "—"}</span>
              <span class="dur">{formatDuration(row.duration_secs)}</span>
            </div>
          </button>
          {#if !selectMode}
            <button
              type="button"
              class="add quiet icon-button"
              disabled={addDisabled(row)}
              onclick={() => onAdd(row.path)}
              aria-label={t.playlistAddLabel(row.title, store.destinationLabel || t.playlistNormal)}
            >{#if libraryView.feedbackAt("row", row.path)?.tone === "ok"}<svg class="plus" viewBox="0 0 24 24" aria-hidden="true" focusable="false"><path d="M9.5 16.2 5.3 12l-1.1 1.1 5.3 5.3L20 7.9l-1.1-1.1z" fill="currentColor" /></svg>{:else}<svg class="plus" viewBox="0 0 24 24" aria-hidden="true" focusable="false"><path d="M11.25 4h1.5v7.25H20v1.5h-7.25V20h-1.5v-7.25H4v-1.5h7.25z" fill="currentColor" /></svg>{/if}</button>
          {/if}
          {#if libraryView.feedback?.at === "row" && libraryView.feedback.path === row.path}
            <NearFeedback at="row" path={row.path} />
          {/if}
        </li>
      {/each}
    </ul>
  {/if}

  {#if menu}
    <TrackMenu path={menu.path} at={menu.at} onclose={() => (menu = null)} />
  {/if}
</section>

<style>
  .toolbar {
    position: static;
    top: 0;
    z-index: 5;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-sm);
    padding: var(--space-md) 0 0;
    background: var(--color-bg);
  }
  .toolbar.sticky { position: sticky; }
  .toolbar > :global(.entry) { flex: 1 1 100%; }
  .toolbar :global(.bar) { order: 6; }

  .count-line { flex: 1 1 100%; display: flex; flex-wrap: wrap; align-items: baseline; justify-content: space-between; gap: var(--space-xs) var(--space-md); border-bottom: 2px solid var(--color-text); padding-bottom: var(--space-xs); }
  .count { margin: 0; display: flex; align-items: baseline; gap: var(--space-xs); min-width: 0; }
  .count-num { font-size: var(--font-size-md); font-weight: 700; color: var(--color-text); font-variant-numeric: tabular-nums; }
  .count-unit { font-size: var(--font-size-sm); font-weight: 700; }
  .count-scope { font-size: var(--font-size-sm); color: var(--color-text-dim); }
  .views { display: flex; flex-wrap: wrap; gap: var(--space-xs); }
  .views button { font-weight: 500; color: var(--color-text-dim); }
  .views button[aria-pressed="true"] { background: transparent; color: var(--color-text); font-weight: 700; box-shadow: inset 0 -2px 0 var(--color-ink-pink); border-radius: 0; }

  .dest { display: none; flex: 1 1 100%; min-width: 0; }
  .dest :global(.compact) { max-width: 100%; }
  .dest :global(.destination) { display: none; }
  .dest :global(.choose)::before { content: "+ → "; color: var(--color-text-dim); }

  @container shell not (min-width: 48rem) {
    .dest { display: block; }
  }

  .pick {
    flex: 0 0 auto;
    width: 1.2rem;
    height: 1.2rem;
    margin: 0;
    accent-color: var(--color-accent-bg);
  }

  .identity-unavailable { font-size: var(--font-size-sm); color: var(--color-text-dim); overflow-wrap: anywhere; }

  .progress {
    margin: var(--space-sm) 0;
    font-size: var(--font-size-sm);
    color: var(--color-status-starting);
  }

  .empty {
    margin: var(--space-md) 0 0;
    padding: var(--space-md);
    color: var(--color-text-dim);
    font-size: var(--font-size-sm);
    border: 1px dashed var(--color-border);
    border-radius: var(--radius-sm);
  }
  .empty-title { margin: 0 0 var(--space-sm); font-size: var(--font-size-md); font-weight: 700; color: var(--color-text); }
  .empty-hint { margin: 0 0 var(--space-md); line-height: 1.4; }
  .empty-actions { display: flex; flex-wrap: wrap; gap: var(--space-sm); }
  .set-music, .open-music { width: auto; }

  .list { list-style: none; margin: 0 calc(-1 * var(--space-sm)); padding: 0; }

  /* Two lines: the title runs up to +, then artist with year and length in their columns. */
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-xs);
    min-height: var(--row-min);
    box-sizing: border-box;
    padding: 1px 0;
    border-bottom: 1px solid var(--color-border);
    user-select: none;
    -webkit-user-select: none;
  }
  .row.non-funkot { color: var(--color-text-dim); }
  .row.current { background: var(--color-panel-bg); box-shadow: inset 3px 0 0 var(--color-ink-pink); }

  .text {
    display: block;
    min-width: 0;
    flex: 1 1 0;
    width: auto;
    /* The row keeps its height: its own 1px padding and border are outside the button. */
    min-height: calc(var(--row-min) - 3px);
    padding: 2px var(--space-sm);
    border-block-width: 0;
    border-radius: 0;
    text-align: start;
    color: inherit;
    font-weight: 400;
  }
  .text:hover:not(:disabled) { background: var(--color-hover-bg); border-color: transparent; }

  .title { display: flex; align-items: center; gap: var(--space-sm); font-size: var(--track-title-size); font-weight: 700; line-height: 1.3; min-width: 0; }
  .title-text { min-width: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }

  .new-badge {
    flex: 0 0 auto;
    font-size: 0.6rem;
    font-weight: 700;
    letter-spacing: 0.04em;
    line-height: 1.4;
    padding: 0 0.3rem;
    border-radius: var(--radius-pill);
    background: var(--color-new-arrival-badge-bg);
    color: var(--color-new-arrival-badge-text);
  }

  .sub { display: flex; align-items: center; gap: var(--space-sm) var(--space-md); font-size: var(--font-size-sm); color: var(--color-text-dim); line-height: 1.3; min-width: 0; }
  .mark { flex: none; padding: 0 0.4em; border-radius: 4px; font-size: 0.72rem; font-weight: 700; line-height: 1.5; white-space: nowrap; }
  .mark.name { background: var(--color-mark); color: #1d1b4b; }
  .mark.copy { background: var(--color-pressed-bg); color: var(--color-text); }
  .artist { min-width: 0; flex: 1 1 auto; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }

  .year, .dur { flex: 0 0 auto; font-size: var(--font-size-sm); color: var(--color-text-dim); font-variant-numeric: tabular-nums; text-align: end; }
  .year { min-width: 2.75rem; }
  .dur { min-width: 3.25rem; }

  /* A thin + in the add-target colour; the circle appears on hover and focus. */
  .add { flex: 0 0 auto; display: grid; place-items: center; padding: 0; background: transparent; border-color: transparent; color: var(--color-ink-blue); }
  .plus { width: 1.15rem; height: 1.15rem; }
  .add:hover:not(:disabled) { background: transparent; border-color: var(--color-ink-blue); }
  .add:disabled { background: transparent; color: var(--color-disabled-text); }
</style>

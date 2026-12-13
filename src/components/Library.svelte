<script lang="ts">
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
  import PlaylistSource from "./PlaylistSource.svelte";
  import TrackMenu from "./TrackMenu.svelte";
  import { createLongPress, type MenuPoint } from "../lib/track-menu";
  import { tagTargets, tagEditSelection, enqueueSelection } from "../lib/tag-edit";
  import { tagEditorSession } from "../lib/tag-editor.svelte";
  import { buildTagIndex } from "../lib/tag-filter";
  import { active, counter, matches, textHaystack, type Searchable } from "../lib/search-query";
  import { libraryView } from "../lib/library-view.svelte";
  import SearchEntry from "./SearchEntry.svelte";
  import SearchConditions from "./SearchConditions.svelte";
  import NearFeedback from "./NearFeedback.svelte";
  import TagChips from "./TagChips.svelte";
  import FavoriteButton from "./FavoriteButton.svelte";

  let t = $derived(i18n.t);

  let viewOpen = $state(false);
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

  function formatDuration(secs: number | null): string {
    if (secs === null || secs === undefined) return "-";
    const m = Math.floor(secs / 60);
    const s = secs % 60;
    return `${m}:${String(s).padStart(2, "0")}`;
  }

  let rows = $derived.by(() => {
    const a = active(libraryView.query);
    return sortLibraryRows(shownBase.filter((s) => matches(tagIndex, s, a)).map((s) => s.row), sortKey);
  });
  $effect(() => { libraryView.resultCount = rows.length; });

  function focusFirstRow() {
    (document.querySelector<HTMLElement>(".library .row-open") ?? document.querySelector<HTMLElement>(".library .search"))?.focus();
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
    busy = { ...busy, [path]: true };
    try {
      const result = await store.doEnqueue(path);
      libraryView.show(result
        ? { at: "row", path, tone: "ok", message: t.playlistAddResult(enqueueManyMessage(t, result), destination) }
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
    <h2 class="heading">{t.libraryHeading}</h2>
    <SearchEntry index={tagIndex} {countAll} {countShown} />
    <button type="button" class="filter view-toggle" class:on={newOnly} aria-expanded={viewOpen || libraryView.sheetOpen}
      aria-controls="library-view-options" onclick={() => (viewOpen = !viewOpen)}>{t.viewOptions}</button>
    <div class="secondary" id="library-view-options" class:on={newOnly} class:shown={viewOpen || libraryView.sheetOpen}>
    <button
      type="button"
      class="filter"
      class:on={newOnly}
      aria-pressed={newOnly}
      onclick={toggleNewOnly}
    >{t.newOnly}</button>
    <button type="button" class="sort" onclick={toggleSort}>
      {sortKey === "recent" ? t.sortRecent : sortKey === "title" ? t.sortTitle : t.sortArtist}
    </button>
    </div>
    <button
      type="button"
      class="filter"
      class:on={selectMode}
      aria-pressed={selectMode}
      aria-label={t.selectModeLabel}
      onclick={toggleSelectMode}
    >{t.selectMode}</button>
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
    <ul class="list">
      {#each rows as row (row.path)}
        <li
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
              <TagChips state={tagIndex.tracks.get(row.path)?.state ?? null} />
              <span class="dur">{formatDuration(row.duration_secs)}</span>
            </div>
          </button>
          {#if !selectMode}
            <FavoriteButton path={row.path} contentHash={row.content_hash} title={row.title} />
            <button
              type="button"
              class="add primary icon-button"
              disabled={addDisabled(row)}
              onclick={() => onAdd(row.path)}
              aria-label={t.playlistAddLabel(row.title, store.destinationLabel || t.playlistNormal)}
            >+</button>
          {/if}
          <NearFeedback at="row" path={row.path} />
        </li>
      {/each}
    </ul>
  {/if}

  {#if menu}
    <TrackMenu path={menu.path} at={menu.at} onclose={() => (menu = null)} />
  {/if}
</section>

<style>
  .heading {
    margin: 0;
    font-size: var(--font-size-md);
    font-weight: 600;
    color: var(--color-text);
  }

  .toolbar {
    position: static;
    top: 0;
    z-index: 5;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-sm);
    padding: var(--space-sm) 0;
    background: var(--color-bg);
  }
  .toolbar.sticky { position: sticky; }
  .secondary { display: flex; gap: var(--space-sm); }
  .view-toggle { display: none; }
  .toolbar :global(.bar) { order: 6; }
  .dest { display: none; flex: 0 1 9rem; min-width: 0; }
  .dest :global(.compact) { max-width: 100%; }
  .dest :global(.destination) { display: none; }
  .dest :global(.choose)::before { content: "+ → "; color: var(--color-text-dim); }

  @container shell not (min-width: 48rem) {
    .heading { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
    .dest { display: block; }
    .secondary { display: none; order: 4; flex-basis: 100%; }
    .secondary.shown { display: flex; }
    .view-toggle { display: block; }
  }

  .pick {
    flex: 0 0 auto;
    width: 1.2rem;
    height: 1.2rem;
    margin: 0;
    accent-color: var(--color-accent-bg);
  }

  .identity-unavailable { font-size: var(--font-size-sm); color: var(--color-text-dim); overflow-wrap: anywhere; }

  .filter,
  .sort {
    width: auto;
    flex: 0 0 auto;
  }

  .filter.on {
    outline: 2px solid var(--color-accent-text);
    outline-offset: -2px;
  }

  .progress {
    margin: 0 0 var(--space-sm);
    font-size: var(--font-size-sm);
    color: var(--color-status-starting);
  }

  .empty {
    margin: 0;
    padding: var(--space-md);
    color: var(--color-text-dim);
    font-size: var(--font-size-sm);
    border: 1px dashed var(--color-border);
    border-radius: var(--radius-sm);
  }

  .empty-title {
    margin: 0 0 var(--space-sm);
    font-size: var(--font-size-md);
    font-weight: 600;
    color: var(--color-text);
  }

  .empty-hint {
    margin: 0 0 var(--space-md);
    line-height: 1.4;
  }

  .empty-actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-sm);
  }

  .set-music,
  .open-music {
    width: auto;
  }

  .open-music:disabled {
    background: var(--color-transport-disabled-bg);
    color: var(--color-transport-disabled-text);
  }

  .list {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-md);
    min-height: var(--row-min);
    box-sizing: border-box;
    padding: 1px 0;
    border-bottom: 1px solid var(--color-border);
    user-select: none;
    -webkit-user-select: none;
  }

  .row.non-funkot {
    color: var(--color-text-dim);
  }

  .text {
    display: block;
    min-width: 0;
    flex: 1 1 0;
    width: auto;
    /* The row keeps its height: its own 1px padding and border are outside the button. */
    min-height: calc(var(--row-min) - 3px);
    padding: 0;
    border-block-width: 0;
    text-align: start;
    color: inherit;
  }
  .row.current { background: var(--color-hover-bg); box-shadow: inset 3px 0 0 var(--color-accent-text); }

  .title {
    display: flex;
    align-items: center;
    gap: var(--space-sm);
    font-size: var(--font-size-md);
    line-height: 1.25;
    min-width: 0;
  }

  .title-text {
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .new-badge {
    flex: 0 0 auto;
    font-size: 0.7rem;
    font-weight: 700;
    letter-spacing: 0.04em;
    padding: 0.1rem 0.35rem;
    border-radius: var(--radius-sm);
    background: var(--color-new-arrival-badge-bg);
    color: var(--color-new-arrival-badge-text);
  }

  .sub {
    display: flex;
    gap: var(--space-md);
    font-size: var(--font-size-sm);
    color: var(--color-text-dim);
    line-height: 1.25;
  }
  .sub :global(.tag-summary) { margin: 0; flex: 0 1 auto; min-width: 0; max-width: 55%; }

  .artist {
    min-width: 0;
    flex: 1 1 45%;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .dur {
    flex: 0 0 auto;
    font-variant-numeric: tabular-nums;
  }

  .add {
    width: auto;
    flex: 0 0 auto;
  }

  .add:disabled {
    background: var(--color-transport-disabled-bg);
    color: var(--color-transport-disabled-text);
  }

</style>

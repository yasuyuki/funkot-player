<script lang="ts">
  import { store } from "../lib/state.svelte";
  import { i18n } from "../lib/i18n.svelte";
  import { enqueueManyMessage } from "../lib/messages";
  import { toast } from "../lib/toast.svelte";
  import type { PlayedTrackRow, PlayLogRow } from "../lib/tauri";
  import {
    calendarDaysAgo,
    groupPlaysByDay,
    playedOnly,
    selectablePaths,
  } from "../lib/play-history";
  import {
    addAll,
    clearSelection,
    selectAllState,
    selectedInOrder,
    toggleSelected,
  } from "../lib/selection";
  import SelectionBar from "./SelectionBar.svelte";
  import { groupedKeys, groupHeaderKey, groupSlices } from "../lib/list-window";
  import { WindowedList } from "../lib/list-window.svelte";
  import PlaylistSource from "./PlaylistSource.svelte";
  import TrackMenu from "./TrackMenu.svelte";
  import { createLongPress, type MenuPoint } from "../lib/track-menu";

  let t = $derived(i18n.t);

  type HistoryMenuTarget =
    | {
        kind: "track";
        track_hash: string;
        path: string | null;
        title: string;
      }
    | {
        kind: "log";
        at_ms: number;
        track_hash: string;
        path: string | null;
        title: string;
      };

  let view = $state<"tracks" | "log">("tracks");
  let selectMode = $state(false);
  let selected = $state<Set<string>>(new Set());
  let addManyBusy = $state(false);
  let menu = $state<(HistoryMenuTarget & { at: MenuPoint }) | null>(null);
  const press = createLongPress<HistoryMenuTarget>((target, at) => {
    menu = { ...target, at };
  });

  function onTrackRowPointerDown(e: PointerEvent, row: PlayedTrackRow) {
    press.down(e, {
      kind: "track",
      track_hash: row.track_hash,
      path: row.path,
      title: titleOf(row),
    });
  }

  function onTrackRowContextMenu(e: MouseEvent, row: PlayedTrackRow) {
    press.context(e, {
      kind: "track",
      track_hash: row.track_hash,
      path: row.path,
      title: titleOf(row),
    });
  }

  function onLogRowPointerDown(e: PointerEvent, row: PlayLogRow) {
    press.down(e, {
      kind: "log",
      at_ms: row.at_ms,
      track_hash: row.track_hash,
      path: row.path,
      title: titleOf(row),
    });
  }

  function onLogRowContextMenu(e: MouseEvent, row: PlayLogRow) {
    press.context(e, {
      kind: "log",
      at_ms: row.at_ms,
      track_hash: row.track_hash,
      path: row.path,
      title: titleOf(row),
    });
  }

  async function clearCurrentTrackPlayCount() {
    if (!menu || menu.kind !== "track") return;
    const hash = menu.track_hash;
    if (!window.confirm(t.confirmClearTrackPlayCount(menu.title))) return;
    const ok = await store.doClearTrackPlayCount(hash);
    if (ok) {
      toast.notify(t.clearedTrackPlayCount);
    } else {
      toast.notify(store.lastError ?? t.clearTrackPlayCountFailed);
    }
  }

  async function removeCurrentPlayLogEntry() {
    if (!menu || menu.kind !== "log") return;
    const atMs = menu.at_ms;
    if (!window.confirm(t.confirmRemovePlayLogEntry(menu.title, formatPlayedAt(atMs)))) return;
    const ok = await store.doRemovePlayLogEntry(atMs);
    if (ok) {
      toast.notify(t.removedTrackFromPlayLog);
    } else {
      toast.notify(store.lastError ?? t.removeTrackFromPlayLogFailed);
    }
  }

  $effect(() => {
    void store.loadPlayHistory(store.player?.history_revision ?? null);
  });

  let history = $derived(store.playHistory);
  let tracks = $derived(playedOnly(history?.tracks ?? []));
  let days = $derived(groupPlaysByDay(history?.log ?? []));

  // Every play is kept: mount only the rows near the view.
  const win = new WindowedList(40);
  let keyedDays = $derived(days.map((day) => ({
    key: day.key,
    rows: day.rows.map((row, index) => ({ key: `${row.at_ms}:${row.track_hash}:${index}`, row })),
  })));
  let shown = $derived(win.range(view === "tracks" ? tracks.map((row) => row.track_hash) : groupedKeys(keyedDays)));

  let now = $derived.by(() => {
    void history;
    return Date.now();
  });

  let addOrder = $derived(
    view === "tracks" ? selectablePaths(tracks) : selectablePaths(history?.log ?? []),
  );
  let selectedCount = $derived(selectedInOrder(selected, addOrder).length);
  let allState = $derived(selectAllState(selected, addOrder));

  let timeFmt = $derived(new Intl.DateTimeFormat(i18n.locale, { hour: "2-digit", minute: "2-digit" }));
  let dateFmt = $derived(new Intl.DateTimeFormat(i18n.locale));

  function formatTime(atMs: number): string {
    return timeFmt.format(atMs);
  }

  function formatPlayedAt(atMs: number): string {
    const time = formatTime(atMs);
    const days = calendarDaysAgo(atMs, now);
    if (days === 0) return t.playedToday(time);
    if (days === 1) return t.playedYesterday(time);
    return `${dateFmt.format(atMs)} ${time}`;
  }

  function formatDayHeading(atMs: number): string {
    const days = calendarDaysAgo(atMs, now);
    if (days === 0) return t.playedToday("").trim();
    if (days === 1) return t.playedYesterday("").trim();
    return dateFmt.format(atMs);
  }

  function setView(next: "tracks" | "log") {
    if (view === next) return;
    view = next;
    selected = clearSelection();
    menu = null;
  }

  function toggleSelectMode() {
    selectMode = !selectMode;
    if (!selectMode) selected = clearSelection();
  }

  function titleOf(row: { title: string; missing: boolean }): string {
    return row.missing ? t.missingTrack : row.title;
  }

  async function onAddSelected() {
    if (addManyBusy) return;
    const paths = selectedInOrder(selected, addOrder);
    if (paths.length === 0) return;
    const destination = store.destinationLabel;
    addManyBusy = true;
    try {
      const result = await store.doEnqueueMany(paths);
      if (result) {
        toast.notify(t.playlistAddResult(enqueueManyMessage(t, result), destination));
        selected = clearSelection();
      } else toast.notify(t.playlistError(store.lastError ?? "busy"));
    } finally {
      addManyBusy = false;
    }
  }
</script>

<section class="history">
  <div class="toolbar">
    <h2 class="heading">{t.historyHeading}</h2>
    <div class="views" role="tablist" aria-label={t.historyHeading}>
      <button
        type="button"
        class="view"
        class:active={view === "tracks"}
        role="tab"
        aria-selected={view === "tracks"}
        onclick={() => setView("tracks")}
      >{t.historyByTrack}</button>
      <button
        type="button"
        class="view"
        class:active={view === "log"}
        role="tab"
        aria-selected={view === "log"}
        onclick={() => setView("log")}
      >{t.historyByTime}</button>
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
        count={selectedCount}
        {allState}
        busy={addManyBusy}
        addDisabled={!store.canAddToSource}
        addLabel={t.playlistAddLabel(t.playlistTrackCount(selectedCount), store.destinationLabel)}
        onSelectAll={() => (selected = addAll(selected, addOrder))}
        onClear={() => (selected = clearSelection())}
        onAdd={onAddSelected}
      />
    {/if}
  </div>

  {#if view === "tracks"}
    {#if tracks.length === 0}
      <p class="empty">{t.historyEmpty}</p>
    {:else}
      <!-- Spacers, not padding: a padding change stops the browser from holding the view when a play is added above. -->
      <ul class="list" {@attach win.list}>
        <li role="presentation" style:height="{shown.before}px"></li>
        {#each tracks.slice(shown.first, shown.last) as row, offset (row.track_hash)}
          <li
            {@attach win.row(row.track_hash)}
            aria-setsize={tracks.length}
            aria-posinset={shown.first + offset + 1}
            class="row"
            class:missing={row.missing}
            onpointerdown={(e) => onTrackRowPointerDown(e, row)}
            onpointermove={press.move}
            onpointerup={press.cancel}
            onpointercancel={press.cancel}
            oncontextmenu={(e) => onTrackRowContextMenu(e, row)}
          >
            {#if selectMode}
              <input
                type="checkbox"
                class="pick"
                checked={row.path !== null && selected.has(row.path)}
                disabled={row.missing || row.path === null}
                onchange={() => row.path && (selected = toggleSelected(selected, row.path))}
                aria-label={t.selectTrackLabel(titleOf(row))}
              />
            {/if}
            <div class="text">
              <div class="title">{titleOf(row)}</div>
              <div class="sub">
                <span class="artist">{row.artist || t.noLabel}</span>
                <span class="when">{formatPlayedAt(row.last_played_ms)}</span>
              </div>
            </div>
            <span class="count">{t.playCount(row.count)}</span>
          </li>
        {/each}
        <li role="presentation" style:height="{shown.after}px"></li>
      </ul>
    {/if}
  {:else if days.length === 0}
    <p class="empty">{t.historyLogEmpty}</p>
  {:else}
    <div {@attach win.list}>
      <div style:height="{shown.before}px"></div>
      {#each groupSlices(keyedDays, shown) as part (keyedDays[part.group].key)}
        {@const day = keyedDays[part.group]}
        {#if part.header}
          <h3 class="day" {@attach win.row(groupHeaderKey(day.key))}>{formatDayHeading(day.rows[0].row.at_ms)}</h3>
        {/if}
        {#if part.last > part.first}
          <ul class="list">
            {#each day.rows.slice(part.first, part.last) as { key, row }, offset (key)}
              <li
                {@attach win.row(key)}
                aria-setsize={day.rows.length}
                aria-posinset={part.first + offset + 1}
                class="row"
                class:missing={row.missing}
                onpointerdown={(e) => onLogRowPointerDown(e, row)}
                onpointermove={press.move}
                onpointerup={press.cancel}
                onpointercancel={press.cancel}
                oncontextmenu={(e) => onLogRowContextMenu(e, row)}
              >
                {#if selectMode}
                  <input
                    type="checkbox"
                    class="pick"
                    checked={row.path !== null && selected.has(row.path)}
                    disabled={row.missing || row.path === null}
                    onchange={() => row.path && (selected = toggleSelected(selected, row.path))}
                    aria-label={t.selectTrackLabel(titleOf(row))}
                  />
                {/if}
                <span class="at">{formatTime(row.at_ms)}</span>
                <div class="text">
                  <div class="title">{titleOf(row)}</div>
                  <div class="sub">
                    <span class="artist">{row.artist || t.noLabel}</span>
                  </div>
                </div>
              </li>
            {/each}
          </ul>
        {/if}
      {/each}
      <div style:height="{shown.after}px"></div>
    </div>
  {/if}

  {#if menu}
    <TrackMenu
      path={menu.path}
      title={menu.title}
      at={menu.at}
      onClearPlayCount={menu.kind === "track" ? clearCurrentTrackPlayCount : undefined}
      onRemoveFromPlayLog={menu.kind === "log" ? removeCurrentPlayLogEntry : undefined}
      onclose={() => (menu = null)}
    />
  {/if}
</section>

<style>
  .heading {
    margin: 0;
    font-family: var(--font-display);
    font-size: var(--font-size-lg);
    font-weight: 400;
    color: var(--color-text);
  }

  .toolbar {
    position: sticky;
    top: 0;
    z-index: 5;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-sm);
    padding: var(--space-sm) 0;
    background: var(--color-bg);
  }
  .dest { display: none; flex: 0 1 9rem; min-width: 0; }
  .dest :global(.compact) { max-width: 100%; }
  .dest :global(.destination) { display: none; }
  .dest :global(.choose)::before { content: "+ → "; color: var(--color-text-dim); }
  @container shell not (min-width: 48rem) {
    .dest { display: block; }
  }

  .views {
    display: flex;
    flex: 1;
    min-width: 0;
    gap: var(--space-xs);
  }

  .view,
  .filter {
    width: auto;
  }

  .view {
    flex: 0 1 auto;
    min-width: var(--control-target);
    padding-inline: var(--space-md);
    white-space: nowrap;
    background: transparent;
    border-color: transparent;
    border-radius: 0;
    color: var(--color-text-dim);
  }

  .view.active {
    color: var(--color-text);
    font-weight: 700;
    box-shadow: inset 0 -2px 0 var(--color-ink-pink);
  }

  .filter {
    flex: 0 0 auto;
  }

  .filter { background: transparent; border-color: transparent; }

  .day {
    /* Padding, not margin: the window measures the box. */
    margin: 0;
    padding: var(--space-md) 0 var(--space-xs);
    font-size: var(--font-size-sm);
    font-weight: 600;
    color: var(--color-text-dim);
  }

  .list {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  .row {
    display: flex;
    align-items: center;
    gap: var(--space-md);
    min-height: var(--row-min);
    box-sizing: border-box;
    line-height: 1.25;
    border-bottom: 1px solid var(--color-border);
    user-select: none;
    -webkit-user-select: none;
  }

  .row.missing .title {
    color: var(--color-text-dim);
    font-style: italic;
  }

  .pick {
    flex: 0 0 auto;
    width: 1.2rem;
    height: 1.2rem;
    margin: 0;
    accent-color: var(--color-accent-bg);
  }

  .at {
    flex: 0 0 auto;
    font-size: var(--font-size-sm);
    font-variant-numeric: tabular-nums;
    color: var(--color-text-dim);
  }

  .text {
    flex: 1;
    min-width: 0;
  }

  .title,
  .artist {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .title {
    font-size: var(--font-size-md);
    color: var(--color-text);
  }

  .sub {
    display: flex;
    gap: var(--space-md);
    font-size: var(--font-size-sm);
    color: var(--color-text-dim);
  }

  .artist {
    flex: 1;
    min-width: 0;
  }

  .when,
  .count {
    flex: 0 0 auto;
    font-size: var(--font-size-sm);
    color: var(--color-text-dim);
  }

  .empty {
    margin: 0;
    padding: var(--space-md);
    color: var(--color-text-dim);
    font-size: var(--font-size-sm);
    line-height: 1.4;
    border: 1px dashed var(--color-border);
    border-radius: var(--radius-sm);
  }
</style>

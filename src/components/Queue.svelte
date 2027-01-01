<script lang="ts">
  import { store } from "../lib/state.svelte";
  import { toast } from "../lib/toast.svelte";
  import { FAVORITES_PLAYLIST_ID, playlistEntries } from "../lib/tauri";
  import { i18n } from "../lib/i18n.svelte";
  import { queueErrorMessage } from "../lib/messages";
  import type { QueueItem, PlaylistEntryView } from "../lib/tauri";
  import { clock, formatDuration } from "../lib/playlist-duration";
  import PlaylistSource from "./PlaylistSource.svelte";
  import { reservedBadge, upNextItems } from "../lib/up-next";
  import { WindowedList } from "../lib/list-window.svelte";

  /// In the playlists tab this shows the opened playlist only, without the up-next heading and destination picker.
  let { browsing = false }: { browsing?: boolean } = $props();
  let t = $derived(i18n.t);
  let reserved = $derived(store.queue?.reserved ?? null);
  let reservedSwappable = $derived(store.queue?.reserved_swappable ?? false);
  let reservedPrepared = $derived(store.queue?.reserved_prepared ?? true);
  let transitionInSecs = $derived(store.queue?.transition_in_secs ?? null);
  let items = $derived(upNextItems(store.queue));
  let playlist = $derived(store.activePlaylist);
  let editor = $derived(store.browsedPlaylist);
  let target = $derived(editor ?? playlist);
  let shownRows = $derived(target?.rows ?? []);
  // A list or the whole Up next can run past a thousand entries; mount only those near the view.
  const win = new WindowedList(56);
  let shown = $derived(win.range(target ? shownRows.map((row) => row.entry_id) : items.map((item) => item.entry_id)));
  let live = $derived(playlist && playlist.id === target?.id ? playlist : null);
  let remaining = $derived((live ?? target)?.rows.filter((row) =>
    row.status === "pending" || row.status === "preparing" || row.status === "prepared"
  ) ?? []);
  // The live queue omits consumed entries. Read their lengths once per list revision.
  let mixId = $derived(!editor && live && remaining.length > 0 && remaining.length < live.total ? live.id : null);
  let mixRevision = $derived(live?.revision);
  let mixRows = $state.raw<PlaylistEntryView[]>([]);
  $effect(() => {
    const id = mixId, revision = mixRevision;
    mixRows = [];
    if (!id) return;
    let cancelled = false;
    playlistEntries(id).then(details => {
      if (!cancelled && details.id === id && details.revision === revision) mixRows = details.rows;
    }).catch(() => { /* Keep the estimate from the available tracks. */ });
    return () => { cancelled = true; };
  });
  let upcoming = $derived.by(() => {
    if (!target || !remaining.length) return { secs: 0, unanalyzed: 0 };
    const summary = store.catalog?.lists.find((list) => list.id === target.id && list.revision === target.revision);
    if (remaining.length === target.total && summary?.duration) return summary.duration;
    let secs = 0, unanalyzed = 0;
    for (const row of remaining) {
      const length = store.library.get(row.path)?.duration_secs;
      if (length == null) unanalyzed++;
      else secs += length;
    }
    // Estimate the remaining share of the mix by track length, counting repeated entries separately.
    if (summary?.duration && !summary.duration.unanalyzed && !unanalyzed) {
      const total = (editor?.rows ?? mixRows).reduce((sum, row) => sum + (store.library.get(row.path)?.duration_secs ?? NaN), 0);
      if (total > 0) secs *= summary.duration.secs / total;
    }
    return { secs, unanalyzed };
  });
  let currentSeconds = $derived.by(() => {
    const player = store.player;
    if (!live || live.ended || !player?.now_playing || player.auditioning || remaining.length === live.total) return 0;
    if (remaining.length && transitionInSecs !== null) return transitionInSecs;
    return Math.max(0, (player.duration_secs ?? 0) - (player.position_secs ?? 0));
  });
  let menu = $state(false);
  let menuButton: HTMLButtonElement;
  let dialogElement = $state<HTMLDialogElement | null>(null);
  let dialogInput = $state<HTMLInputElement | null>(null);
  let dialogAction = $state<"save" | "rename" | "delete" | null>(null);
  let dialogTarget = $state<{ id: string; name: string } | null>(null);
  let dialogName = $state("");
  let dialogBusy = $state(false);
  let dialogError = $state<string | null>(null);
  let selectedPlaylist = $state<{ id: string; scope: "all" | "remaining"; entryId: string } | null>(null);
  let selectedQueue = $state<{ entryId: string; source: string | null } | null>(null);
  let toolbar = $state<HTMLElement | null>(null);
  let busy = $state(false);

  let selectedPlaylistIndex = $derived(findSelectedPlaylistIndex(selectedPlaylist));
  let selectedPlaylistRow = $derived(selectedPlaylistIndex < 0 ? null : shownRows[selectedPlaylistIndex]);
  let selectedQueueIndex = $derived(findSelectedQueueIndex(selectedQueue));
  let selectedQueueItem = $derived(selectedQueueIndex < 0 ? null : items[selectedQueueIndex]);
  let lockNote = $derived(!selectedQueueItem || reserved === null || reservedSwappable ? null : selectedQueueIndex === 0 ? t.queueHeadLocked : selectedQueueIndex === 1 ? t.queueBelowHeadLocked : null);

  function findSelectedPlaylistIndex(selection: typeof selectedPlaylist): number {
    if (!selection || selection.id !== target?.id || selection.scope !== (editor ? "all" : "remaining")) return -1;
    return shownRows.findIndex((row) => row.entry_id === selection.entryId);
  }
  function findSelectedQueueIndex(selection: typeof selectedQueue): number {
    if (!selection || selection.source !== (store.queue?.source?.playlist_id ?? null)) return -1;
    return items.findIndex((item) => item.entry_id === selection.entryId);
  }
  function selectQueue(item: QueueItem) { selectedPlaylist = null; selectedQueue = { entryId: item.entry_id, source: store.queue?.source?.playlist_id ?? null }; }
  function selectPlaylist(row: PlaylistEntryView) { selectedQueue = null; selectedPlaylist = target ? { id: target.id, scope: editor ? "all" : "remaining", entryId: row.entry_id } : null; }
  function clearSelection() { selectedQueue = null; selectedPlaylist = null; }
  function retainFocus(control: EventTarget | null) { const element = control instanceof HTMLElement ? control : null; queueMicrotask(() => element?.focus()); }
  function reservedBlocksMove(from: number, to: number): boolean { return reserved !== null && !reservedSwappable && (from === 0 || to === 0); }
  function reservedBlocksRemove(index: number): boolean { return reserved !== null && !reservedSwappable && index === 0; }
  function originBlocksMove(from: number, to: number): boolean { return items[from]?.origin !== items[to]?.origin; }
  function normalMoveAllowed(to: number): boolean { return selectedQueueIndex >= 0 && to >= 0 && to < items.length && !reservedBlocksMove(selectedQueueIndex, to) && !originBlocksMove(selectedQueueIndex, to); }

  async function runNormalMove(delta: number, control: EventTarget | null) {
    if (!selectedQueueItem || busy) return;
    const from = selectedQueueIndex, to = from + delta;
    if (!normalMoveAllowed(to)) return;
    busy = true;
    const err = await store.doReorder(from, to, selectedQueueItem);
    if (err) { busy = false; toast.notify(queueErrorMessage(t, err)); if (err === "stale") clearSelection(); return; }
    busy = false;
    retainFocus(control);
  }
  async function runNormalRemove() {
    if (!selectedQueueItem || busy || reservedBlocksRemove(selectedQueueIndex)) return;
    busy = true;
    const err = await store.doDequeue(selectedQueueIndex, selectedQueueItem);
    busy = false;
    if (err) toast.notify(queueErrorMessage(t, err));
    clearSelection();
  }
  async function playlistMove(to: number, control: EventTarget | null) {
    if (!target || !selectedPlaylistRow || busy || to < 0 || to >= shownRows.length) return;
    busy = true;
    const result = await store.doPlaylist({ kind: "move", id: target.id, entry_id: selectedPlaylistRow.entry_id, to, scope: editor ? "all" : "remaining" });
    busy = false;
    if (!result) toast.notify(t.playlistError(store.lastError ?? "busy")); else retainFocus(control);
  }
  async function playlistRemove() {
    if (!target || !selectedPlaylistRow || busy) return;
    const row = selectedPlaylistRow;
    busy = true;
    const result = await store.doPlaylist({ kind: "remove", id: target.id, entry_id: row.entry_id });
    busy = false;
    if (!result) { toast.notify(t.playlistError(store.lastError ?? "busy")); return; }
    clearSelection();
    if (result.undo_id) toast.show(t.playlistRemoved, async () => !!await store.doPlaylist({ kind: "undo_remove", undo_id: result.undo_id! }));
  }
  async function restart(id = playlist?.id) { if (id && !await store.doPlaylist({ kind: "restart", id })) toast.notify(t.playlistError(store.lastError ?? "busy")); }
  function openDialog(action: "save" | "rename" | "delete") { dialogTarget = target ? { id: target.id, name: target.name } : null; dialogAction = action; dialogError = null; dialogName = action === "rename" ? dialogTarget?.name ?? "" : ""; menu = false; }
  function closeDialog() { if (dialogElement?.open) dialogElement.close(); dialogAction = null; dialogTarget = null; queueMicrotask(() => menuButton?.focus()); }
  async function confirmDialog() {
    if (!dialogAction || dialogBusy) return;
    const name = dialogName.trim(); if (!name) return;
    dialogBusy = true; dialogError = null;
    let action: import("../lib/tauri").PlaylistAction;
    if (dialogAction === "save") action = { kind: "save_queue", name };
    else if (dialogAction === "rename" && dialogTarget) action = { kind: "rename", id: dialogTarget.id, name };
    else if (dialogAction === "delete" && dialogTarget && name === dialogTarget.name) action = { kind: "delete", id: dialogTarget.id, confirm_name: name };
    else { dialogBusy = false; return; }
    const result = await store.doPlaylist(action); dialogBusy = false;
    if (result) closeDialog(); else dialogError = store.lastError ?? "busy";
  }
  async function duplicate() { if (!target) return; menu = false; if (!await store.doPlaylist({ kind: "duplicate", id: target.id })) toast.notify(t.playlistError(store.lastError ?? "busy")); }
  $effect(() => { if (selectedPlaylist !== null && selectedPlaylistIndex < 0) selectedPlaylist = null; });
  $effect(() => { if (!busy && selectedQueue !== null && selectedQueueIndex < 0) selectedQueue = null; });
  $effect(() => { if (target) selectedQueue = null; });
  $effect(() => { if (!dialogAction) return; queueMicrotask(() => { if (dialogElement && !dialogElement.open) dialogElement.showModal(); dialogInput?.focus(); }); });
  $effect(() => { if (!menu) return; const close = (e: KeyboardEvent) => { if (e.key === "Escape") { menu = false; menuButton?.focus(); } }; window.addEventListener("keydown", close); return () => window.removeEventListener("keydown", close); });
  let head = $state<HTMLElement | null>(null);
  let headHeight = $state(0);
  let scrollerHeight = $state(0);
  let stickyHead = $derived(scrollerHeight > 0 && headHeight <= scrollerHeight * 0.4);
  $effect(() => {
    const scroller = head?.closest<HTMLElement>(".main");
    if (!scroller) return;
    const observer = new ResizeObserver(() => (scrollerHeight = scroller.clientHeight));
    observer.observe(scroller);
    scrollerHeight = scroller.clientHeight;
    return () => observer.disconnect();
  });
  $effect(() => {
    const scroller = head?.closest<HTMLElement>(".main");
    if (scroller) scroller.style.scrollPaddingTop = stickyHead ? `${headHeight + 4}px` : "";
    return () => { if (scroller) scroller.style.scrollPaddingTop = ""; };
  });
</script>

<section class="queue">
  <div class="head" class:browsing class:sticky={stickyHead} bind:this={head} bind:clientHeight={headHeight}>{#if browsing}<button type="button" class="quiet back" onclick={() => store.closeBrowsedPlaylist()}>← {t.playlistsHeading}</button>{:else}<h2 class="heading">{t.queueHeading}</h2><PlaylistSource />{/if}<button type="button" class="quiet icon-button menu" bind:this={menuButton} aria-label={t.playlistMenu} aria-expanded={menu} onclick={() => (menu = !menu)}>⋯</button>{#if menu}<div class="playlist-menu">{#if target}<button type="button" class="quiet" onclick={() => { menu = false; if (editor) store.closeBrowsedPlaylist(); else if (playlist) void store.browsePlaylist(playlist.id); }}>{editor ? t.playlistShowRemaining : t.playlistEditAll}</button>{#if playlist && target.id === playlist.id}<button type="button" class="quiet" onclick={() => void restart()}>{t.playlistRestart}</button>{/if}{#if target.id !== FAVORITES_PLAYLIST_ID}<button type="button" class="quiet" onclick={() => openDialog("rename")}>{t.playlistRename}</button>{/if}<button type="button" class="quiet" onclick={() => void duplicate()}>{t.playlistDuplicate}</button>{#if target.id !== FAVORITES_PLAYLIST_ID}<button type="button" class="danger" onclick={() => openDialog("delete")}>{t.playlistDelete}</button>{/if}{:else}<button type="button" class="quiet" onclick={() => openDialog("save")}>{t.playlistSaveQueue}</button>{/if}</div>{/if}{#if store.catalog && !["ready", "missing"].includes(store.playlistStoreStatus)}<p class="store-warning" role="alert">{store.playlistStoreStatus === "persist_failed" ? t.playlistSaveFailedRetry : t.playlistReadOnly}</p>{/if}</div>
  {#if target}
    {#if editor}<div class="editor-heading"><div><h3>{t.playlistEditing}: {store.playlistName(target.id, target.name)}</h3><p>{t.playlistPlaybackSource}: {playlist ? store.playlistName(playlist.id, playlist.name) : t.playlistNormal} · {t.playlistAllScope} · {t.editImmediate}</p></div><button type="button" class="quiet" onclick={() => store.closeBrowsedPlaylist()}>{t.close}</button></div>{/if}
    <p class="playlist-count">{#if (live ?? target).ended}{t.playlistEnded}{:else}{t.playlistCount(remaining.length, target.total)}{#if target.total > 0} · <span class="remaining-time">{t.playlistTimeLeft(t.playlistDuration(clock(upcoming.secs + currentSeconds), upcoming.unanalyzed))}</span>{/if}{/if}{target.skipped ? ` · ${t.playlistSkipped(target.skipped)}` : ""}{#if !editor} · {t.playlistRemainingScope}{/if}</p>
    {#if shownRows.length === 0}{#if target.ended && target.total > 0}<button type="button" class="quiet" disabled={!store.canPlaylistMutate} onclick={() => void restart(target.id)}>{t.playlistRestart}</button>{:else}<p class="empty">{t.playlistEmpty}</p>{/if}
    {:else}<ul class="list" {@attach win.list} style:padding-top="{shown.before}px" style:padding-bottom="{shown.after}px">{#each shownRows.slice(shown.first, shown.last) as row, offset (row.entry_id)}<li {@attach win.row(row.entry_id)} aria-setsize={shownRows.length} aria-posinset={shown.first + offset + 1} class="row playlist-row" class:selected={selectedPlaylist?.entryId === row.entry_id}><button type="button" class="row-select" disabled={busy} aria-label={t.selectTrackLabel(row.title)} aria-pressed={selectedPlaylist?.entryId === row.entry_id} onclick={() => selectPlaylist(row)}><span class="text"><span class="title">{row.title}</span><span class="artist">{row.artist}</span><span class="dur">{formatDuration(store.trackForPath(row.path)?.duration_secs)}</span>{#if editor || row.status === "preparing" || row.status === "prepared"}<span class="row-status">{t.playlistStatus(row.status)}</span>{/if}{#if editor && row.reason}<span class="row-reason">{t.playlistFailureReason(row.reason)}</span>{/if}</span></button></li>{/each}</ul>{/if}
  {:else if items.length === 0}<p class="empty">{t.queueEmpty}</p>
  {:else}<ul class="list" {@attach win.list} style:padding-top="{shown.before}px" style:padding-bottom="{shown.after}px">{#each items.slice(shown.first, shown.last) as item, offset (item.entry_id)}{@const index = shown.first + offset}<li {@attach win.row(item.entry_id)} aria-setsize={items.length} aria-posinset={index + 1} class="row" class:reserved={reserved !== null && index === 0} class:selected={selectedQueueIndex === index}><button type="button" class="row-select" disabled={busy} aria-label={t.selectTrackLabel(store.titleForPath(item.path))} aria-pressed={selectedQueueIndex === index} onclick={() => selectQueue(item)}><span class="text"><span class="title-line"><span class="title">{store.titleForPath(item.path)}</span>{#if item.origin === "automatic"}<span class="automatic">{t.automaticSelection}</span>{/if}</span><span class="artist">{store.artistForPath(item.path)}</span><span class="dur">{formatDuration(store.trackForPath(item.path)?.duration_secs)}</span>{#if reserved !== null && index === 0}<span class="badge" class:preparing={!reservedPrepared}>{store.queue ? reservedBadge(store.queue, t) : ""}</span>{/if}</span></button></li>{/each}</ul>{/if}
  {#if selectedPlaylistRow || selectedQueueItem}
    <div class="selection-toolbar edit-footer" bind:this={toolbar} aria-label={t.selectModeLabel}>
      <p class="selection-target">
        {selectedPlaylistRow?.title ?? store.titleForPath(selectedQueueItem!.path)}
        <span>{selectedPlaylistRow?.artist ?? store.artistForPath(selectedQueueItem!.path)}</span>
      </p>
      {#if lockNote}<p class="selection-note">{lockNote}</p>{/if}
      <button
        type="button"
        class="quiet"
        disabled={busy || !!selectedPlaylistRow && !store.canPlaylistMutate || (selectedPlaylistRow ? selectedPlaylistIndex === 0 : !normalMoveAllowed(selectedQueueIndex - 1))}
        onclick={(event) => selectedPlaylistRow ? void playlistMove(selectedPlaylistIndex - 1, event.currentTarget) : void runNormalMove(-1, event.currentTarget)}
      >{t.moveUpLabel}</button>
      <button
        type="button"
        class="quiet"
        disabled={busy || !!selectedPlaylistRow && !store.canPlaylistMutate || (selectedPlaylistRow ? selectedPlaylistIndex === shownRows.length - 1 : !normalMoveAllowed(selectedQueueIndex + 1))}
        onclick={(event) => selectedPlaylistRow ? void playlistMove(selectedPlaylistIndex + 1, event.currentTarget) : void runNormalMove(1, event.currentTarget)}
      >{t.moveDownLabel}</button>
      <button
        type="button"
        class="danger"
        aria-label={selectedPlaylistRow ? t.playlistRemoveLabel(selectedPlaylistRow.title) : t.removeLabel}
        disabled={busy || !!selectedPlaylistRow && !store.canPlaylistMutate || (!!selectedQueueItem && reservedBlocksRemove(selectedQueueIndex))}
        onclick={() => selectedPlaylistRow ? void playlistRemove() : void runNormalRemove()}
      >{t.removeLabel}</button>
      <button type="button" class="quiet" data-back onclick={clearSelection}>{t.close}</button>
    </div>
  {/if}
  {#if dialogAction}<dialog bind:this={dialogElement} class="dialog" aria-label={dialogAction === "delete" ? t.playlistDelete : dialogAction === "rename" ? t.playlistRename : t.playlistSaveQueue} oncancel={(event) => { event.preventDefault(); closeDialog(); }}><form onsubmit={(e) => { e.preventDefault(); void confirmDialog(); }}><h3>{dialogAction === "delete" ? t.playlistDelete : dialogAction === "rename" ? t.playlistRename : t.playlistSaveQueue}</h3>{#if dialogAction === "save"}<p class="dialog-note">{t.playlistSaveQueueScope}</p>{:else if dialogAction === "delete" && dialogTarget?.id === playlist?.id}<p class="dialog-note">{t.playlistDeleteSourceNote}</p>{/if}<label>{dialogAction === "delete" ? t.playlistConfirmName(dialogTarget?.name ?? "") : t.playlistNewName}<input bind:this={dialogInput} bind:value={dialogName} /></label>{#if dialogError}<p class="dialog-error" role="alert">{t.playlistError(dialogError)}</p>{/if}<div class="dialog-actions"><button type="button" class="quiet" onclick={closeDialog}>{t.close}</button><button type="submit" class="primary" class:danger={dialogAction === "delete"} disabled={dialogBusy || !store.canPlaylistMutate || !dialogName.trim() || (dialogAction === "delete" && dialogName !== dialogTarget?.name)}>{dialogAction === "delete" ? t.playlistDelete : t.playlistSave}</button></div></form></dialog>{/if}
</section>

<style>
  .back { display: none; }
  @container shell not (min-width: 48rem) {
    .back { display: inline-flex; justify-self: start; }
  }
  .head { background:var(--color-bg); display:flex; flex-wrap:wrap; align-items:center; gap:var(--space-sm); padding:calc(var(--space-sm) - 1px) 0; }.head.sticky { position:sticky; top:0; z-index:5; }.heading { margin:0; min-width:0; flex:1 1 8rem; font-family:var(--font-display); font-size:var(--font-size-lg); font-weight:400; overflow-wrap:anywhere; }.head.browsing .menu { margin-left:auto; }.head :global(.source) { flex:1 1 8rem; min-width:0; max-width:100%; flex-wrap:wrap; }.menu { flex:0 0 auto; }
  .playlist-menu,.dialog-actions { display:flex; flex-wrap:wrap; gap:var(--space-sm); margin:0 0 var(--space-sm); }.playlist-menu { flex:1 0 100%; margin:0; }.playlist-count,.dialog-note,.artist,.row-status,.row-reason,.editor-heading p { color:var(--color-text-dim); font-size:var(--font-size-sm); }.playlist-count { margin:0 0 var(--space-xs); line-height:1.25; }.row-status { color:var(--color-status-playing); }.row-reason { overflow-wrap:anywhere; }.editor-heading { display:flex; flex-wrap:wrap; align-items:start; justify-content:space-between; gap:var(--space-sm); margin-bottom:var(--space-sm); }.editor-heading > div { flex:1 1 15rem; min-width:0; }.editor-heading > button { flex:0 0 auto; }.editor-heading h3,.editor-heading p { margin:0; overflow-wrap:anywhere; }.editor-heading h3 { font-size:var(--font-size-md); }.editor-heading p { margin-top:var(--space-xs); }
  .empty,.store-warning { margin:0; padding:var(--space-md); color:var(--color-text-dim); border:1px dashed var(--color-border); border-radius:var(--radius-sm); }.store-warning { grid-column:1 / -1; border-style:solid; }.list { list-style:none; margin:0; padding:0; }.row { min-height:var(--row-min); box-sizing:border-box; border-bottom:1px solid var(--color-border); }.row.reserved { background:var(--color-queue-reserved-bg); box-shadow:inset 3px 0 0 var(--color-status-playing); }.row.selected { background:var(--color-panel-bg); box-shadow:inset 3px 0 0 var(--color-ink-pink); }.row-select { display:flex; width:100%; max-width:100%; min-width:0; min-height:calc(var(--row-min) - 1px); align-items:center; justify-content:space-between; gap:var(--space-md); padding:3px var(--space-sm); border-block-width:0; text-align:left; background:transparent; border-color:transparent; color:var(--color-text); line-height:1.25; }.text { display:grid; grid-template-columns:minmax(0,1fr) auto; column-gap:var(--space-md); align-items:center; min-width:0; flex:1; }.text > .title,.text > .title-line,.text > .artist { grid-column:1; }.row-status,.badge { grid-column:2; grid-row:1; justify-self:end; }.dur { grid-column:2; grid-row:2; justify-self:end; font-size:var(--font-size-sm); font-variant-numeric:tabular-nums; color:var(--color-text-dim); line-height:1.3; }.row-reason { grid-column:1 / span 2; }.title-line { display:flex; min-width:0; gap:var(--space-xs); align-items:center; }.title { min-width:0; font-size: var(--track-title-size); font-weight:700; line-height:1.3; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }.artist { font-size:var(--font-size-sm); line-height:1.3; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }.automatic,.badge { flex:0 0 auto; color:var(--color-text-dim); font-size:var(--font-size-sm); }.badge { color:var(--color-status-playing); }.badge.preparing { color:var(--color-text-dim); }
  .selection-toolbar { align-items:center; margin-top:var(--space-md); }.selection-target { display:grid; min-width:10rem; max-width:100%; margin:0 auto 0 0; font-size:var(--font-size-md); }.selection-note { flex:1 0 100%; margin:0; color:var(--color-text-dim); font-size:var(--font-size-sm); line-height:1.3; }.selection-target span { color:var(--color-text-dim); font-size:var(--font-size-sm); overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }.dialog { width:min(30rem, 100%); overflow:auto; padding:var(--space-lg); background:var(--color-panel-bg); color:var(--color-text); border:1px solid var(--color-input-border); border-radius:var(--radius-md); }.dialog::backdrop { background:var(--color-backdrop); }.dialog label,.dialog input { display:block; width:100%; margin-top:var(--space-sm); }.dialog-actions { justify-content:end; margin-top:var(--space-lg); }.dialog-error { margin:var(--space-md) 0 0; color:var(--color-status-failed); overflow-wrap:anywhere; }
  @media (forced-colors: none) { .row.selected .row-select { background:transparent; } }
  @media (forced-colors: active) { .row-select { background:ButtonFace; color:ButtonText; } .row.selected { outline:2px solid Highlight; outline-offset:-2px; } }
</style>

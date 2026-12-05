<script lang="ts">
  import { store } from "../lib/state.svelte";
  import { i18n } from "../lib/i18n.svelte";
  import { toast } from "../lib/toast.svelte";
  import { ui } from "../lib/ui.svelte";
  import type { PlaylistSummary } from "../lib/tauri";
  let { compact = false }: { compact?: boolean } = $props();
  let t = $derived(i18n.t);
  let open = $state(false), query = $state(""), createName = $state(""), busy = $state(false);
  let chooseButton: HTMLButtonElement;
  let searchInput = $state<HTMLInputElement | null>(null);
  function closePicker() { open = false; queueMicrotask(() => chooseButton?.focus()); }
  let source = $derived(store.queue?.source ?? null);
  let current = $derived(store.destinationName ?? t.playlistNormal);
  let currentList = $derived(source?.playlist_id ? store.catalog?.lists.find((list) => list.id === source.playlist_id) ?? null : null);
  function clock(secs: number): string {
    const total = Math.max(0, Math.round(secs));
    const hours = Math.floor(total / 3600), minutes = Math.floor(total / 60) % 60, seconds = total % 60;
    const tail = `${String(minutes).padStart(hours ? 2 : 1, "0")}:${String(seconds).padStart(2, "0")}`;
    return hours ? `${hours}:${tail}` : tail;
  }
  function duration(list: PlaylistSummary | null): { text: string; label: string } | null {
    if (!list?.duration || list.total === 0) return null;
    const time = clock(list.duration.secs);
    return { text: t.playlistDuration(time, list.duration.unanalyzed), label: t.playlistDurationLabel(time, list.duration.unanalyzed) };
  }
  let lists = $derived((store.catalog?.lists ?? []).filter((list) => store.playlistName(list.id, list.name).toLocaleLowerCase().includes(query.toLocaleLowerCase())));
  async function run(action: Parameters<typeof store.doPlaylist>[0]) { if (busy) return; busy = true; const result = await store.doPlaylist(action); if (!result) toast.notify(t.playlistError(store.lastError ?? "busy")); busy = false; return result; }
  async function select(id: string | null) { const result = await run({ kind: "select", id }); if (result) closePicker(); }
  async function create() {
    const name = createName.trim(); if (!name || busy) return;
    busy = true;
    const created = await store.doPlaylist({ kind: "create", name });
    if (!created) { toast.notify(t.playlistError(store.lastError ?? "busy")); busy = false; return; }
    createName = "";
    const id = created.created_id;
    if (id) {
      const selected = await store.doPlaylist({ kind: "select", id });
      if (!selected) toast.notify(t.playlistCreateSavedSelectionFailed(name, t.playlistError(store.lastError ?? "busy")));
      else closePicker();
    } else closePicker();
    busy = false;
  }
  $effect(() => {
    if (!open) return;
    queueMicrotask(() => searchInput?.focus());
    const close = (event: KeyboardEvent) => { if (event.key === "Escape") closePicker(); };
    window.addEventListener("keydown", close);
    return () => window.removeEventListener("keydown", close);
  });
</script>

<div class:compact class="source">
  {#if compact}<span class="destination">{t.playlistDestination("")}</span>{/if}
  <button type="button" class="quiet choose" bind:this={chooseButton} aria-label={compact ? t.playlistDestination(current) : current} aria-expanded={open} onclick={() => (open ? closePicker() : (open = true))} title={current}>{current}<span aria-hidden="true">▾</span></button>
  {#if duration(currentList)}{@const d = duration(currentList)!}<small class="duration" title={d.label}>{d.text}</small>{/if}
  {#if open}
    <div class="picker" role="dialog" aria-label={t.playlistChoose}>
      <button type="button" class="quiet picker-close" onclick={closePicker}>{t.close}</button>
      <input aria-label={t.playlistSearch} bind:this={searchInput} bind:value={query} placeholder={t.playlistSearch} />
      <button type="button" class="quiet" class:active={source?.playlist_id === null} disabled={!store.canPlaylistMutate || busy} onclick={() => select(null)}>{t.playlistNormal}</button>
      {#each lists as list (list.id)}
        <div class="list-row"><button type="button" class="quiet" class:active={source?.playlist_id === list.id} disabled={!store.canPlaylistMutate || busy} onclick={() => select(list.id)} title={store.playlistName(list.id, list.name)}><span class="list-name">{store.playlistName(list.id, list.name)}</span><small>{t.playlistCount(list.remaining, list.total)}{#if duration(list)}{@const d = duration(list)!}{" · "}<span title={d.label}>{d.text}</span>{/if}</small></button><button type="button" class="quiet view" onclick={() => { void store.browsePlaylist(list.id); if (compact) { open = false; ui.setPlaySub("queue"); window.scrollTo(0, 0); } else closePicker(); }} aria-label={t.playlistBrowseLabel(store.playlistName(list.id, list.name))}>{t.playlistBrowse}</button></div>
      {/each}
      <form onsubmit={(event) => { event.preventDefault(); void create(); }}>
        <input aria-label={t.playlistNewName} bind:value={createName} />
        <button type="submit" class="primary" disabled={!store.canPlaylistMutate || busy || !createName.trim()}>{t.playlistCreateUse}</button>
      </form>
    </div>
  {/if}
</div>

<style>
  .source { position: relative; display: flex; gap: var(--space-sm); align-items: center; min-width: 0; }
  .choose { width: auto; min-width: var(--control-target); flex: 1 1 auto; max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .compact { min-width: 0; max-width: 70%; }
  .compact .destination { flex: 0 0 auto; }
  .destination { color: var(--color-text-dim); font-size: var(--font-size-sm); white-space: nowrap; }
  .picker { box-sizing: border-box; position: absolute; z-index: 20; top: calc(100% + var(--space-sm)); right: 0; min-width: min(22rem, 95vw); max-height: min(65vh, 32rem); overflow: auto; padding: var(--space-sm); background: var(--color-menu-bg); border: 1px solid var(--color-border); border-radius: var(--radius-md); box-shadow: 0 8px 24px var(--color-popup-shadow); }
  .picker > button, .picker input, .picker form { width: 100%; margin: 0 0 var(--space-sm); }
  .picker > button, .list-row > button:first-child { text-align: left; display: flex; justify-content: space-between; gap: var(--space-md); }
  .picker > button.active, .list-row > button.active { outline: 2px solid var(--color-accent-bg); }
  .list-row { display: flex; gap: var(--space-sm); margin-bottom: var(--space-sm); }.list-row > button:first-child { flex: 1; min-width: 0; display: flex; flex-direction: column; align-items: flex-start; }.list-name { display: block; max-width: 100%; white-space: normal; overflow-wrap: anywhere; }.picker .list-row > .view { width: auto; white-space: nowrap; }
  small { color: var(--color-text-dim); white-space: nowrap; }
  .duration { flex: 0 0 auto; font-size: var(--font-size-sm); font-variant-numeric: tabular-nums; }
  .picker form { display: flex; gap: var(--space-sm); margin: 0; } .picker form button { width: auto; flex: 0 0 auto; }
  @media (max-width: 47.99rem) {
    .picker { position: fixed; left: var(--overlay-left); right: var(--overlay-right); top: var(--overlay-top); min-width: 0; width: auto; max-height: var(--overlay-max-height); }
  }
</style>

<script lang="ts">
  import { store } from "../lib/state.svelte";
  import { i18n } from "../lib/i18n.svelte";
  import { formatDuration } from "../lib/playlist-duration";
  import { reservedBadge, upNextItems } from "../lib/up-next";
  import { WindowedList } from "../lib/list-window.svelte";
  import PlaylistSource from "./PlaylistSource.svelte";

  /// Beside the library on wide screens: where + puts a track, and everything already there,
  /// in the same order and with the same marks as the Up next tab.
  let t = $derived(i18n.t);
  let playlist = $derived(store.activePlaylist);
  let items = $derived(upNextItems(store.queue));
  let reserved = $derived(store.queue?.reserved ?? null);
  let manual = $derived(items.filter((item) => item.origin === "manual").length);
  let remaining = $derived(playlist ? playlist.rows.filter((row) => row.status === "pending" || row.status === "preparing" || row.status === "prepared").length : 0);
  // The whole Up next can run past a thousand entries; mount only those near the view.
  const win = new WindowedList(56);
  let keys = $derived(playlist ? playlist.rows.map((row) => row.entry_id) : items.map((item) => item.entry_id));
  let shown = $derived(win.range(keys));
</script>

<aside class="dock" aria-labelledby="dock-heading">
  <p class="kicker"><span id="dock-heading">{t.dockHeading}</span> <span class="hint">{t.dockHint}</span></p>
  <div class="target"><PlaylistSource /></div>
  <p class="counts">{playlist ? t.dockRemaining(remaining) : t.dockCounts(manual, items.length - manual)}</p>
  {#if playlist}
    {#if playlist.rows.length === 0}
      <p class="empty">{t.dockEmpty}</p>
    {:else}
      <ol class="list" {@attach win.list} style:padding-top="{shown.before}px" style:padding-bottom="{shown.after}px">
        {#each playlist.rows.slice(shown.first, shown.last) as row, offset (row.entry_id)}
          <li {@attach win.row(row.entry_id)} aria-setsize={playlist.rows.length} aria-posinset={shown.first + offset + 1}>
            <span class="title-line"><span class="title">{row.title}</span>{#if row.status === "preparing" || row.status === "prepared"}<span class="mark status">{t.playlistStatus(row.status)}</span>{/if}</span>
            <span class="artist">{row.artist}</span><span class="dur">{formatDuration(store.trackForPath(row.path)?.duration_secs)}</span>
          </li>
        {/each}
      </ol>
    {/if}
  {:else if items.length === 0}
    <p class="empty">{t.dockEmpty}</p>
  {:else}
    <ol class="list" {@attach win.list} style:padding-top="{shown.before}px" style:padding-bottom="{shown.after}px">
      {#each items.slice(shown.first, shown.last) as item, offset (item.entry_id)}
        {@const index = shown.first + offset}
        <li {@attach win.row(item.entry_id)} class:reserved={reserved !== null && index === 0} aria-setsize={items.length} aria-posinset={index + 1}>
          <span class="title-line"><span class="title">{store.titleForPath(item.path)}</span>{#if item.origin === "automatic"}<span class="mark">{t.automaticSelection}</span>{/if}{#if reserved !== null && index === 0 && store.queue}<span class="mark status">{reservedBadge(store.queue, t)}</span>{/if}</span>
          <span class="artist">{store.artistForPath(item.path)}</span><span class="dur">{formatDuration(store.trackForPath(item.path)?.duration_secs)}</span>
        </li>
      {/each}
    </ol>
  {/if}
</aside>

<style>
  .dock { padding: var(--space-lg) var(--space-xl); display: grid; gap: var(--space-sm); align-content: start; }
  .kicker { margin: 0; font-size: var(--font-size-sm); color: var(--color-text-dim); }
  .kicker > span:first-child { font-weight: 700; color: var(--color-text); }
  .target { border-left: 3px solid var(--color-accent-bg); padding-left: var(--space-sm); }
  /* The picker is wider than the dock by default; here it takes the dock's width so the pane does not clip it. */
  .target :global(.picker) { left: 0; right: 0; min-width: 0; }
  .target :global(.choose) { font-weight: 700; white-space: normal; text-align: start; overflow-wrap: anywhere; }
  .counts { margin: 0; font-size: var(--font-size-sm); color: var(--color-text-dim); }
  .empty { margin: 0; font-size: var(--font-size-sm); color: var(--color-text-dim); }
  .list { list-style: none; margin: 0; padding: 0; display: grid; }
  .list li { display: grid; grid-template-columns: minmax(0, 1fr) auto; column-gap: var(--space-sm); min-width: 0; padding: var(--space-xs); border-bottom: 1px solid var(--color-border); }
  .list li.reserved { background: var(--color-queue-reserved-bg); box-shadow: inset 3px 0 0 var(--color-status-playing); }
  .title-line { grid-column: 1 / -1; display: flex; flex-wrap: wrap; column-gap: var(--space-xs); align-items: baseline; min-width: 0; }
  .title { overflow-wrap: anywhere; }
  .mark { font-size: var(--font-size-sm); color: var(--color-text-dim); }
  .mark.status { color: var(--color-status-playing); }
  .artist { font-size: var(--font-size-sm); color: var(--color-text-dim); overflow-wrap: anywhere; }
  .dur { font-size: var(--font-size-sm); font-variant-numeric: tabular-nums; color: var(--color-text-dim); }
</style>

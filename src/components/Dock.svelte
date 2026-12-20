<script lang="ts">
  import { store } from "../lib/state.svelte";
  import { i18n } from "../lib/i18n.svelte";
  import PlaylistSource from "./PlaylistSource.svelte";
  import { queueAddPoint } from "../lib/add-point";

  /// Beside the library on wide screens: where + puts a track, and the tracks just before it there.
  const TAIL = 5;
  let t = $derived(i18n.t);
  let playlist = $derived(store.activePlaylist);
  let point = $derived(queueAddPoint(store.queue?.reserved, store.queue?.pending ?? []));
  let remaining = $derived(playlist ? playlist.rows.filter((row) => row.status === "pending" || row.status === "preparing" || row.status === "prepared").length : 0);
  let tail = $derived(
    playlist
      ? playlist.rows.slice(-TAIL).map((row) => ({ key: row.entry_id, title: row.title, artist: row.artist }))
      : point.before.slice(-TAIL).map((item) => ({ key: item.entry_id, title: store.titleForPath(item.path), artist: store.artistForPath(item.path) })),
  );
</script>

<aside class="dock" aria-labelledby="dock-heading">
  <p class="kicker"><span id="dock-heading">{t.dockHeading}</span> <span class="hint">{t.dockHint}</span></p>
  <div class="target"><PlaylistSource /></div>
  <p class="counts">{playlist ? t.dockRemaining(remaining) : t.dockCounts(point.before.length, point.automaticAfter)}</p>
  <h3 class="tail-heading">{playlist ? t.dockTail : t.dockBefore}</h3>
  {#if tail.length === 0}
    <p class="empty">{playlist ? t.dockEmpty : t.dockFirst}</p>
  {:else}
    <ol class="tail">
      {#each tail as row (row.key)}
        <li><span class="title">{row.title}</span><span class="artist">{row.artist}</span></li>
      {/each}
    </ol>
  {/if}
  {#if !playlist && point.automaticAfter > 0}
    <p class="empty">{t.dockAutomaticAfter}</p>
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
  .tail-heading { margin: var(--space-md) 0 0; font-size: var(--font-size-sm); font-weight: 700; }
  .empty { margin: 0; font-size: var(--font-size-sm); color: var(--color-text-dim); }
  .tail { list-style: none; margin: 0; padding: 0; display: grid; gap: var(--space-xs); }
  .tail li { display: grid; min-width: 0; padding-block: var(--space-xs); border-bottom: 1px solid var(--color-border); }
  .title { overflow-wrap: anywhere; }
  .artist { font-size: var(--font-size-sm); color: var(--color-text-dim); overflow-wrap: anywhere; }
</style>

<script lang="ts">
  import { store } from "../lib/state.svelte";
  import { i18n } from "../lib/i18n.svelte";
  import { toast } from "../lib/toast.svelte";
  import { playlistDuration } from "../lib/playlist-duration";
  import Queue from "./Queue.svelte";

  /// Every saved playlist with its on-air length; the chosen one opens beside the list (below it on narrow screens).
  let t = $derived(i18n.t);
  let createName = $state("");
  let busy = $state(false);
  let lists = $derived(store.catalog?.lists ?? []);
  let browsed = $derived(store.browsedPlaylist?.id ?? null);
  let destination = $derived(store.queue?.source?.playlist_id ?? null);

  async function run(action: Parameters<typeof store.doPlaylist>[0]) {
    if (busy) return null;
    busy = true;
    const result = await store.doPlaylist(action);
    busy = false;
    if (!result) toast.notify(t.playlistError(store.lastError ?? "busy"));
    return result;
  }
  async function create() {
    const name = createName.trim();
    if (!name) return;
    const created = await run({ kind: "create", name });
    if (!created) return;
    createName = "";
    if (created.created_id) void store.browsePlaylist(created.created_id);
  }
</script>

<div class="playlists" class:browsing={browsed !== null}>
  <section class="lists" aria-labelledby="playlists-heading">
    <h2 id="playlists-heading" class="heading">{t.playlistsHeading}</h2>
    {#if lists.length === 0}
      <p class="empty">{t.playlistsEmpty}</p>
    {:else}
      <ul class="plain">
        {#each lists as list (list.id)}
          {@const name = store.playlistName(list.id, list.name)}
          {@const d = playlistDuration(t, list)}
          <li class="list" class:open={browsed === list.id}>
            <button type="button" class="open-list" aria-pressed={browsed === list.id} onclick={() => void store.browsePlaylist(list.id)}>
              <span class="name">{name}</span>
              <span class="meta">{t.playlistCount(list.remaining, list.total)}{#if d}{" · "}<span title={d.label}>{d.text}</span>{/if}</span>
            </button>
            {#if destination === list.id}
              <span class="current">{t.playlistCurrentDestination}</span>
            {:else}
              <button type="button" class="quiet use" disabled={!store.canPlaylistMutate || busy} onclick={() => void run({ kind: "select", id: list.id })}>{t.playlistUseAsDestination}</button>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
    <form class="create" onsubmit={(event) => { event.preventDefault(); void create(); }}>
      <input aria-label={t.playlistNewName} placeholder={t.playlistNewName} bind:value={createName} />
      <button type="submit" class="primary" disabled={!store.canPlaylistMutate || busy || !createName.trim()}>{t.playlistCreate}</button>
    </form>
  </section>
  <section class="contents">
    {#if browsed === null}
      <p class="empty">{t.playlistsPick}</p>
    {:else}
      <button type="button" class="quiet back" onclick={() => store.closeBrowsedPlaylist()}>← {t.playlistsHeading}</button>
      <Queue browsing />
    {/if}
  </section>
</div>

<style>
  .playlists { display: grid; grid-template-columns: minmax(0, 1fr); gap: var(--browse-gutter); min-height: 0; }
  .heading { margin: var(--space-md) 0; font-family: var(--font-display); font-size: var(--font-size-lg); font-weight: 400; }
  .plain { list-style: none; margin: 0; padding: 0; }
  .list { display: flex; align-items: center; gap: var(--space-sm); border-bottom: 1px solid var(--color-border); }
  .list.open { box-shadow: inset 3px 0 0 var(--color-ink-pink); }
  .open-list[aria-pressed="true"] { background: var(--color-panel-bg); border-color: transparent; }
  .open-list { flex: 1; min-width: 0; display: grid; text-align: left; background: transparent; border-color: transparent; padding: var(--space-sm); }
  .name { font-weight: 700; overflow-wrap: anywhere; }
  .meta { font-size: var(--font-size-sm); color: var(--color-text-dim); font-variant-numeric: tabular-nums; }
  .current { flex: none; font-size: var(--font-size-sm); font-weight: 700; color: var(--color-accent-bg); padding-inline: var(--space-sm); }
  .use { flex: none; }
  .create { display: flex; gap: var(--space-sm); margin-top: var(--space-md); }
  .create input { flex: 1; min-width: 0; }
  .empty { margin: 0; padding: var(--space-md); color: var(--color-text-dim); border: 1px dashed var(--color-border); border-radius: var(--radius-sm); }
  .back { display: none; }
  @container shell not (min-width: 48rem) {
    .playlists.browsing .lists, .playlists:not(.browsing) .contents { display: none; }
    .back { display: inline-flex; margin-top: var(--space-sm); }
  }
  @container shell (min-width: 48rem) {
    .playlists { grid-template-columns: minmax(16rem, 1fr) minmax(0, 1.4fr); }
  }
</style>

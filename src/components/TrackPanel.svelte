<script lang="ts">
  // The track panel (#200): right of the library on wide screens, over it on narrow ones.
  // It shows the tag editor when one is open, otherwise the detail of one track, and always leads
  // back to the same list and row.
  import { tick } from "svelte";
  import { i18n } from "../lib/i18n.svelte";
  import { libraryView } from "../lib/library-view.svelte";
  import { tagEditorSession } from "../lib/tag-editor.svelte";
  import PlaylistSource from "./PlaylistSource.svelte";
  import TrackDetail from "./TrackDetail.svelte";
  import TagEditor from "./TagEditor.svelte";

  let t = $derived(i18n.t);
  let panel = $state<HTMLElement | null>(null);

  async function back() {
    const fromBar = libraryView.fromPlayback;
    const path = libraryView.originPath;
    libraryView.closeDetail();
    if (libraryView.feedback?.at === "detail") libraryView.dismiss();
    await tick();
    if (fromBar) {
      document.querySelector<HTMLButtonElement>(".playback-bar button.now")?.focus();
      return;
    }
    const row = path ? document.querySelector<HTMLElement>(`.library .row[data-path="${CSS.escape(path)}"] .row-open`) : null;
    (row ?? document.querySelector<HTMLElement>(".library .search"))?.focus();
  }
  // Opening a track moves focus to its title, so a screen reader hears where it is.
  $effect(() => {
    const path = libraryView.detailPath;
    if (!path || tagEditorSession.current) return;
    void tick().then(() => {
      if (panel) panel.scrollTop = 0;
      if (!panel?.contains(document.activeElement)) panel?.querySelector<HTMLElement>("#track-detail-title")?.focus();
    });
  });
  // The panel's own keys never reach the playback shortcuts (f, j, space).
  function stopShortcut(event: KeyboardEvent) {
    if (["f", "F", "j", "J", " "].includes(event.key)) event.stopPropagation();
    if (event.key === "Escape" && !event.defaultPrevented && !tagEditorSession.current && !(event.target as HTMLElement).closest(".picker")) { event.preventDefault(); void back(); }
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<aside class="track-panel" bind:this={panel} aria-label={tagEditorSession.current ? t.tagEditorTitle(tagEditorSession.current.title) : t.detailHeading} onkeydown={stopShortcut}>
  <div class="head">
    {#if !tagEditorSession.current}
      <button type="button" class="quiet back" onclick={back}><span aria-hidden="true">←</span> {libraryView.fromPlayback ? t.close : t.detailBack(libraryView.resultCount)}</button>
    {/if}
    <div class="dest"><PlaylistSource compact /></div>
  </div>
  <div class="body">
    {#if tagEditorSession.current}
      {#key tagEditorSession.current}
        <TagEditor session={tagEditorSession.current} onclose={tagEditorSession.close} />
      {/key}
    {:else if libraryView.detailPath}
      {#key libraryView.detailPath}<TrackDetail path={libraryView.detailPath} />{/key}
    {/if}
  </div>
</aside>

<style>
  /* One scroller for the head and the content: with large text the head alone can fill the panel. */
  .track-panel { box-sizing: border-box; min-width: 0; height: 100%; overflow-y: auto; overscroll-behavior: contain; scroll-padding-block: var(--space-md); background: var(--color-side-bg); }
  .head { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-xs) var(--space-sm); padding: var(--space-sm) var(--space-xl); border-bottom: 1px solid var(--color-border); min-width: 0; }
  .back { flex: none; width: auto; text-align: start; }
  .dest { flex: 1 1 100%; min-width: 0; display: flex; }
  /* The panel has room to name the destination in full. */
  .head .dest :global(.source.compact) { max-width: 100%; flex: 1 1 auto; flex-wrap: wrap; width: 100%; }
  .head .dest :global(.source .choose) { flex: 1 1 12rem; min-width: 0; max-width: 100%; white-space: normal; text-align: start; overflow: visible; }
  .body { padding: var(--space-lg) var(--space-xl); }
</style>

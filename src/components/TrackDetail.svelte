<script lang="ts">
  // One track's detail in the track panel (#200): what it is, where "+" adds it, its tags.
  import { store } from "../lib/state.svelte";
  import { i18n } from "../lib/i18n.svelte";
  import { libraryView } from "../lib/library-view.svelte";
  import { enqueueManyMessage } from "../lib/messages";
  import { tick } from "svelte";
  import { addTag } from "../lib/search-query";
  import { tagTargets } from "../lib/tag-edit";
  import { tagEditorSession } from "../lib/tag-editor.svelte";
  import FavoriteButton from "./FavoriteButton.svelte";
  import NearFeedback from "./NearFeedback.svelte";
  import { fileFormat, rowMarks } from "../lib/row-marks";

  let { path }: { path: string } = $props();
  let t = $derived(i18n.t);
  let row = $derived(store.trackForPath(path) ?? null);
  let tagState = $derived(row?.content_hash && store.trackTags?.tracks[path]?.content_hash === row.content_hash ? store.trackTags.tracks[path] : null);
  let year = $derived(tagState?.effective.find((tag) => tag.kind === "year") ?? null);
  let tags = $derived(tagState?.effective.filter((tag) => tag.kind === "tag") ?? []);
  let namesakes = $derived(row ? (rowMarks(store.libraryList).get(row.path)?.sameName ?? 0) : 0);
  let copies = $derived(row?.content_hash ? store.libraryList.filter((r) => r.content_hash === row!.content_hash).length : 0);
  let showAll = $state(false);
  const FEW = 8;
  let busy = $state(false);
  let gated = $derived(!!row && row.analyzed && !row.is_funkot && !store.allowNonFunkot);

  function clock(secs: number | null): string {
    if (secs === null || secs === undefined) return t.detailUnknown;
    return `${Math.floor(secs / 60)}:${String(secs % 60).padStart(2, "0")}`;
  }
  function yearSource(): string {
    const mode = tagState?.manual.year.mode;
    if (mode === "set") return t.detailYearManual;
    if (mode === "unset") return t.detailYearUnsetManual;
    return year ? t.detailYearAuto : "";
  }
  async function add() {
    if (!row || busy) return;
    const destination = store.destinationLabel;
    busy = true;
    try {
      const result = await store.doEnqueue(row.path);
      libraryView.show(result
        ? { at: "detail", tone: "ok", message: t.playlistAddResult(enqueueManyMessage(t, result), destination) }
        : { at: "detail", tone: "error", message: t.playlistError(store.lastError ?? "busy") });
    } finally { busy = false; }
  }
  async function searchBy(tag: { key: string; kind: "year" | "tag"; value: string }) {
    const before = libraryView.query;
    libraryView.query = addTag(before, tag);
    await tick();
    const count = libraryView.resultCount;
    libraryView.show({
      at: "detail", tone: "ok", message: t.searchAdded(tag.kind === "year" ? t.searchYearValue(tag.value) : tag.value, count),
      action: { label: t.undo, run: () => { libraryView.query = before; } },
    });
  }
  function edit(event: MouseEvent) {
    const snapshot = store.trackTags;
    const targets = row && snapshot ? tagTargets([row], snapshot) : [];
    if (!row || !snapshot || targets.length !== 1) { libraryView.show({ at: "detail", tone: "error", message: t.tagError("identity_unavailable") }); return; }
    tagEditorSession.open({ targets, revision: snapshot.revision, title: row.title || store.relName(row.path), initialStates: [snapshot.tracks[row.path]!], opener: event.currentTarget as HTMLElement });
  }
</script>

{#if !row}
  <p class="gone">{t.detailGone}</p>
{:else}
  <article class="detail" aria-labelledby="track-detail-title">
    <h2 id="track-detail-title" tabindex="-1">{row.title || store.relName(row.path)}</h2>
    <p class="artist">{row.artist || t.noLabel}{#if store.isNewArrival(row.path)} <span class="new-badge">NEW</span>{/if}</p>

    <p class="facts summary">
      <span><span class="sr-only">{t.detailDuration}{" "}</span>{clock(row.duration_secs)}</span>
      {#if fileFormat(row.path)}<span>{fileFormat(row.path)}</span>{/if}
      <span><span class="sr-only">{t.detailYear}{" "}</span>{year ? t.searchYearValue(year.value) : t.tagUnset}{#if yearSource()}{" "}<small>{yearSource()}</small>{/if}</span>
    </p>
    {#if namesakes > 1}<p class="note">{t.detailNamesakes(namesakes - 1)}</p>{/if}
    {#if copies > 1}<p class="note">{t.detailCopies(copies)}</p>{/if}

    <section aria-labelledby="track-detail-tags">
      <h3 id="track-detail-tags">{t.detailTags}</h3>
      {#if !tags.length && !year}<p class="hint">{t.detailNoTags}</p>{/if}
      <ul class="tags">
        {#if year}<li><button type="button" class="tag" aria-label={t.detailTagSearch(t.searchYearValue(year.value))} onclick={() => searchBy(year!)}>{t.searchYearValue(year.value)}</button></li>{/if}
        {#each showAll ? tags : tags.slice(0, FEW) as tag (tag.key)}
          <li><button type="button" class="tag" aria-label={t.detailTagSearch(tag.value)} onclick={() => searchBy(tag)}>{tag.value}</button></li>
        {/each}
      </ul>
      {#if tags.length > FEW}
        <button type="button" class="quiet more" aria-expanded={showAll} onclick={() => (showAll = !showAll)}>{showAll ? t.detailFewerTags : t.detailMoreTags(tags.length - FEW)}</button>
      {/if}
    </section>

    <div class="actions">
      <button type="button" class="primary edit" onclick={edit}>{t.detailEdit}</button>
      <button type="button" class="add" disabled={busy || gated || !store.canAddToSource} onclick={add}>{t.detailAdd(store.destinationLabel || t.playlistNormal)}</button>
      <FavoriteButton path={row.path} contentHash={row.content_hash} title={row.title} />
    </div>
    <NearFeedback at="detail" />

    <details class="tech">
      <summary>{t.detailTech}</summary>
      <dl class="facts">
        <div><dt>{t.detailFile}</dt><dd class="file">{store.relName(row.path)}</dd></div>
        <div><dt>{t.detailAnalysis}</dt><dd>{row.analyzed ? t.detailAnalyzed(row.is_funkot) : row.analysis_failed ? t.detailAnalysisFailed : t.detailNotAnalyzed}</dd></div>
        {#if row.analyzed}<div><dt></dt><dd>{t.detailBars(row.intro_bars, row.outro_structure_bars)}</dd></div>{/if}
        {#if tagState}<div><dt>{t.tagDiagnostics}</dt><dd>{t.tagMetadataStatus(tagState.metadata_status)} · {t.tagYearStatus(tagState.year_status)}</dd></div>{/if}
      </dl>
      <p class="hint">{t.tagFileUntouched}</p>
    </details>
  </article>
{/if}

<style>
  .detail { display: grid; gap: var(--space-sm); min-width: 0; }
  h2 { margin: 0; font-size: 1.35rem; font-weight: 700; line-height: 1.35; overflow-wrap: anywhere; }
  h3 { margin: 0 0 var(--space-xs); font-size: var(--font-size-sm); color: var(--color-text-dim); }
  p { margin: 0; overflow-wrap: anywhere; }
  .artist { color: var(--color-text-dim); }
  .new-badge { font-size: 0.7rem; font-weight: 700; padding: 0.1rem 0.35rem; border-radius: var(--radius-sm); background: var(--color-new-arrival-badge-bg); color: var(--color-new-arrival-badge-text); }
  .facts.summary { display: flex; flex-wrap: wrap; align-items: baseline; gap: var(--space-xs) var(--space-lg); font-weight: 700; font-variant-numeric: tabular-nums; }
  .summary small { font-weight: 400; }
  .note { padding: var(--space-sm) var(--space-md); border-radius: var(--radius-field); background: var(--color-hover-bg); font-size: var(--font-size-sm); }
  .actions { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-sm); padding-block: var(--space-sm); border-bottom: 1px solid var(--color-border); }
  .actions > button { min-height: max(var(--control-target), 2.5rem); padding-inline: var(--space-lg); font-size: var(--font-size-md); }
  .add { flex: 0 1 auto; text-align: center; background: transparent; border: 1.5px solid var(--color-text); font-weight: 700; }
  .add:disabled { background: var(--color-transport-disabled-bg); color: var(--color-transport-disabled-text); }
  .facts { display: grid; gap: var(--space-xs); margin: 0; }
  .facts div { display: flex; flex-wrap: wrap; gap: 0 var(--space-sm); }
  dt { flex: 0 0 6em; color: var(--color-text-dim); font-size: var(--font-size-sm); }
  dd { flex: 1 1 8em; margin: 0; min-width: 0; overflow-wrap: anywhere; font-variant-numeric: tabular-nums; }
  .file { font-size: var(--font-size-sm); }
  small, .hint { font-size: var(--font-size-sm); color: var(--color-text-dim); }
  .tags { list-style: none; display: flex; flex-wrap: wrap; gap: var(--space-xs); margin: 0 0 var(--space-xs); padding: 0; }
  .tag { text-align: start; background: var(--color-hover-bg); border-color: transparent; }
  .tag:hover:not(:disabled) { background: var(--color-pressed-bg); border-color: transparent; }
  .more { width: auto; }
  section { display: grid; justify-items: start; gap: var(--space-xs); }
  .tech summary { cursor: pointer; min-height: var(--control-target); display: flex; align-items: center; }
  .tech[open] { display: grid; gap: var(--space-xs); }
  .gone { color: var(--color-text-dim); }
</style>

<script lang="ts">
  // The tag editor in the track panel (#199 B, #200). Existing tags come first; a new tag is made
  // only when "Create a new tag" is chosen. The targets are frozen when the editor opens, every
  // change is listed before it is saved, and the audio files are never written.
  import { onMount, tick, untrack } from "svelte";
  import { store } from "../lib/state.svelte";
  import { i18n } from "../lib/i18n.svelte";
  import { libraryView, type FeedbackPlace } from "../lib/library-view.svelte";
  import { tagPatch, summarizeTags } from "../lib/tag-edit";
  import { buildTagIndex } from "../lib/tag-filter";
  import { cleanTag, defaultTagOption, MAX_TAG_SCALARS, MAX_TAGS, tagEntryOptions, tagKey, type TagEntryOption } from "../lib/tag-entry";
  import { tagEditorSession, type TagDraft, type TagEditorSession } from "../lib/tag-editor.svelte";
  import type { TagYear, TrackTagState } from "../lib/tauri";

  let { session, onclose }: { session: TagEditorSession; onclose: () => void } = $props();
  let t = $derived(i18n.t);
  // The panel remounts the editor for each session ({#key}), so the session is read once.
  const initial = untrack(() => session);
  const targets = initial.targets;
  let expectedRevision = $state(initial.revision);
  let displayed = $state<TrackTagState[]>(initial.initialStates);
  let yearMode = $state<TagDraft["yearMode"]>(initial.draft?.yearMode ?? "keep");
  let yearValue = $state(initial.draft?.yearValue ?? "");
  let add = $state(new Map<string, string>(initial.draft?.add ?? []));
  let remove = $state(new Map<string, string>(initial.draft?.remove ?? []));
  let entry = $state("");
  let listOpen = $state(false);
  let activeIndex = $state(-1);
  let note = $state("");
  let saving = $state(false);
  let reloading = $state(false);
  let error = $state<string | null>(null);
  let reloaded = $state(false);
  let field: HTMLInputElement;
  let root: HTMLFormElement;

  let total = $derived(displayed.length);
  let summary = $derived(summarizeTags(displayed));
  let attached = $derived(new Map(summary.map((item) => [item.tag.key, item.count])));
  let libraryTags = $derived(buildTagIndex(store.libraryList, store.trackTags).candidates.filter((c) => c.kind === "tag").map((c) => ({ key: c.key, value: c.value, count: c.count })));
  let options = $derived(listOpen ? tagEntryOptions(entry, libraryTags, attached, total, { add, remove }) : []);
  let years = $derived(new Set(displayed.map((s) => s.effective.find((tag) => tag.kind === "year")?.value ?? null)));
  let currentYear = $derived(years.size === 1 ? ([...years][0] ?? t.tagUnset) : t.tagMixed);
  let yearValid = $derived(yearMode !== "set" || /^\d{4}$/.test(yearValue.trim()) && Number(yearValue) >= 1000);
  let uniqueCount = $derived(new Set(targets.map((target) => target.expected_hash)).size);
  let changedElsewhere = $derived(!!store.trackTags && store.trackTags.revision !== expectedRevision);
  let readOnly = $derived(!!store.trackTags && !["ready", "missing"].includes(store.trackTags.store_status));
  let busy = $derived(saving || reloading);
  let single = $derived(displayed.length === 1 ? displayed[0] : null);

  type DiffLine = { kind: "year"; text: string } | { kind: "add" | "remove"; key: string; text: string };
  let diff = $derived.by(() => {
    const lines: DiffLine[] = [];
    if (yearMode !== "keep") {
      const to = yearMode === "auto" ? t.tagYearAuto : yearMode === "unset" ? t.tagYearUnset : yearValid ? t.searchYearValue(yearValue.trim()) : "?";
      lines.push({ kind: "year", text: t.tagDiffYear(currentYear, to) });
    }
    for (const [key, value] of add) lines.push({ kind: "add", key, text: t.tagDiffAdd(value, total - (attached.get(key) ?? 0)) });
    for (const [key, value] of remove) lines.push({ kind: "remove", key, text: t.tagDiffRemove(value, attached.get(key) ?? 0) });
    return lines;
  });

  onMount(() => {
    field?.focus();
  });

  function draft(): TagDraft { return { yearMode, yearValue, add: [...add], remove: [...remove] }; }
  /** The result is drawn where the editor was opened from: the detail, the selection bar or the row. */
  function placeAfterClose(): { at: FeedbackPlace; path?: string } {
    if (libraryView.detailPath) return { at: "detail" };
    if (targets.length === 1 && !initial.opener?.closest(".bar")) return { at: "row", path: targets[0]!.path };
    return { at: "selection" };
  }
  async function closeTo(message: string | null, tone: "ok" | "error" = "ok", reopen?: TagDraft) {
    const place = placeAfterClose();
    const opener = initial.opener;
    const reopenWith = reopen && { ...initial, revision: expectedRevision, initialStates: $state.snapshot(displayed), draft: reopen };
    onclose();
    await tick();
    if (message) libraryView.show({
      ...place, tone, message,
      ...(reopenWith ? { action: { label: t.tagDraftBack, run: () => tagEditorSession.open(reopenWith) } } : {}),
    });
    const back = libraryView.detailPath ? document.querySelector<HTMLElement>(".track-panel .edit")
      : opener?.isConnected ? opener
      : document.querySelector<HTMLElement>(`.library .row[data-path="${CSS.escape(targets[0]?.path ?? "")}"] .row-open`);
    back?.focus();
  }
  function cancel() {
    if (busy) return;
    void closeTo(diff.length ? t.tagCancelled : null, "ok", diff.length ? draft() : undefined);
  }

  function setAdd(key: string, value: string) { remove.delete(key); add.set(key, value); add = new Map(add); remove = new Map(remove); }
  function setRemove(key: string, value: string) { add.delete(key); remove.set(key, value); add = new Map(add); remove = new Map(remove); }
  function undo(key: string) { add.delete(key); remove.delete(key); add = new Map(add); remove = new Map(remove); }

  function refresh() {
    listOpen = true;
    note = "";
    const value = cleanTag(entry);
    if ([...value].length > MAX_TAG_SCALARS) { note = t.tagEntryTooLong(MAX_TAG_SCALARS); activeIndex = -1; return; }
    activeIndex = defaultTagOption(tagEntryOptions(entry, libraryTags, attached, total, { add, remove }));
  }
  function pick(o: TagEntryOption | undefined) {
    if (!o) return;
    if (o.kind === "existing" && o.state === "has") return;
    if (o.kind === "existing" && o.state === "added") { listOpen = false; entry = ""; return; }
    const after = summary.length + [...add.keys()].filter((k) => !attached.has(k)).length - remove.size;
    if (!attached.has(o.key) && after >= MAX_TAGS) { note = t.tagEntryFull(MAX_TAGS); return; }
    if ([...o.value].length > MAX_TAG_SCALARS) { note = t.tagEntryTooLong(MAX_TAG_SCALARS); return; }
    setAdd(o.key, o.value);
    note = t.tagEntryAdded(o.value);
    entry = ""; listOpen = false; activeIndex = -1;
    field.focus();
  }
  function onEntryKey(e: KeyboardEvent) {
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      if (!listOpen) { refresh(); return; }
      if (!options.length) return;
      activeIndex = (activeIndex + (e.key === "ArrowDown" ? 1 : -1) + options.length) % options.length;
    } else if (e.key === "Enter") {
      e.preventDefault();
      if (!cleanTag(entry)) return;
      if (!listOpen) { refresh(); return; }
      if (activeIndex < 0) { note = options.some((o) => o.kind === "existing") ? t.tagEntryChoose : t.tagEntryNoMatch; return; }
      pick(options[activeIndex]);
    } else if (e.key === "Escape" && listOpen && options.length) {
      e.preventDefault(); e.stopPropagation(); listOpen = false;
    }
  }
  function optionText(o: TagEntryOption) {
    if (o.kind === "new") return t.tagEntryNew(o.value);
    return o.value;
  }
  function optionNote(o: TagEntryOption) {
    if (o.kind === "new") return "";
    if (o.state === "has") return t.tagEntryHas;
    if (o.state === "added") return t.tagEntryAdding;
    if (o.state === "removed") return t.tagEntryRemoving;
    return o.partial ? t.tagEntryPartial(o.partial, total) : t.tagEntryLibrary(o.count);
  }

  async function save() {
    if (busy || readOnly || !diff.length) return;
    error = null;
    if (!yearValid) { error = "invalid_input"; return; }
    const year: TagYear | undefined = yearMode === "keep" ? undefined : yearMode === "set" ? { mode: "set", value: Number(yearValue.trim()) } : { mode: yearMode };
    saving = true;
    try {
      const result = await store.saveTrackTags({ targets, expected_revision: expectedRevision, patch: tagPatch(year, [...add.values()], [...remove.values()]) });
      await closeTo(result.changed ? t.tagSavedNear(result.changed) : t.tagNoop);
    } catch (cause) {
      error = String((cause as { code?: string })?.code ?? "persist_failed");
    } finally { saving = false; }
    // The message and the way to retry stay in view together.
    if (error) { await tick(); root?.querySelector(".foot")?.scrollIntoView({ block: "nearest" }); }
  }
  async function reload() {
    if (busy) return;
    reloading = true; reloaded = false;
    try {
      await store.reloadTrackTags();
      if (store.trackTagsError) { error = String((store.trackTagsError as { code?: string })?.code ?? "persist_failed"); return; }
      const snapshot = store.trackTags;
      if (!snapshot?.ready || !targets.every((target) => snapshot.tracks[target.path]?.content_hash === target.expected_hash)) { error = "identity_changed"; return; }
      displayed = targets.map((target) => JSON.parse(JSON.stringify(snapshot.tracks[target.path])));
      expectedRevision = snapshot.revision;
      error = null; reloaded = true;
    } finally { reloading = false; }
    // The reload button goes away once the snapshot is current; keep focus in the editor.
    await tick();
    if (!root?.contains(document.activeElement)) (field?.disabled ? root?.querySelector<HTMLElement>(".save") : field)?.focus();
  }
  function candidateYear(raw: string): number | null {
    const match = /^(\d{4})(?:$|[-T])/.exec(raw.trim());
    const year = match ? Number(match[1]) : 0;
    return year >= 1000 && year <= 9999 ? year : null;
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<form class="editor" bind:this={root} aria-labelledby="tag-editor-title" onsubmit={(e) => { e.preventDefault(); void save(); }}
  onkeydown={(e) => { if (e.key === "Escape" && !e.defaultPrevented) { e.preventDefault(); cancel(); } }}>
  <h2 id="tag-editor-title">{t.tagEditorTitle(initial.title)}</h2>
  {#if targets.length > 1}<p class="frozen">{t.tagFrozen(targets.length)}</p>{/if}
  {#if uniqueCount !== targets.length}<p class="hint">{t.tagSharedIdentity(uniqueCount)}</p>{/if}

  <fieldset class="year" disabled={busy || readOnly}>
    <legend>{t.tagYear} <small>{t.tagYearNow(currentYear === t.tagUnset || currentYear === t.tagMixed ? currentYear : t.searchYearValue(currentYear))}</small></legend>
    <div class="year-modes">
      {#each [["keep", t.tagYearKeep], ["auto", t.tagYearAuto], ["unset", t.tagYearUnset], ["set", t.tagYearSet]] as [mode, label]}
        <label><input type="radio" name="tag-year" value={mode} bind:group={yearMode} /> {label}</label>
      {/each}
    </div>
    {#if yearMode === "set"}
      <label class="year-input">{t.tagYearSet}
        <input inputmode="numeric" maxlength="4" bind:value={yearValue} aria-invalid={!yearValid && yearValue !== "" ? "true" : undefined} aria-describedby="tag-year-hint" />
      </label>
      {#if !yearValid && yearValue !== ""}<p class="hint warn" id="tag-year-hint">{t.tagYearInvalid}</p>{/if}
    {/if}
    {#if single?.candidates.length}
      <div class="candidates">
        <span class="hint">{t.tagYearCandidates}</span>
        {#each single.candidates as candidate}
          {@const year = candidateYear(candidate.raw_value)}
          {#if year}<button type="button" onclick={() => { yearMode = "set"; yearValue = String(year); }}>{t.tagAdoptYear(year)} <small>{candidate.raw_key}</small></button>{/if}
        {/each}
      </div>
    {/if}
  </fieldset>

  <section class="tags" aria-labelledby="tag-editor-current">
    <h3 id="tag-editor-current">{t.tagCurrentTags}</h3>
    {#if !summary.length && !add.size}<p class="hint">{t.tagEmpty}</p>{/if}
    <ul class="chips">
      {#each summary as item (item.tag.key)}
        {@const key = item.tag.key}
        {@const value = item.tag.value}
        <li class="chip" class:removing={remove.has(key)} class:adding={add.has(key)}>
          <span class="chip-value">{value}{#if total > 1}<small>{t.tagPresent(item.count, total)}</small>{/if}</span>
          {#if add.has(key) || remove.has(key)}
            <small class="pending">{add.has(key) ? t.tagEntryAdding : t.tagEntryRemoving}</small>
            <button type="button" class="quiet" disabled={busy || readOnly} aria-label={t.tagChipUndo(value)} onclick={() => undo(key)}>{t.tagUndo}</button>
          {:else if item.count < total}
            <button type="button" class="quiet" disabled={busy || readOnly} onclick={() => setAdd(key, value)}>{t.tagChipAddAll(value, total)}</button>
            <button type="button" class="quiet" disabled={busy || readOnly} onclick={() => setRemove(key, value)}>{t.tagChipRemoveAll(value, total)}</button>
          {:else}
            <button type="button" class="quiet icon-button" disabled={busy || readOnly} aria-label={t.tagChipRemove(value)} title={t.tagChipRemove(value)} onclick={() => setRemove(key, value)}>×</button>
          {/if}
        </li>
      {/each}
      {#each [...add].filter(([key]) => !attached.has(key)) as [key, value] (key)}
        <li class="chip adding"><span class="chip-value">+ {value}</span><small class="pending">{t.tagEntryAdding}</small>
          <button type="button" class="quiet" disabled={busy || readOnly} aria-label={t.tagChipUndo(value)} onclick={() => undo(key)}>{t.tagUndo}</button></li>
      {/each}
    </ul>
  </section>

  <div class="entry">
    <label for="tag-entry">{t.tagEntryLabel}</label>
    <input id="tag-entry" bind:this={field} bind:value={entry} autocomplete="off" role="combobox" placeholder={t.tagEntryPlaceholder}
      disabled={busy || readOnly} aria-expanded={options.length > 0} aria-controls="tag-entry-options" aria-autocomplete="list"
      aria-activedescendant={options.length && activeIndex >= 0 ? `tag-entry-${activeIndex}` : undefined} aria-describedby="tag-entry-note"
      oninput={refresh} onkeydown={onEntryKey} />
    {#if options.length}
      <div class="options" id="tag-entry-options" role="listbox" aria-label={t.tagEntryOptions}>
        {#each options as o, i (o.key + o.kind)}
          <!-- svelte-ignore a11y_interactive_supports_focus, a11y_click_events_have_key_events -->
          <div class="option" class:active={i === activeIndex} class:new={o.kind === "new"} class:off={o.kind === "existing" && o.state === "has"}
            role="option" id={`tag-entry-${i}`} aria-selected={i === activeIndex} aria-disabled={o.kind === "existing" && o.state === "has" || undefined}
            onpointerdown={(e) => e.preventDefault()} onclick={() => pick(o)}>
            <span class="value">{optionText(o)}</span>{#if optionNote(o)}<small>{optionNote(o)}</small>{/if}
          </div>
        {/each}
      </div>
    {/if}
    <p class="hint" id="tag-entry-note" aria-live="polite">{note}</p>
  </div>

  {#if single?.manual.suppressed_auto_tags.length}
    <section class="suppressed" aria-labelledby="tag-editor-suppressed">
      <h3 id="tag-editor-suppressed">{t.tagSuppressed}</h3>
      <p class="hint">{t.tagSuppressedHint}</p>
      <div class="chips">
        {#each single.manual.suppressed_auto_tags as tag}
          <button type="button" disabled={busy || readOnly} onclick={() => setAdd(tagKey(tag), tag)}>{t.tagRestore}: {tag}</button>
        {/each}
      </div>
    </section>
  {/if}

  <section class="diff" aria-labelledby="tag-editor-diff">
    <h3 id="tag-editor-diff">{t.tagDiff}</h3>
    {#if diff.length}
      <ul>{#each diff as line}<li class={line.kind}>{line.text}</li>{/each}</ul>
    {:else}<p class="hint">{t.tagDiffNone}</p>{/if}
    <p class="hint">{t.tagFileUntouched}</p>
  </section>

  <div class="foot">
    {#if readOnly}<p class="banner error" role="alert">{t.tagError("store_read_only")}</p>{/if}
    {#if changedElsewhere && !error}<p class="banner" role="status">{t.tagSnapshotChanged}</p>{/if}
    {#if error}<p class="banner error" role="alert">{t.tagError(error)}</p>{/if}
    {#if reloaded}<p class="banner" role="status">{t.tagReloaded}</p>{/if}
    {#if error || changedElsewhere}<button type="button" disabled={busy} onclick={reload}>{reloading ? t.tagReloading : t.tagReload}</button>{/if}
    <button type="button" class="quiet" disabled={busy} onclick={cancel}>{t.cancelAction}</button>
    <button type="submit" class="primary save" disabled={busy || readOnly || !diff.length}>{saving ? t.tagSaving : diff.length ? t.tagSaveCount(diff.length) : t.tagSave}</button>
  </div>
</form>

<style>
  .editor { display: grid; gap: var(--space-md); min-width: 0; }
  h2 { margin: 0; font-size: var(--font-size-lg); overflow-wrap: anywhere; }
  h3 { margin: 0 0 var(--space-xs); font-size: var(--font-size-sm); color: var(--color-text-dim); }
  p { margin: 0; overflow-wrap: anywhere; }
  small, .hint { font-size: var(--font-size-sm); color: var(--color-text-dim); }
  .warn { color: var(--color-status-failed); }
  .frozen { padding: var(--space-xs) var(--space-sm); border-inline-start: 3px solid var(--color-accent-text); background: var(--color-panel-bg); }
  fieldset { display: grid; gap: var(--space-sm); min-width: 0; margin: 0; padding: var(--space-sm); border: 1px solid var(--color-border); border-radius: var(--radius-sm); }
  legend { padding: 0 var(--space-xs); overflow-wrap: anywhere; }
  .year-modes { display: flex; flex-wrap: wrap; gap: 0 var(--space-md); }
  .year-modes label { display: flex; align-items: center; gap: var(--space-xs); min-height: var(--control-target); }
  .year-modes input { flex: none; width: 1.2rem; height: 1.2rem; margin: 0; accent-color: var(--color-accent-bg); }
  .year-input { display: grid; gap: var(--space-xs); max-width: 12rem; }
  .candidates { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-xs); }
  .chips { list-style: none; display: flex; flex-wrap: wrap; gap: var(--space-xs); margin: 0; padding: 0; }
  .chip { display: flex; flex-wrap: wrap; align-items: center; gap: 0 var(--space-xs); max-width: 100%; padding-inline-start: var(--space-sm); border: 1px solid var(--color-border); border-radius: var(--radius-sm); }
  .chip-value { min-width: 0; overflow-wrap: anywhere; }
  .chip-value small { display: block; }
  .chip.removing .chip-value { text-decoration: line-through; color: var(--color-text-dim); }
  .chip.adding { border-style: dashed; border-color: var(--color-accent-text); }
  .chip button { width: auto; }
  .entry { position: relative; display: grid; gap: var(--space-xs); }
  .entry input { box-sizing: border-box; width: 100%; min-width: 0; }
  .options { display: grid; max-height: 40vh; overflow-y: auto; border: 1px solid var(--color-border); border-radius: var(--radius-sm); background: var(--color-menu-bg); }
  .option { display: flex; flex-wrap: wrap; align-items: baseline; gap: 0 var(--space-sm); min-height: var(--control-target); box-sizing: border-box; padding: var(--space-xs) var(--space-sm); cursor: pointer; }
  .option .value { flex: 1 1 8rem; min-width: 0; overflow-wrap: anywhere; }
  .option.active { background: var(--color-hover-bg); outline: 2px solid var(--color-accent-text); outline-offset: -2px; }
  .option.new { border-top: 1px solid var(--color-border); font-weight: 600; }
  .option.off { color: var(--color-text-dim); cursor: default; }
  .diff ul { margin: 0; padding-inline-start: 1.2em; max-height: 24vh; overflow-y: auto; }
  .diff .add { color: var(--color-status-playing); }
  .diff .remove { color: var(--color-status-failed); }
  .foot { display: flex; flex-wrap: wrap; justify-content: flex-end; gap: var(--space-sm); padding: var(--space-sm) 0; background: var(--color-bg); border-top: 1px solid var(--color-border); }
  .foot button { width: auto; }
  .banner { flex-basis: 100%; padding: var(--space-xs) var(--space-sm); border-inline-start: 3px solid var(--color-status-playing); background: var(--color-panel-bg); }
  .banner.error { border-inline-start-color: var(--color-status-failed); }
</style>

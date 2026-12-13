<script lang="ts">
  // The condition line under the entry, the condition list (sheet) and the zero-result fixes.
  // Pausing keeps a condition's value and place; it only leaves the result and the counts.
  import { tick } from "svelte";
  import { i18n } from "../lib/i18n.svelte";
  import { libraryView } from "../lib/library-view.svelte";
  import {
    active, conditions, emptyQuery, hasConditions, pauseYears, remove, setYearUnset, togglePaused, zeroResult,
    UNSET, type ActiveSearch, type ConditionKey, type SearchQuery, type ZeroFix,
  } from "../lib/search-query";
  import { conditionLabel, joinWord, kindWord, labelOf, sentence } from "../lib/search-labels";
  import NearFeedback from "./NearFeedback.svelte";

  let { countShown, resultCount, pendingNoYear, newOnly, onshow }: {
    countShown: (a: ActiveSearch) => number;
    resultCount: number;
    pendingNoYear: number;
    newOnly: boolean;
    onshow: () => void;
  } = $props();
  let t = $derived(i18n.t);
  let q = $derived(libraryView.query);
  let all = $derived(conditions(q));
  let on = $derived(all.filter((c) => !c.paused));
  let pausedCount = $derived(all.length - on.length);
  let a = $derived(active(q));
  let zero = $derived(resultCount === 0 && on.length > 0 ? zeroResult(q, countShown) : null);
  let sheet = $state<HTMLElement | null>(null);
  let opener: HTMLElement | null = null;
  const WIDE = 4, NARROW = 2;

  const n = (query: SearchQuery) => countShown(active(query));
  function place() { return libraryView.sheetOpen ? "sheet" as const : "query" as const; }
  function change(next: SearchQuery, message: (count: number) => string, undo = true) {
    const before = libraryView.query;
    libraryView.query = next;
    libraryView.show({
      at: place(), tone: "ok", message: message(n(next)),
      ...(undo ? { action: { label: t.undo, run: () => { libraryView.query = before; libraryView.show({ at: place(), tone: "ok", message: t.searchRestored(n(before)) }); } } } : {}),
    });
  }
  function drop(key: ConditionKey) { const label = labelOf(t, q, key); change(remove(q, key), (c) => t.searchRemoved(label, c)); }
  function pause(key: ConditionKey) {
    const label = labelOf(t, q, key), was = q.paused.includes(key);
    change(togglePaused(q, key), (c) => (was ? t.searchResumed(label, c) : t.searchPaused(label, c)), false);
  }
  function clearAll() { change(emptyQuery, (c) => t.searchCleared(c)); }
  function setMode(mode: "all" | "any") { change({ ...q, mode }, (c) => t.searchModeChanged(mode === "any", c), false); }
  function fix(f: ZeroFix) {
    if (f.kind === "pause") pause(f.key);
    else if (f.kind === "pauseYears") change(pauseYears(q), (c) => t.searchPaused(t.zeroPauseYears(q.tags.filter((x) => x.kind === "year").length), c), false);
    else setMode("any");
  }
  function fixLabel(f: ZeroFix) { return f.kind === "pause" ? t.zeroPause(labelOf(t, q, f.key)) : f.kind === "pauseYears" ? t.zeroPauseYears(q.tags.filter((x) => x.kind === "year").length) : t.zeroAny; }

  async function openSheet(event: Event, focusKey?: ConditionKey) {
    opener = event.currentTarget as HTMLElement;
    libraryView.sheetOpen = true;
    if (libraryView.feedback?.at === "query") libraryView.dismiss();
    await tick();
    const target = focusKey ? sheet?.querySelector<HTMLElement>(`[data-key="${CSS.escape(focusKey)}"] button`) : sheet?.querySelector<HTMLElement>("h3");
    target?.focus();
    target?.scrollIntoView({ block: "nearest" });
  }
  async function closeSheet(toList: boolean) {
    libraryView.sheetOpen = false;
    if (libraryView.feedback?.at === "sheet") libraryView.dismiss();
    await tick();
    if (toList) onshow();
    else (opener?.isConnected ? opener : document.querySelector<HTMLElement>(".library .search"))?.focus();
  }
  // The sheet closes with nothing left in it; the result and its undo are shown at the entry.
  async function clearFromSheet() {
    libraryView.sheetOpen = false;
    clearAll();
    await tick();
    document.querySelector<HTMLElement>(".library .search")?.focus();
  }
  $effect(() => { if (!hasConditions(q) && libraryView.sheetOpen) libraryView.sheetOpen = false; });
</script>

{#if all.length}
  <div class="line">
    <div class="terms" role="group" aria-label={t.conditionsLabel(all.length)}>
      {#each on as c, i (c.key)}
        {#if i}<span class="join" class:wide-only={i >= NARROW} class:hidden={i >= WIDE} aria-hidden="true">{joinWord(t, q, on[i - 1], c)}</span>{/if}
        <span class="term" class:wide-only={i >= NARROW} class:hidden={i >= WIDE}>
          <button type="button" class="quiet term-label" aria-label={t.conditionShow(conditionLabel(t, c))} onclick={(e) => openSheet(e, c.key)}>{conditionLabel(t, c)}</button>
          <button type="button" class="quiet icon-button term-x" aria-label={t.conditionRemove(conditionLabel(t, c))} onclick={() => drop(c.key)}>×</button>
        </span>
      {/each}
      {#if !on.length}<span class="none">{t.conditionsAllPaused}</span>{/if}
      {#if on.length > NARROW}<span class="more narrow-only">{t.conditionsMore(on.length - NARROW)}</span>{/if}
      {#if on.length > WIDE}<span class="more wide-only">{t.conditionsMore(on.length - WIDE)}</span>{/if}
    </div>
    <button type="button" class="logic" class:marked={q.mode === "any" || q.yearUnset || pausedCount > 0 || newOnly}
      aria-expanded={libraryView.sheetOpen} aria-controls="search-sheet"
      onclick={(e) => (libraryView.sheetOpen ? closeSheet(false) : openSheet(e))}>{t.conditionsButton(all.length, pausedCount, q.mode === "any" && q.tags.length > 1)}</button>
    <button type="button" class="quiet icon-button" aria-label={t.conditionsClear} title={t.conditionsClear} onclick={clearAll}>×</button>
  </div>
{/if}

{#if !libraryView.sheetOpen}<NearFeedback at="query" />{/if}

{#if zero}
  <div class="zero" role="status">
    <p>{zero.reason === "unsetVsYear" ? t.zeroUnsetVsYear(zero.years.map((y) => t.searchYearValue(y)).join("・")) : t.zeroNone}{zero.fixes.length ? "" : ` ${t.zeroNoFix}`}</p>
    {#if zero.fixes.length}<p class="how">{t.zeroHowResume}</p>{/if}
    {#if newOnly}<p class="how">{t.zeroNewOnly}</p>{/if}
    <div class="fixes">
      {#each zero.fixes as f}
        <button type="button" onclick={() => fix(f)}>{fixLabel(f)} <small>{t.searchTracks(f.count)}</small></button>
      {/each}
    </div>
  </div>
{/if}
{#if libraryView.sheetOpen && all.length}
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <section class="sheet" id="search-sheet" bind:this={sheet} aria-labelledby="search-sheet-title"
    onkeydown={(e) => { if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); void closeSheet(false); } }}>
    <div class="sheet-head">
      <h3 id="search-sheet-title" tabindex="-1">{t.sheetTitle(all.length, pausedCount)}</h3>
      <span class="count">{t.searchTracks(resultCount)}</span>
      <button type="button" class="quiet icon-button" aria-label={t.sheetClose} title={t.sheetClose} onclick={() => closeSheet(false)}>×</button>
    </div>
    <p class="sentence">{sentence(t, q)}</p>
    <NearFeedback at="sheet" />
    <ul class="conditions" aria-label={t.conditionsLabel(all.length)}>
      {#each all as c (c.key)}
        {@const label = conditionLabel(t, c)}
        {@const toggled = n(togglePaused(q, c.key))}
        {@const dropped = c.paused ? null : n(remove(q, c.key))}
        <li class="condition" class:paused={c.paused} data-key={c.key}>
          <span class="kind">{kindWord(t, c.kind)}</span>
          <span class="value">{c.kind === "unset" ? t.tagUnset : c.kind === "text" ? c.value : label}{#if c.paused}<small class="state">{t.conditionPausedState}</small>{/if}</span>
          <span class="effect">{c.paused ? t.conditionIfResumed(toggled) : t.conditionIfPaused(toggled)}</span>
          <span class="actions">
            <button type="button" class="pause" aria-pressed={c.paused} aria-label={c.paused ? t.conditionResumeLabel(label, toggled) : t.conditionPauseLabel(label, toggled)} onclick={() => pause(c.key)}>{c.paused ? t.conditionResume : t.conditionPause}</button>
            <button type="button" class="quiet icon-button" aria-label={t.conditionRemoveCount(label, dropped)} onclick={() => drop(c.key)}>×</button>
          </span>
        </li>
      {/each}
    </ul>
    {#if q.tags.length > 1}
      <fieldset class="mode">
        <legend>{t.sheetMode}</legend>
        <label><input type="radio" name="search-mode" checked={q.mode === "all"} onchange={() => setMode("all")} /> {t.sheetModeAll} <small>{t.sheetModeAllHint(n({ ...q, mode: "all" }))}</small></label>
        <label><input type="radio" name="search-mode" checked={q.mode === "any"} onchange={() => setMode("any")} /> {t.sheetModeAny} <small>{t.searchTracks(n({ ...q, mode: "any" }))}</small></label>
      </fieldset>
    {/if}
    <label class="unset"><input type="checkbox" checked={a.yearUnset} onchange={() => { const on = !a.yearUnset; change(setYearUnset(q, on), (c) => (on ? t.searchAdded(t.conditionUnset, c) : t.searchRemoved(t.conditionUnset, c))); }} />
      {t.sheetUnset} <small>{t.sheetUnsetHint(n(setYearUnset(q, !a.yearUnset)))}</small></label>
    <div class="sheet-foot">
      <button type="button" class="quiet" onclick={clearFromSheet}>{t.sheetClearAll}</button>
      <button type="button" class="primary" onclick={() => closeSheet(true)}>{t.sheetShow(resultCount)}</button>
    </div>
  </section>
{/if}

{#if a.yearUnset && pendingNoYear > 0}<p class="pending">{t.pendingNoYear(pendingNoYear)}</p>{/if}

<style>
  .line { display: flex; align-items: center; gap: var(--space-xs); min-width: 0; padding-bottom: var(--space-xs); }
  .terms { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-xs); flex: 1 1 auto; min-width: 0; }
  .term { display: inline-flex; align-items: center; min-width: 0; max-width: 100%; border: 1px solid var(--color-border); border-radius: var(--radius-sm); }
  .term-label { width: auto; min-width: 0; padding-inline: var(--space-sm); text-align: start; overflow-wrap: anywhere; }
  .term-x { flex: 0 0 auto; }
  .join, .more, .none { font-size: var(--font-size-sm); color: var(--color-text-dim); }
  .hidden { display: none; }
  .narrow-only { display: none; }
  .logic { width: auto; flex: 0 1 auto; }
  .logic.marked { outline: 2px solid var(--color-accent-text); outline-offset: -2px; }
  @container shell not (min-width: 48rem) {
    .wide-only { display: none; }
    .narrow-only { display: inline; }
  }

  .sheet { display: grid; gap: var(--space-sm); margin: 0 0 var(--space-sm); padding: var(--space-sm); border: 1px solid var(--color-border); border-radius: var(--radius-sm); background: var(--color-panel-bg); }
  .sheet-head { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-sm); }
  .sheet-head h3 { flex: 1 1 auto; margin: 0; font-size: var(--font-size-md); overflow-wrap: anywhere; }
  .count { font-variant-numeric: tabular-nums; }
  .sentence { margin: 0; overflow-wrap: anywhere; }
  .conditions { list-style: none; margin: 0; padding: 0; display: grid; gap: var(--space-xs); }
  .condition { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-xs) var(--space-sm); padding: var(--space-xs) 0; border-bottom: 1px solid var(--color-border); }
  .condition.paused .value { text-decoration: line-through; color: var(--color-text-dim); }
  .kind { flex: 0 0 auto; font-size: var(--font-size-sm); color: var(--color-text-dim); }
  .value { flex: 1 1 8rem; min-width: 0; overflow-wrap: anywhere; }
  .state { margin-inline-start: var(--space-sm); font-size: var(--font-size-sm); text-decoration: none; display: inline-block; }
  .effect { flex: 0 0 auto; font-size: var(--font-size-sm); color: var(--color-text-dim); font-variant-numeric: tabular-nums; }
  .actions { display: flex; gap: var(--space-xs); margin-inline-start: auto; }
  .pause { width: auto; }
  .pause[aria-pressed="true"] { outline: 2px solid var(--color-accent-text); outline-offset: -2px; }
  .mode { display: grid; gap: var(--space-xs); margin: 0; border: 1px solid var(--color-border); border-radius: var(--radius-sm); padding: var(--space-sm); }
  .mode label, .unset { display: flex; flex-wrap: wrap; align-items: center; gap: 0 var(--space-sm); min-height: var(--control-target); }
  .mode input, .unset input { flex: none; width: 1.2rem; height: 1.2rem; margin: 0; accent-color: var(--color-accent-bg); }
  small { font-size: var(--font-size-sm); color: var(--color-text-dim); }
  .sheet-foot { display: flex; flex-wrap: wrap; justify-content: space-between; gap: var(--space-sm); }
  .sheet-foot button { width: auto; }

  .zero { margin: 0 0 var(--space-sm); padding: var(--space-sm); border: 1px dashed var(--color-border); border-radius: var(--radius-sm); }
  .zero p { margin: 0 0 var(--space-xs); overflow-wrap: anywhere; }
  .how, .pending { font-size: var(--font-size-sm); color: var(--color-text-dim); }
  .pending { margin: 0 0 var(--space-sm); }
  .fixes { display: flex; flex-wrap: wrap; gap: var(--space-sm); }
  .fixes button { width: auto; text-align: start; }
</style>

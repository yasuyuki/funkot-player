<script lang="ts">
  // The one entry (#199 One Entry Liner): typing offers years, tags and the text itself as
  // separate options; choosing one adds it as a condition. Nothing is added without a choice.
  import { i18n } from "../lib/i18n.svelte";
  import { libraryView } from "../lib/library-view.svelte";
  import { active, chooseOption, firstEnabled, optionDisabled, searchOptions, type ActiveSearch, type SearchOption } from "../lib/search-query";
  import { conditionLabel } from "../lib/search-labels";
  import type { TagIndex } from "../lib/tag-filter";

  let { index, countAll, countShown }: {
    index: TagIndex;
    countAll: (a: ActiveSearch) => number;
    countShown: (a: ActiveSearch) => number;
  } = $props();
  let t = $derived(i18n.t);
  let input = $state("");
  let open = $state(false);
  let activeIndex = $state(-1);
  let field: HTMLInputElement;
  let options = $derived(open ? searchOptions(input, libraryView.query, index, countAll, countShown) : []);
  let showAfter = $derived(options.some((o) => o.after !== null));

  function refresh() {
    open = true;
    activeIndex = firstEnabled(searchOptions(input, libraryView.query, index, countAll, countShown));
  }
  function kindOf(o: SearchOption) { return o.kind === "year" ? t.searchKindYear : o.kind === "tag" ? t.searchKindTag : t.searchKindText; }
  function valueOf(o: SearchOption) { return o.kind === "text" ? t.searchTextOption(o.value) : o.kind === "year" ? t.searchYearValue(o.value) : o.value; }
  function noteOf(o: SearchOption) {
    if (o.inUse) return o.inUse === "paused" ? t.searchInUsePaused : t.searchInUse;
    if (o.kind === "text" && o.empty) return t.searchTextEmpty;
    return "";
  }
  function choose(i: number) {
    const o = options[i];
    if (!o || optionDisabled(o)) return;
    const before = libraryView.query;
    const next = chooseOption(before, o);
    libraryView.query = next;
    input = ""; open = false; activeIndex = -1;
    const label = conditionLabel(t, o.kind === "text" ? { kind: "text", value: o.value } : { kind: o.kind, value: o.value });
    libraryView.show({
      at: "query", tone: "ok",
      message: t.searchAdded(label, countShown(active(next))),
      action: { label: t.undo, run: () => { libraryView.query = before; libraryView.show({ at: "query", tone: "ok", message: t.searchRestored(countShown(active(before))) }); } },
    });
    field.focus();
  }
  function move(step: number) {
    if (!options.length) return;
    let i = activeIndex;
    for (let n = 0; n < options.length; n++) {
      i = (i + step + options.length) % options.length;
      if (!optionDisabled(options[i])) { activeIndex = i; return; }
    }
  }
  function onkeydown(e: KeyboardEvent) {
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === "ArrowDown") { e.preventDefault(); if (!open) refresh(); else move(1); }
    else if (e.key === "ArrowUp") { e.preventDefault(); move(-1); }
    else if (e.key === "Enter") {
      e.preventDefault();
      if (!open) refresh();
      else if (activeIndex >= 0) choose(activeIndex);
    } else if (e.key === "Escape") {
      if (open && options.length) { e.preventDefault(); open = false; }
      else if (input) { e.preventDefault(); input = ""; }
    }
  }
</script>

<div class="entry">
  <input bind:this={field} class="search" type="search" role="combobox" autocomplete="off"
    aria-label={t.searchEntryLabel} placeholder={t.searchEntryPlaceholder}
    aria-expanded={options.length > 0} aria-controls="search-options" aria-autocomplete="list"
    aria-activedescendant={options.length && activeIndex >= 0 ? `search-option-${activeIndex}` : undefined}
    bind:value={input} oninput={refresh} {onkeydown}
    onblur={() => setTimeout(() => { if (!field?.matches(":focus")) open = false; }, 150)} />
  {#if options.length}
    <div class="options" id="search-options" role="listbox" aria-label={t.searchOptionsLabel}>
      {#if showAfter}<p class="columns" aria-hidden="true"><span>{t.searchColumnAll}</span><span>{t.searchColumnAfter}</span></p>{/if}
      {#each options as o, i (o.kind === "text" ? "text" : o.key)}
        {@const note = noteOf(o)}
        <!-- svelte-ignore a11y_interactive_supports_focus, a11y_click_events_have_key_events -->
        <div class="option" class:active={i === activeIndex} class:off={optionDisabled(o)} role="option" id={`search-option-${i}`}
          aria-selected={i === activeIndex} aria-disabled={optionDisabled(o) || undefined}
          aria-label={t.searchOptionLabel(kindOf(o), valueOf(o), o.total, o.after, note) + (o.kind !== "text" && o.similarTo ? `, ${t.searchSimilar(o.similarTo)}` : "")}
          onpointerdown={(e) => e.preventDefault()} onclick={() => choose(i)}>
          <span class="kind">{kindOf(o)}</span>
          <span class="value">{valueOf(o)}
            {#if note}<small>{note}</small>{:else if o.kind !== "text" && o.similarTo}<small>{t.searchSimilar(o.similarTo)}</small>{/if}
          </span>
          {#if !o.inUse}
            <span class="n">{t.searchTracks(o.total)}</span>
            {#if showAfter}<span class="n after">{#if o.after !== null}<b>{t.searchTracks(o.after)}</b>{/if}</span>{/if}
          {/if}
        </div>
      {/each}
    </div>
  {/if}
</div>

<style>
  .entry { position: relative; flex: 1 1 5rem; min-width: 0; }
  .search { box-sizing: border-box; width: 100%; min-width: 0; border: 1px solid var(--color-border); }
  .options {
    position: absolute; z-index: 30; top: calc(100% + 2px); left: 0; right: 0; min-width: min(22rem, 90vw);
    max-height: min(60vh, 28rem); overflow-y: auto; padding: var(--space-xs) 0;
    background: var(--color-menu-bg); border: 1px solid var(--color-border); border-radius: var(--radius-sm);
    box-shadow: 0 8px 24px var(--color-popup-shadow);
  }
  .columns { display: flex; justify-content: flex-end; gap: var(--space-md); margin: 0; padding: 0 var(--space-sm); font-size: var(--font-size-sm); color: var(--color-text-dim); }
  .option {
    display: flex; flex-wrap: wrap; align-items: baseline; gap: 0 var(--space-sm);
    min-height: var(--control-target); box-sizing: border-box; padding: var(--space-xs) var(--space-sm); cursor: pointer;
  }
  .option.active { background: var(--color-hover-bg); outline: 2px solid var(--color-accent-text); outline-offset: -2px; }
  .option.off { cursor: default; color: var(--color-text-dim); }
  .kind { flex: 0 0 auto; font-size: var(--font-size-sm); color: var(--color-text-dim); }
  .value { flex: 1 1 8rem; min-width: 0; overflow-wrap: anywhere; }
  .value small { display: block; color: var(--color-text-dim); font-size: var(--font-size-sm); }
  .n { flex: 0 0 auto; margin-inline-start: auto; font-size: var(--font-size-sm); font-variant-numeric: tabular-nums; color: var(--color-text-dim); }
  .n.after { min-width: 4em; text-align: end; margin-inline-start: 0; color: var(--color-text); }
</style>

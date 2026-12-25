<script lang="ts">
  import { tick } from "svelte";
  import { store } from "../../lib/state.svelte";
  import { toast, BULK_DISMISS_MS } from "../../lib/toast.svelte";
  import ChipEditor from "./ChipEditor.svelte";
  import type { TrackRow } from "../../lib/tauri";
  import { i18n } from "../../lib/i18n.svelte";
  import { enqueueManyMessage } from "../../lib/messages";
  import { ui } from "../../lib/ui.svelte";
  import { groupedKeys, groupHeaderKey, groupSlices } from "../../lib/list-window";
  import { WindowedList } from "../../lib/list-window.svelte";
  import { SvelteMap } from "svelte/reactivity";

  let t = $derived(i18n.t);

  let openChipKey = $state<string | null>(null);
  let busy = $state(false);
  const wideMedia = typeof window !== "undefined" && typeof window.matchMedia === "function"
    ? window.matchMedia("(min-width: 48rem)")
    : null;
  let wideLayout = $state(wideMedia ? wideMedia.matches : true);
  $effect(() => {
    if (!wideMedia) return;
    const onChange = (e: MediaQueryListEvent) => { wideLayout = e.matches; };
    wideLayout = wideMedia.matches;
    wideMedia.addEventListener("change", onChange);
    return () => wideMedia.removeEventListener("change", onChange);
  });

  let rows = $derived(store.libraryList);
  let labelingPath = $derived(store.labelingPath);

  type FolderGroup = {
    key: string;
    title: string;
    absDir: string;
    tracks: TrackRow[];
  };

  function topSegment(rel: string): string {
    const i = rel.indexOf("/");
    if (i < 0) return "";
    return rel.slice(0, i);
  }

  function folderAbsDir(firstPath: string, segment: string): string {
    const musicDir = store.dirs?.music_dir;
    if (!musicDir) return "";
    if (!segment) return musicDir;
    const after = firstPath.slice(musicDir.length);
    const sep = after.startsWith("\\") ? "\\" : "/";
    return `${musicDir}${sep}${segment}`;
  }

  function rootHeading(): string {
    const md = store.dirs?.music_dir;
    if (!md) return t.rootFolder;
    return store.pathBasename(md) || t.rootFolder;
  }

  /// One group per top-level segment, in first-appearance order. `scan_tracks`
  /// sorts whole paths, so root-level files interleave with directory names;
  /// grouping by runs would repeat the `""` key, which Svelte rejects
  /// (`each_key_duplicate`).
  let groups = $derived.by(() => {
    const byKey = new Map<string, FolderGroup>();
    for (const row of rows) {
      const seg = topSegment(store.relName(row.path));
      let group = byKey.get(seg);
      if (!group) {
        group = {
          key: seg,
          title: seg || rootHeading(),
          absDir: folderAbsDir(row.path, seg),
          tracks: [],
        };
        byKey.set(seg, group);
      }
      group.tracks.push(row);
    }
    return Array.from(byKey.values());
  });

  // Hundreds of tracks: mount only the rows near the view. Table rows and cards differ in height.
  const tableWindow = new WindowedList(41);
  const cardWindow = new WindowedList(79);
  let win = $derived(wideLayout ? tableWindow : cardWindow);
  /// An open editor is a row of its own in the table and part of its card on narrow screens.
  let keyedGroups = $derived(groups.map((group) => ({
    key: group.key,
    rows: group.tracks.flatMap((row) => {
      const line = { key: row.path, row, editor: false };
      return wideLayout && openKind(row.path) ? [line, { key: `${row.path}\teditor`, row, editor: true }] : [line];
    }),
  })));
  let keys = $derived(groupedKeys(keyedGroups));
  let shown = $derived(win.range(keys));
  let parts = $derived(groupSlices(keyedGroups, shown));
  /// Kept here because a folder's header leaves the DOM when it scrolls away.
  const openFolders = new SvelteMap<string, boolean>();

  function cellMark(manual: boolean, low: boolean): string {
    if (manual) return "*";
    if (low) return "!";
    return "";
  }

  function toggleChip(path: string, kind: "intro" | "outro") {
    const key = `${path}\t${kind}`;
    if (openChipKey === key) {
      openChipKey = null;
      return;
    }
    const row = store.libraryList.find((r) => r.path === path);
    if (!row || !row.analyzed) return;
    openChipKey = key;
  }

  function openKind(path: string): "intro" | "outro" | null {
    if (!openChipKey || !openChipKey.startsWith(`${path}\t`)) return null;
    const kind = openChipKey.slice(path.length + 1);
    return kind === "intro" || kind === "outro" ? kind : null;
  }

  /// The track's row or card, scrolled back into the window if it had left it.
  async function mountedTrack(path: string): Promise<HTMLElement | null> {
    await tick();
    win.reveal(keys, path);
    await tick();
    return document.querySelector<HTMLElement>(`.wrap [data-track-path="${CSS.escape(path)}"]`);
  }

  async function closeEditor() {
    if (!openChipKey) return;
    const split = openChipKey.lastIndexOf("\t");
    const path = openChipKey.slice(0, split);
    const kind = openChipKey.slice(split + 1);
    openChipKey = null;
    const opener = (await mountedTrack(path))
      ?.querySelector<HTMLButtonElement>(`button[data-bars="${kind}"], button[aria-pressed]`);
    opener?.focus();
    opener?.scrollIntoView({ block: "nearest" });
  }

  function toggleCard(path: string) {
    if (openKind(path)) closeEditor();
    else openChipKey = `${path}\tintro`;
  }

  /// Opens the editor a track's context menu asked for, then brings it into
  /// view and moves focus into it, so Escape and Close return to that
  /// track's row.
  $effect(() => {
    const path = ui.barsEditPath;
    if (!path) return;
    ui.barsEditPath = null;
    const row = chipRow(path);
    if (!row || !row.analyzed) return;
    openChipKey = `${path}	${row.intro_bars !== null ? "intro" : "outro"}`;
    void mountedTrack(path).then((target) => {
      if (!target) return;
      const editor = target.nextElementSibling?.classList.contains("chip-row")
        ? target.nextElementSibling
        : target.querySelector(".card-editor");
      editor?.scrollIntoView({ block: "nearest" });
      target.scrollIntoView({ block: "nearest" });
      const chip = editor?.querySelector<HTMLButtonElement>("button.chip.current")
        ?? editor?.querySelector<HTMLButtonElement>("button.chip");
      chip?.focus({ preventScroll: true });
    });
  });

  function chipRow(path: string): TrackRow | null {
    return store.libraryList.find((r) => r.path === path) ?? null;
  }

  function labelText(row: TrackRow): string {
    if (row.label === true) return t.funkot;
    if (row.label === false) return t.notFunkot;
    return t.noLabel;
  }

  async function onChipPick(path: string, kind: "intro" | "outro", value: number) {
    const row = chipRow(path);
    if (!row) return;
    const prevIntro = row.intro_bars;
    const prevOutro = row.outro_structure_bars;
    const prevManual =
      kind === "intro" ? row.intro_manual : row.outro_manual;
    const updated = await store.doSetBars(
      path,
      kind === "intro" ? value : null,
      kind === "outro" ? value : null,
    );
    if (!updated) return;
    toast.show(t.changed, async () => {
      const restored = await store.doSetBars(
        path,
        kind === "intro" ? prevIntro : null,
        kind === "outro" ? prevOutro : null,
        prevManual,
      );
      return restored !== null;
    });
  }

  async function onToggleLabel(row: TrackRow) {
    if (busy) return;
    busy = true;
    const prevLabel = row.label;
    const next = !(row.label ?? row.is_funkot);
    try {
      const updated = await store.doSetLabel(row.path, next);
      if (!updated) return;
      toast.show(next ? t.labeledFunkot : t.labeledNotFunkot, async () => {
        const restored = await store.doSetLabel(row.path, prevLabel);
        return restored !== null;
      });
    } finally {
      busy = false;
    }
  }

  async function onFolderLabel(
    absDir: string,
    verdict: boolean,
    tracks: TrackRow[],
    rootOnly: boolean,
  ) {
    if (busy || (!rootOnly && !absDir)) return;
    busy = true;
    try {
      let n: number | null;
      let undo: () => Promise<boolean>;
      if (rootOnly) {
        const prev = tracks.map((t) => ({ path: t.path, label: t.label }));
        const results = await Promise.all(
          tracks.map((t) => store.doSetLabel(t.path, verdict)),
        );
        n = results.every((r) => r !== null) ? tracks.length : null;
        undo = async () => {
          for (const p of prev) {
            const ok = await store.doSetLabel(p.path, p.label);
            if (!ok) return false;
          }
          return true;
        };
      } else {
        n = await store.doSetFolderLabel(absDir, verdict);
        undo = () => store.doUndoLastFolderLabel();
      }
      if (n === null) return;
      toast.show(t.bulkLabeled(n, verdict), undo, BULK_DISMISS_MS);
    } finally {
      busy = false;
    }
  }

  async function onAdd(path: string) {
    if (busy) return;
    const destination = store.destinationLabel;
    busy = true;
    try {
      const result = await store.doEnqueue(path);
      if (result) toast.notify(t.playlistAddResult(enqueueManyMessage(t, result), destination));
      else toast.notify(t.playlistError(store.lastError ?? "busy"));
    } finally {
      busy = false;
    }
  }

  function isNonFunkot(row: TrackRow): boolean {
    return row.analyzed && !row.is_funkot;
  }

  function addDisabled(row: TrackRow): boolean {
    return busy || !store.canAddToSource || (isNonFunkot(row) && !store.allowNonFunkot);
  }
</script>

<svelte:window onkeydown={(event) => {
  if (event.key === "Escape" && openChipKey) {
    event.preventDefault();
    closeEditor();
  }
}} />

<div class="wrap">
  <p class="destination">{t.playlistDestination(store.destinationLabel || t.playlistNormal)} · {t.editImmediate}</p>
  {#if wideLayout}
  <table class="table" aria-rowcount={keys.length + 1}>
    <thead>
      <tr aria-rowindex={1}>
        <th>track</th>
        <th class="col-label">{t.colLabel}</th>
        <th class="col-bars">intro</th>
        <th class="col-bars">outro</th>
        <th class="col-mix">mix</th>
        <th class="col-act"></th>
      </tr>
    </thead>
    <tbody {@attach win.list}>
      {#if shown.before > 0}
        <tr class="spacer" aria-hidden="true"><td colspan="6" style:height="{shown.before}px"></td></tr>
      {/if}
      {#each parts as part (groups[part.group].key)}
        {@const group = groups[part.group]}
        {#if part.header}
          <tr class="folder-row" {@attach win.row(groupHeaderKey(group.key))} aria-rowindex={part.start + 2}>
            <td class="folder-name" colspan="1">{group.title}</td>
            <td class="folder-acts" colspan="5">
              <button
                type="button"
                class="quiet folder-btn"
                disabled={busy || (group.key !== "" && !group.absDir)}
                onclick={() =>
                  onFolderLabel(group.absDir, true, group.tracks, group.key === "")}
              >{t.funkot}</button>
              <button
                type="button"
                class="quiet folder-btn"
                disabled={busy || (group.key !== "" && !group.absDir)}
                onclick={() =>
                  onFolderLabel(group.absDir, false, group.tracks, group.key === "")}
              >{t.notFunkot}</button>
            </td>
          </tr>
        {/if}
        {#each keyedGroups[part.group].rows.slice(part.first, part.last) as { key, row, editor }, offset (key)}
          {@const rowIndex = part.start + part.first + offset + 3}
          {#if !editor}
            <tr
              {@attach win.row(key)}
              aria-rowindex={rowIndex}
              data-track-path={row.path}
              class:non-funkot={isNonFunkot(row)}
              class:current={row.path === labelingPath}
            >
              <td class="name" title={row.path}>
                {#if row.played_at_ms != null}
                  <span class="played">✓</span>
                {/if}
                <strong>{row.title}</strong>
                <span class="metadata">
                  {#if row.artist}<span class="artist">{row.artist}</span><span aria-hidden="true">·</span>{/if}
                  <span class="path">{store.relName(row.path)}</span>
                </span>
              </td>
              <td class="label-cell">
                <button
                  type="button"
                  class="quiet label-btn"
                  disabled={busy}
                  onclick={() => onToggleLabel(row)}
                >{labelText(row)}</button>
              </td>
              <td>
                {#if row.intro_bars === null}
                  -
                {:else}
                  <button
                    type="button"
                    class="quiet bars"
                    class:low={row.intro_low_confidence && !row.intro_manual}
                    data-bars="intro"
                    onclick={() => toggleChip(row.path, "intro")}
                  >{row.intro_bars}{cellMark(row.intro_manual, row.intro_low_confidence)}</button>
                {/if}
              </td>
              <td>
                {#if row.outro_structure_bars === null}
                  -
                {:else}
                  <button
                    type="button"
                    class="quiet bars"
                    class:low={row.outro_low_confidence && !row.outro_manual}
                    data-bars="outro"
                    onclick={() => toggleChip(row.path, "outro")}
                  >{row.outro_structure_bars}{cellMark(row.outro_manual, row.outro_low_confidence)}</button>
                {/if}
              </td>
              <td class="mix">{row.outro_bars ?? ""}</td>
              <td class="act">
                <button
                  type="button"
                  class="icon-button add"
                  disabled={addDisabled(row)}
                  onclick={() => onAdd(row.path)}
                  aria-label={t.playlistAddLabel(row.title, store.destinationLabel || t.playlistNormal)}
                  title={t.playlistAddLabel(row.title, store.destinationLabel || t.playlistNormal)}
                >+</button>
              </td>
            </tr>
          {:else}
            {@const kind = openKind(row.path)}
            {@const live = chipRow(row.path)}
            {#if kind && live}
              <tr class="chip-row" {@attach win.row(key)} aria-rowindex={rowIndex}>
                <td colspan="6">
                  <ChipEditor
                    {kind}
                    current={kind === "intro" ? live.intro_bars : live.outro_structure_bars}
                    manual={kind === "intro" ? live.intro_manual : live.outro_manual}
                    onPick={(v) => onChipPick(row.path, kind, v)}
                  />
                </td>
              </tr>
            {/if}
          {/if}
        {/each}
      {/each}
      {#if shown.after > 0}
        <tr class="spacer" aria-hidden="true"><td colspan="6" style:height="{shown.after}px"></td></tr>
      {/if}
    </tbody>
  </table>
  {:else}
  <div class="cards" {@attach win.list}>
    <div style:height="{shown.before}px"></div>
    {#each parts as part (groups[part.group].key)}
      {@const group = groups[part.group]}
      <section>
        {#if part.header}
          <div class="group-head" class:first={part.group === 0} {@attach win.row(groupHeaderKey(group.key))}>
            <details aria-label={t.folderActions} bind:open={() => openFolders.get(group.key) ?? false, (open) => openFolders.set(group.key, open)}>
              <summary>{group.title} · {t.folderActions}</summary>
              <div class="folder-actions">
                <button type="button" class="quiet" disabled={busy || (group.key !== "" && !group.absDir)} onclick={() => onFolderLabel(group.absDir, true, group.tracks, group.key === "")}>{t.funkot}</button>
                <button type="button" class="quiet" disabled={busy || (group.key !== "" && !group.absDir)} onclick={() => onFolderLabel(group.absDir, false, group.tracks, group.key === "")}>{t.notFunkot}</button>
              </div>
            </details>
          </div>
        {/if}
        {#each keyedGroups[part.group].rows.slice(part.first, part.last) as { key, row }, offset (key)}
          <article {@attach win.row(key)} aria-setsize={group.tracks.length} aria-posinset={part.first + offset + 1} class:last={part.first + offset === group.tracks.length - 1} data-track-path={row.path} class:non-funkot={isNonFunkot(row)} class:current={row.path === labelingPath} class="card">
            <div class="track-copy" title={row.path}>
              <strong>{row.title}</strong>
              <span class="metadata">
                {#if row.artist}<span class="artist">{row.artist}</span><span aria-hidden="true">·</span>{/if}
                <span class="path">{store.relName(row.path)}</span>
              </span>
            </div>
            <div class="card-status">
              <span class="card-values"><span>{labelText(row)}</span>
              <span class:low={row.intro_low_confidence && !row.intro_manual}>{t.intro} {row.intro_bars ?? "-"}{cellMark(row.intro_manual, row.intro_low_confidence)}</span>
              <span class:low={row.outro_low_confidence && !row.outro_manual}>{t.outro} {row.outro_structure_bars ?? "-"}{cellMark(row.outro_manual, row.outro_low_confidence)}</span>
              <span>mix {row.outro_bars ?? "-"}</span></span>
              <button type="button" class="quiet" aria-pressed={openKind(row.path) !== null} onclick={() => toggleCard(row.path)}>{t.editTrack}</button>
              <button type="button" class="icon-button" disabled={addDisabled(row)} onclick={() => onAdd(row.path)} aria-label={t.playlistAddLabel(row.title, store.destinationLabel || t.playlistNormal)} title={t.playlistAddLabel(row.title, store.destinationLabel || t.playlistNormal)}>+</button>
            </div>
            {#if openKind(row.path)}
              {@const live = chipRow(row.path)}
              {#if live}
                <div class="card-editor" tabindex="-1" aria-label={t.editTrack}>
                  <button type="button" class="quiet" disabled={busy} onclick={() => onToggleLabel(live)}>{labelText(live)}</button>
                  {#if live.intro_bars !== null}<ChipEditor kind="intro" current={live.intro_bars} manual={live.intro_manual} onPick={(v) => onChipPick(row.path, "intro", v)} />{/if}
                  {#if live.outro_structure_bars !== null}<ChipEditor kind="outro" current={live.outro_structure_bars} manual={live.outro_manual} onPick={(v) => onChipPick(row.path, "outro", v)} />{/if}
                  <div class="edit-footer"><button type="button" class="quiet" onclick={closeEditor}>{t.close}</button></div>
                </div>
              {/if}
            {/if}
          </article>
        {/each}
      </section>
    {/each}
    <div style:height="{shown.after}px"></div>
  </div>
  {/if}
</div>

<style>
  .wrap {
    margin-top: var(--space-sm);
    /* Only the pane scrolls vertically: `auto` on both axes would make this the list's scroller. */
    overflow: auto hidden;
  }
  .destination { margin: 0 0 var(--space-xs); line-height: 1.25; color: var(--color-text-dim); font-size: var(--font-size-sm); overflow-wrap: anywhere; }

  /* Fixed columns: sized from content, they would move as rows mount and unmount. */
  .table {
    table-layout: fixed;
    width: 100%;
    min-width: 38rem;
    border-collapse: collapse;
    font-size: var(--font-size-sm);
  }

  th,
  td {
    text-align: left;
    padding: 2px var(--space-sm);
    line-height: 1.25;
    border-bottom: 1px solid var(--color-border);
    vertical-align: middle;
  }

  th {
    color: var(--color-text-dim);
    font-weight: 600;
  }

  .col-label { width: 8.5rem; }
  .col-bars { width: 5rem; }
  .col-mix { width: 3rem; }
  .col-act { width: 4rem; }
  .col-label, .col-bars, .col-mix, .col-act { box-sizing: border-box; }

  .spacer td {
    padding: 0;
    border: 0;
  }

  tr.non-funkot {
    opacity: 0.45;
    color: var(--color-text-dim);
  }

  tr.current {
    background: var(--color-queue-reserved-bg);
  }

  .folder-row td {
    background: var(--color-tab-bg);
    border-bottom: 1px solid var(--color-border);
    padding-top: var(--space-sm);
    padding-bottom: var(--space-sm);
  }

  .folder-name {
    font-weight: 600;
    color: var(--color-text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .folder-acts {
    white-space: nowrap;
  }

  .folder-btn + .folder-btn {
    margin-left: var(--space-xs);
  }

  .name {
    overflow-wrap: anywhere;
  }

  .name strong, .track-copy strong { display: block; color: var(--color-text); font-size: var(--font-size-md); font-weight: 600; }
  .metadata { display: flex; flex-wrap: wrap; gap: 0 var(--space-xs); color: var(--color-text-dim); font-size: var(--font-size-sm); }
  .artist, .path { min-width: 0; overflow-wrap: anywhere; }

  .played {
    color: var(--color-text-dim);
    margin-right: 0.25em;
  }

  .label-cell {
    white-space: nowrap;
  }

  .mix {
    color: var(--color-text-dimmer);
  }

  .bars.low {
    color: var(--color-flagged-warn);
  }

  .chip-row td {
    padding: var(--space-xs) var(--space-sm) var(--space-md);
  }

  .cards { display: none; }

  @media (max-width: 47.99rem) {
    .table { display: none; }
    .wrap { overflow: visible; }
    .cards { display: block; }
    /* The gap and the frame belong to the measured boxes, so a folder is as tall as its header and cards. */
    .group-head:not(.first) { padding-top: var(--space-sm); }
    details, .card { border: solid var(--color-border); border-width: 1px 1px 0; }
    .card.last { border-bottom-width: 1px; }
    summary { cursor: pointer; padding: var(--space-sm) var(--space-md); font-weight: 600; }
    .folder-actions { display: flex; flex-wrap: wrap; gap: var(--space-sm); padding: var(--space-sm) var(--space-md); }
    .card { display: grid; grid-template-columns: minmax(0, 1fr) auto auto; column-gap: var(--space-sm); align-items: center; padding: 2px var(--space-sm); line-height: 1.25; }
    .card-status { display: contents; }
    .card-status > button { grid-row: 1 / span 2; }
    .card-status > button:first-of-type { grid-column: 2; }
    .card-status > button:last-of-type { grid-column: 3; }
    .card-values { grid-column: 1; grid-row: 2; display: flex; flex-wrap: wrap; gap: 0 var(--space-sm); min-width: 0; font-size: var(--font-size-sm); color: var(--color-text-dim); }
    .track-copy { grid-column: 1; grid-row: 1; min-width: 0; overflow-wrap: anywhere; }
    .card-editor { grid-column: 1 / -1; }
    .card.current { background: var(--color-queue-reserved-bg); }
    .card-editor { padding: 0 var(--space-md) var(--space-md); }
  }
</style>

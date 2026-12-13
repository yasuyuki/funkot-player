<script lang="ts">
  import { untrack } from "svelte";
  import { store } from "../lib/state.svelte";
  import { toast } from "../lib/toast.svelte";
  import { i18n } from "../lib/i18n.svelte";
  import { clampMenuPosition, shownVerdict, type MenuPoint } from "../lib/track-menu";
  import { tagTargets } from "../lib/tag-edit";
  import { tagEditorSession } from "../lib/tag-editor.svelte";
  import { ui } from "../lib/ui.svelte";
  import { enqueueManyMessage } from "../lib/messages";

  let {
    path = null,
    title: explicitTitle,
    at,
    onclose,
    onClearPlayCount,
    onRemoveFromPlayLog,
  }: {
    path?: string | null;
    title?: string;
    at: MenuPoint;
    onclose: () => void;
    onClearPlayCount?: () => Promise<void> | void;
    onRemoveFromPlayLog?: () => Promise<void> | void;
  } = $props();

  let t = $derived(i18n.t);
  let row = $derived(path ? store.trackForPath(path) : null);
  let tagReady = $derived(!!row?.content_hash && !!store.trackTags?.ready && store.trackTags.tracks[row.path]?.content_hash === row.content_hash);
  let current = $derived(shownVerdict(row));
  let barsReady = $derived(!!row?.analyzed && (row.intro_bars !== null || row.outro_structure_bars !== null));
  let title = $derived(explicitTitle ?? (path ? store.titleForPath(path) : ""));
  let favorite = $derived(store.isFavorite(row?.content_hash ?? null));
  let favoriteReady = $derived(!!row?.content_hash && store.canFavoriteMutate && !store.isFavoriteBusy(row.path, row.content_hash));
  let addReady = $derived(!!row && store.canAddToSource && !(row.analyzed && !row.is_funkot && !store.allowNonFunkot));
  let busy = $state(false);
  let menuEl = $state<HTMLDivElement | null>(null);
  let pos = $state<{ left: number; top: number } | null>(null);
  const sourceElement = untrack(() => document.elementFromPoint(at.x, at.y)?.closest<HTMLElement>("li")
    ?? (document.activeElement instanceof HTMLElement ? document.activeElement : null));
  function editTags() {
    if (!row || !store.trackTags) { toast.notify(t.tagError("identity_unavailable")); return; }
    const targets = tagTargets([row], store.trackTags);
    if (targets.length !== 1) { toast.notify(t.tagError("identity_unavailable")); return; }
    const target = targets[0]!;
    const opener = sourceElement;
    if (opener) opener.tabIndex = -1;
    tagEditorSession.open({ targets, revision: store.trackTags.revision, title, initialStates: [store.trackTags.tracks[target.path]!], opener });
    onclose();
  }

  function editBars() {
    if (!row || !barsReady) return;
    ui.openBarsEditor(row.path);
    onclose();
  }

  $effect(() => {
    const el = menuEl;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    // The menu is fixed at the measured position, so read the safe-area
    // insets as the same element resolves them.
    const style = getComputedStyle(el);
    const inset = (name: string) => parseFloat(style.getPropertyValue(name)) || 0;
    pos = clampMenuPosition(
      at,
      { width: rect.width, height: rect.height },
      { width: window.innerWidth, height: window.innerHeight },
      { top: inset("--safe-top"), right: inset("--safe-right"), bottom: inset("--safe-bottom"), left: inset("--safe-left") },
    );
  });

  // Closed by a press *outside* it, not by a click: on Android the finger
  // that opened the menu is still down, and the click its release produces
  // would shut the menu in the same moment it appeared. Every real outside
  // interaction starts with a pointerdown, so nothing is lost.
  $effect(() => {
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target;
      if (menuEl && target instanceof Node && menuEl.contains(target)) return;
      onclose();
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") onclose();
    };
    const onScroll = () => onclose();
    document.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("keydown", onKey);
    window.addEventListener("scroll", onScroll, { passive: true });
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("scroll", onScroll);
    };
  });

  async function pick(verdict: boolean) {
    if (busy || !path) return;
    busy = true;
    const previous = row?.label ?? null;
    try {
      const updated = await store.doSetLabel(path, verdict);
      if (!updated) return;
      toast.show(verdict ? t.labeledFunkot : t.labeledNotFunkot, async () => {
        const restored = await store.doSetLabel(path, previous);
        return restored !== null;
      });
    } finally {
      busy = false;
      onclose();
    }
  }

  async function addToDestination() {
    if (busy || !row || !addReady) return;
    busy = true;
    const destination = store.destinationLabel;
    try {
      const result = await store.doEnqueue(row.path);
      toast.notify(result ? t.playlistAddResult(enqueueManyMessage(t, result), destination) : t.playlistError(store.lastError ?? "busy"));
    } finally {
      busy = false;
      onclose();
    }
  }

  async function toggleFavorite() {
    if (busy || !row || !favoriteReady) return;
    busy = true;
    try {
      const result = await store.doSetFavorite(row.path, !favorite, row.content_hash);
      if (!result) toast.notify(t.playlistError(store.lastError ?? "busy"));
    } finally {
      busy = false;
      onclose();
    }
  }

  async function handleClearPlayCount() {
    if (busy || !onClearPlayCount) return;
    busy = true;
    try {
      await onClearPlayCount();
    } finally {
      busy = false;
      onclose();
    }
  }

  async function handleRemoveFromPlayLog() {
    if (busy || !onRemoveFromPlayLog) return;
    busy = true;
    try {
      await onRemoveFromPlayLog();
    } finally {
      busy = false;
      onclose();
    }
  }
</script>

<div
  class="menu"
  role="menu"
  aria-label={t.labelMenuLabel}
  bind:this={menuEl}
  style:left={`${pos?.left ?? at.x}px`}
  style:top={`${pos?.top ?? at.y}px`}
  style:visibility={pos === null ? "hidden" : "visible"}
>
  <p class="for">{title}</p>
  {#if path}
    <button type="button" role="menuitem" disabled={busy || !addReady} onclick={addToDestination}>{t.addToDestination(store.destinationLabel)}</button>
    <button type="button" role="menuitem" disabled={busy || !tagReady} title={!tagReady ? t.tagIdentityUnavailable : undefined} onclick={editTags}>{t.tagEdit}</button>
    {#if !tagReady}<p class="for">{t.tagIdentityUnavailable}</p>{/if}
    <button type="button" role="menuitem" disabled={busy || !barsReady} title={!barsReady ? t.unanalyzed : undefined} onclick={editBars}>{t.editBars}</button>
    <button
      type="button"
      role="menuitemcheckbox"
      aria-checked={favorite}
      disabled={busy || !favoriteReady}
      onclick={toggleFavorite}
    >
      <span class="tick" aria-hidden="true">{favorite ? "✓" : ""}</span>
      {t.favoritesTitle}
    </button>
    <button
      type="button"
      role="menuitemradio"
      aria-checked={current === true}
      disabled={busy}
      onclick={() => pick(true)}
    >
      <span class="tick" aria-hidden="true">{current === true ? "✓" : ""}</span>
      {t.funkot}
    </button>
    <button
      type="button"
      role="menuitemradio"
      aria-checked={current === false}
      disabled={busy}
      onclick={() => pick(false)}
    >
      <span class="tick" aria-hidden="true">{current === false ? "✓" : ""}</span>
      {t.notFunkot}
    </button>
  {/if}
  {#if onClearPlayCount}
    {#if path}
      <div class="divider" role="separator"></div>
    {/if}
    <button
      type="button"
      role="menuitem"
      disabled={busy}
      onclick={handleClearPlayCount}
    >
      {t.clearTrackPlayCountItem}
    </button>
  {/if}
  {#if onRemoveFromPlayLog}
    {#if path}
      <div class="divider" role="separator"></div>
    {/if}
    <button
      type="button"
      role="menuitem"
      disabled={busy}
      onclick={handleRemoveFromPlayLog}
    >
      {t.removeTrackFromPlayLogItem}
    </button>
  {/if}
</div>

<style>
  .menu {
    position: fixed;
    z-index: 20;
    min-width: 10rem;
    max-width: 16rem;
    max-height: var(--overlay-max-height);
    overflow-y: auto;
    padding: var(--space-xs);
    background: var(--color-menu-bg);
    border: 1.5px solid var(--color-menu-border);
    border-radius: var(--radius-field);
    box-shadow: 4px 4px 0 var(--color-ink-pink);
  }

  .for {
    margin: 0;
    padding: var(--space-xs) var(--space-md);
    font-size: var(--font-size-sm);
    color: var(--color-text-dim);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .menu button {
    display: flex;
    align-items: center;
    gap: var(--space-sm);
    width: 100%;

    text-align: left;
  }

  .menu button:active {
    background: var(--color-transport-secondary-bg);
  }

  .tick {
    flex: 0 0 auto;
    width: 1rem;
    color: var(--color-ink-pink-text);
  }

  .divider {
    height: 1px;
    margin: var(--space-xs) 0;
    background: var(--color-menu-border);
  }
</style>

<script lang="ts">
  import { ui, isTransitionView, TAB_VIEWS, type View } from "./lib/ui.svelte";
  import { i18n } from "./lib/i18n.svelte";
  import { store } from "./lib/state.svelte";
  import UiBoundary from "./components/UiBoundary.svelte";
  import NewArrivalsBanner from "./components/NewArrivalsBanner.svelte";
  import PlaybackRecovery from "./components/PlaybackRecovery.svelte";
  import OverflowMenu from "./components/OverflowMenu.svelte";
  import PlaybackBar from "./components/PlaybackBar.svelte";
  import Toast from "./components/Toast.svelte";
  import LogView from "./components/LogView.svelte";
  import Queue from "./components/Queue.svelte";
  import Library from "./components/Library.svelte";
  import Licenses from "./components/Licenses.svelte";
  import History from "./components/History.svelte";
  import FlaggedList from "./components/edit/FlaggedList.svelte";
  import FlaggedDetail from "./components/edit/FlaggedDetail.svelte";
  import AllTracks from "./components/edit/AllTracks.svelte";
  import TrackPanel from "./components/TrackPanel.svelte";
  import Dock from "./components/Dock.svelte";
  import Playlists from "./components/Playlists.svelte";
  import { tagEditorSession } from "./lib/tag-editor.svelte";
  import { clampPanel, libraryView, panelBounds, PANEL_DEFAULT } from "./lib/library-view.svelte";

  let t = $derived(i18n.t);

  let panelOpen = $derived(!!tagEditorSession.current || !!libraryView.detailPath);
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
  let panesWidth = $state(0);
  let headerHeight = $state(0);
  let panelWidth = $derived(clampPanel(libraryView.panelWidth, panesWidth));
  let bounds = $derived(panelBounds(panesWidth));
  let drag: { x: number; width: number } | null = null;
  function setPanel(width: number) { libraryView.panelWidth = clampPanel(width, panesWidth); }
  function splitKey(e: KeyboardEvent) {
    const step = e.shiftKey ? 64 : 16;
    if (e.key === "ArrowLeft") setPanel(panelWidth + step);
    else if (e.key === "ArrowRight") setPanel(panelWidth - step);
    else if (e.key === "Home") setPanel(bounds.min);
    else if (e.key === "End") setPanel(bounds.max);
    else if (e.key === "Enter") setPanel(PANEL_DEFAULT);
    else return;
    e.preventDefault();
    e.stopPropagation();
  }
  function splitDown(e: PointerEvent) {
    drag = { x: e.clientX, width: panelWidth };
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }
  function splitMove(e: PointerEvent) { if (drag) setPanel(drag.width + drag.x - e.clientX); }

  const tabLabel = (view: View) => (view === "library" ? t.libraryHeading : view === "queue" ? t.queueHeading : t.playlistsHeading);
  function androidBack(event: Event) {
    const visible = (selector: string) => Array.from(document.querySelectorAll<HTMLElement>(selector))
      .find(element => element.getClientRects().length);
    const dialog = document.querySelector("dialog[open]");
    if (dialog) {
      dialog.dispatchEvent(new Event("cancel", { cancelable: true }));
    } else if (ui.menuOpen) {
      ui.menuOpen = false;
    } else if (ui.logOpen) {
      ui.logOpen = false;
    } else if (visible('[role="menu"], .playlist-menu, .picker, .card-editor, .chip-row')) {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", cancelable: true }));
    } else {
      const close = visible("[data-back]") ?? visible(".track-panel .back") ?? visible(".library .select[aria-pressed=true]");
      if (close) close.click();
      else if ((ui.view === "playlists" || ui.view === "queue") && store.browsedPlaylist) store.closeBrowsedPlaylist();
      else if (!ui.back()) return;
    }
    event.preventDefault();
  }

  $effect(() => {
    window.addEventListener("funkot-back", androidBack);
    return () => window.removeEventListener("funkot-back", androidBack);
  });

  function openTab(view: View) {
    // The queue tab is the playing order; a playlist opened for editing belongs to the playlists tab.
    if (view === "queue") store.closeBrowsedPlaylist();
    ui.open(view);
  }

  $effect(() => {
    document.documentElement.lang = i18n.locale;
  });

  $effect(() => {
    if (ui.view === "flags") {
      void store.loadFlaggedTracks();
    }
  });

  $effect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.repeat) return;
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      const t = e.target;
      if (
        t instanceof HTMLInputElement ||
        t instanceof HTMLTextAreaElement ||
        t instanceof HTMLSelectElement ||
        (t instanceof HTMLElement && t.isContentEditable)
      ) {
        return;
      }
      const key = e.key;
      if (key === "f" || key === "F") {
        e.preventDefault();
        void store.doLabelAndSkip(true);
      } else if (key === "j" || key === "J") {
        e.preventDefault();
        void store.doLabelAndSkip(false);
      } else if (key === " " && store.labelingMode) {
        e.preventDefault();
        void store.doLabelAndSkip(null);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });
</script>

<header class="top" bind:clientHeight={headerHeight} style:--header-height={`${headerHeight}px`}>
  <h1 class="sr-only">Funkot</h1>
  <div class="mark" aria-hidden="true"><span>F</span><span>k</span></div>
  <div class="tabs" role="tablist" aria-label={t.viewTabsLabel}>
    {#each TAB_VIEWS as view (view)}
      <button type="button" class="tab" role="tab" aria-selected={ui.view === view} onclick={() => openTab(view)}>{tabLabel(view)}</button>
    {/each}
  </div>
  <UiBoundary>
    <OverflowMenu />
  </UiBoundary>
</header>

<div class="main" class:android={/Android/i.test(navigator.userAgent)} class:fill={ui.view === "library"}>
  <UiBoundary>
    <LogView />
  </UiBoundary>
  {#if !isTransitionView(ui.view)}
    <UiBoundary>
      <PlaybackRecovery />
    </UiBoundary>
    <UiBoundary>
      <NewArrivalsBanner />
    </UiBoundary>
  {/if}
  <!-- The library stays mounted while another screen shows, so its scroll position and search survive. -->
  <div class="panes" hidden={ui.view !== "library"} class:with-panel={panelOpen} bind:clientWidth={panesWidth} style:--panel-w={`${panelWidth}px`}>
      <div class="pane library">
        <UiBoundary>
          <Library />
        </UiBoundary>
      </div>
      {#if panelOpen}
        <!-- A focusable separator is a widget (ARIA window splitter); Svelte does not know that. -->
        <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
        <div class="split" role="separator" aria-orientation="vertical" tabindex="0" aria-label={t.panelResize}
          aria-valuenow={panelWidth} aria-valuemin={bounds.min} aria-valuemax={bounds.max}
          onkeydown={splitKey} onpointerdown={splitDown} onpointermove={splitMove}
          onpointerup={() => (drag = null)} onpointercancel={() => (drag = null)} ondblclick={() => setPanel(PANEL_DEFAULT)}></div>
        <div class="pane panel">
          <UiBoundary>
            <TrackPanel />
          </UiBoundary>
        </div>
      {:else if wideLayout}
        <div class="pane dock">
          <UiBoundary>
            <Dock />
          </UiBoundary>
        </div>
      {/if}
  </div>
  {#if ui.view === "queue"}
    <UiBoundary>
      <Queue />
    </UiBoundary>
  {:else if ui.view === "playlists"}
    <UiBoundary>
      <Playlists />
    </UiBoundary>
  {:else if ui.view === "history"}
    <button type="button" class="quiet back" onclick={() => ui.open("library")}>← {t.backToLibrary}</button>
    <UiBoundary>
      <History />
    </UiBoundary>
  {:else if ui.view === "licenses"}
    <div class="screen-head">
      <button type="button" class="quiet back" onclick={() => ui.open("library")}>← {t.backToLibrary}</button>
      <h2 class="screen-title">{t.menuLicenses}</h2>
    </div>
    <UiBoundary>
      <Licenses />
    </UiBoundary>
  {:else if isTransitionView(ui.view)}
    <div class="screen-head">
      <button type="button" class="quiet back" onclick={() => ui.open("library")}>← {t.backToLibrary}</button>
      <h2 class="screen-title">{t.menuTransitions}</h2>
      <div class="subtabs" role="tablist" aria-label={t.transitionTabsLabel}>
        <button type="button" class="tab" role="tab" aria-selected={ui.view === "flags"} onclick={() => ui.open("flags")}>{t.tabFlags}</button>
        <button type="button" class="tab" role="tab" aria-selected={ui.view === "all"} onclick={() => ui.open("all")}>{t.tabAllTracks}</button>
      </div>
    </div>
    {#if ui.view === "flags"}
      {#if ui.flaggedDetailKey}
        <UiBoundary>
          <FlaggedDetail />
        </UiBoundary>
      {:else}
        <UiBoundary>
          <FlaggedList />
        </UiBoundary>
      {/if}
    {:else}
      <UiBoundary>
        <AllTracks />
      </UiBoundary>
    {/if}
  {/if}
</div>

<UiBoundary>
  <Toast />
</UiBoundary>
<p class="sr-only" aria-live="polite">{libraryView.announcement}</p>

<UiBoundary>
  <PlaybackBar />
</UiBoundary>

<style>
  .top {
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--space-lg);
    padding: 0 var(--shell-pad) 0 var(--gutter);
    min-height: var(--control-target);
  }
  .mark { font-family: var(--font-display); font-size: 1.5rem; line-height: 1; letter-spacing: -1px; flex: none; }
  .mark span:first-child { color: var(--color-ink-pink); }
  .mark span:last-child { color: var(--color-ink-blue); margin-left: -4px; }
  .tabs, .subtabs { display: flex; flex-wrap: wrap; gap: var(--space-xs); min-width: 0; }
  .tabs { flex: 1 1 auto; }
  .tab {
    background: transparent;
    border-color: transparent;
    border-radius: 0;
    color: var(--color-text-dim);
    font-weight: 500;
    padding-inline: var(--space-lg);
  }
  .tab[aria-selected="true"] {
    background: transparent;
    color: var(--color-text);
    font-weight: 700;
    box-shadow: inset 0 -3px 0 var(--color-ink-pink);
  }
  .tab:hover:not(:disabled), .tab[aria-selected="true"]:hover:not(:disabled) { background: var(--color-hover-bg); border-color: transparent; }
  .top > :global(:last-child) { margin-left: auto; }

  .main.android { --track-title-size: 1rem; }
  .main {
    --track-title-size: 1.15rem;
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 0 var(--gutter);
  }
  .main.fill { display: flex; flex-direction: column; overflow: hidden; padding-right: 0; }

  @container shell not (min-width: 48rem) {
    .top { gap: var(--space-sm); }
    .tabs { gap: 0; }
    .tab { padding-inline: var(--space-sm); }
  }
  .back { align-self: start; margin-top: var(--space-sm); }
  .screen-head { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-sm) var(--space-lg); padding-block: var(--space-sm); }
  .screen-title { margin: 0; font-family: var(--font-display); font-size: var(--font-size-lg); font-weight: 400; }

  .panes[hidden] { display: none; }
  .panes { flex: 1; min-height: 0; display: grid; grid-template-columns: minmax(0, 1fr); position: relative; }
  .pane { min-width: 0; min-height: 0; overflow-y: auto; overscroll-behavior: contain; }
  .pane.library {
    margin-left: calc(-1 * var(--space-sm));
    padding-left: var(--space-sm);
    padding-right: var(--gutter);
  }
  .pane.dock { display: none; }
  .split { display: none; }

  /* The track panel covers the list on narrow screens, which keeps its place underneath. */
  .panes.with-panel > .pane.panel { position: absolute; inset: 0; display: block; overflow: clip; z-index: 6; background: var(--color-bg); }
  @container shell not (min-width: 48rem) {
    .panes.with-panel > .pane.library { visibility: hidden; }
  }

  @container shell (min-width: 48rem) {
    .panes { grid-template-columns: minmax(0, 1fr) var(--dock-width); }
    .pane.dock { display: block; border-left: 1px solid var(--color-border); background: var(--color-side-bg); }
    .panes.with-panel { grid-template-columns: minmax(0, 1fr) var(--space-sm) var(--panel-w); }
    .panes.with-panel > .pane.panel { position: static; background: var(--color-side-bg); }
    .panes.with-panel > .split {
      display: block; cursor: col-resize; touch-action: none; position: relative;
      min-height: 100%;
    }
    .split::after { content: ""; position: absolute; inset: 0 calc(50% - 1px); background: var(--color-border); }
    .split:hover::after, .split:focus-visible::after { inset: 0 calc(50% - 2px); background: var(--color-text); }
  }
</style>

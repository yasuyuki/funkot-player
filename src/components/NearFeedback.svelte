<script lang="ts">
  // The result of an action, drawn where it was taken (#199 decision 6). Not a live region:
  // libraryView.announcement reads the same sentence once.
  import { i18n } from "../lib/i18n.svelte";
  import { libraryView, type FeedbackPlace } from "../lib/library-view.svelte";
  let { at, path }: { at: FeedbackPlace; path?: string } = $props();
  let t = $derived(i18n.t);
  let fb = $derived(libraryView.feedbackAt(at, path));
  let box = $state<HTMLElement | null>(null);
  // Read the action before dismissing: dismissing clears the feedback this button belongs to.
  function run() { const act = fb?.action; libraryView.dismiss(); act?.run(); }
  // A result is seen where it is drawn, even when that place had scrolled away.
  $effect(() => { if (fb && box) box.scrollIntoView({ block: "nearest" }); });
</script>

{#if fb}
  <p class="near-feedback" bind:this={box} class:error={fb.tone === "error"} data-feedback={at}>
    <span class="message">{fb.message}</span>
    {#if fb.action}<button type="button" class="quiet action" onclick={run}>{fb.action.label}</button>{/if}
    <button type="button" class="quiet icon-button close" aria-label={t.feedbackDismiss} title={t.feedbackDismiss} onclick={() => libraryView.dismiss()}>×</button>
  </p>
{/if}

<style>
  .near-feedback {
    display: flex; flex-wrap: wrap; align-items: center; gap: 0 var(--space-sm);
    margin: var(--space-xs) 0; padding: 0 0 0 var(--space-md);
    border-radius: var(--radius-sm); border-inline-start: 3px solid var(--color-status-playing);
    background: var(--color-panel-bg); font-size: var(--font-size-sm); flex-basis: 100%;
  }
  .near-feedback.error { border-inline-start-color: var(--color-status-failed); }
  .message { flex: 1 1 12em; min-width: 0; padding: var(--space-xs) 0; overflow-wrap: anywhere; }
  .action { width: auto; flex: 0 0 auto; text-decoration: underline; }
  .close { flex: 0 0 auto; margin-inline-start: auto; }
</style>

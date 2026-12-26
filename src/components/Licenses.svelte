<script lang="ts">
  import { SvelteSet } from "svelte/reactivity";
  import { i18n } from "../lib/i18n.svelte";

  let t = $derived(i18n.t);
  // The texts are the largest part of the app's script, so they load with this screen.
  const list = import("../lib/open-source-licenses.json");
  const opened = new SvelteSet<number>();
</script>

{#await list then { packages, texts }}
  <div class="licenses">
    {#each packages as entry, index (index)}
      <details ontoggle={(event) => { if (event.currentTarget.open) opened.add(index); }}>
        <summary>
          <span class="name">{entry.name} {entry.version}</span>
          <span class="license">{entry.license}</span>
        </summary>
        {#if opened.has(index)}
          <p>{t.licenseSource}: {entry.source}</p>
          {#each entry.texts as text (text)}
            <pre>{texts[text]}</pre>
          {/each}
        {/if}
      </details>
    {/each}
  </div>
{/await}

<style>
  details { border-bottom: 1px solid var(--color-border); overflow-wrap: anywhere; }
  summary { display: flex; flex-wrap: wrap; align-items: center; gap: 0 var(--space-md); min-height: var(--control-target); cursor: pointer; }
  summary:hover { background: var(--color-hover-bg); }
  .license, p { color: var(--color-text-dim); font-size: var(--font-size-sm); }
  p, pre { margin: 0 0 var(--space-md); user-select: text; }
  pre { white-space: pre-wrap; font-size: var(--font-size-sm); }
</style>

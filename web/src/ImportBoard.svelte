<script lang="ts">
  import { Banner } from '@tracon/ui/svelte';
  let { label, onImport }: { label: string; onImport: (text: string) => Promise<unknown> } = $props();
  let error = $state('');
  let busy = $state(false);

  async function load(input: HTMLInputElement) {
    const file = input.files?.[0];
    if (!file) return;
    error = '';
    busy = true;
    try { await onImport(await file.text()); }
    catch (reason) { error = reason instanceof Error ? reason.message : 'Could not import the file.'; }
    finally { busy = false; input.value = ''; }
  }
</script>

<section class="card import-board">
  <h2>Import a board into {label}</h2>
  {#if error}<Banner tone="crit" role="alert">{error}</Banner>{/if}
  <label class="field"><span>File</span><input class="input" type="file" accept=".json,application/json" disabled={busy} onchange={(event) => load(event.currentTarget)} /></label>
  <p class="field-hint">The file <code>workboard export --data &lt;dir&gt; --json</code> wrote. It goes into {label} and nowhere else, and only while {label} is empty.</p>
</section>

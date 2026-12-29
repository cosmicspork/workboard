<script lang="ts">
  import { onMount } from 'svelte';
  import { Banner, Empty } from '@tracon/ui/svelte';
  import Board from './Board.svelte';
  import { spaces as loadSpaces, type Space } from './lib/api';
  import { readRoute, viewHash } from './lib/route';

  const LAST = 'workboard.space';
  let spaces = $state<Space[] | null>(null);
  let error = $state('');
  let route = $state(readRoute(location.hash));
  const space = $derived(spaces?.find(item => item.id === route.space));

  function remembered(): string | null {
    try { return localStorage.getItem(LAST); } catch { return null; }
  }
  // An address with no space, or one that isn't there, opens the last one used.
  $effect(() => {
    if (spaces?.length && !space) {
      const next = spaces.find(item => item.id === remembered()) ?? spaces[0];
      location.replace(viewHash(next.id, 'morning'));
    }
    if (space) try { localStorage.setItem(LAST, space.id); } catch { /* it opens on the first space next time */ }
  });
  async function load() {
    error = '';
    try { spaces = await loadSpaces(); }
    catch (reason) { error = reason instanceof Error ? reason.message : 'Could not load Workboard.'; }
  }
  onMount(() => {
    void load();
    const follow = () => (route = readRoute(location.hash));
    window.addEventListener('hashchange', follow);
    return () => window.removeEventListener('hashchange', follow);
  });
</script>

{#if error}<Banner tone="crit" role="alert">{error}{#snippet action()}<button class="lnk" onclick={load}>Try again</button>{/snippet}</Banner>
{:else if space && spaces}{#key space.id}<Board {space} {spaces} {route} onSpace={(id) => (location.hash = viewHash(id, route.view))} />{/key}
{:else if spaces?.length === 0}<Empty>No spaces are set up. Add one to SPACES in the Worker's configuration.</Empty>
{:else}<Empty loading>Loading…</Empty>{/if}

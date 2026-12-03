<script lang="ts">
  import { onMount } from 'svelte';
  import Library from './views/Library.svelte';
  import Inbox from './views/Inbox.svelte';
  import Organize from './views/Organize.svelte';
  import Player from './views/Player.svelte';
  import Settings from './views/Settings.svelte';
  import SyncSpike from './spike/SyncSpike.svelte';
  import { store } from './lib/store.svelte';

  // Hash routes keep working the same under the Tauri custom protocol and a
  // plain web server.
  const route = () => window.location.hash.replace(/^#\/?/, '') || 'library';
  let current = $state(route());
  const clipId = $derived.by(() => {
    const m = /^clip\/(\d+)$/.exec(current);
    return m ? Number(m[1]) : null;
  });

  onMount(() => {
    const onHash = () => (current = route());
    window.addEventListener('hashchange', onHash);
    return () => window.removeEventListener('hashchange', onHash);
  });

  $effect(() => {
    if (current !== 'spike') store.start();
  });
</script>

{#if current === 'spike'}
  <SyncSpike />
{:else if current === 'inbox'}
  <Inbox />
{:else if current === 'organize'}
  <Organize />
{:else if current === 'settings'}
  <Settings />
{:else if clipId !== null}
  {#key clipId}
    <Player id={clipId} />
  {/key}
{:else}
  <Library />
{/if}

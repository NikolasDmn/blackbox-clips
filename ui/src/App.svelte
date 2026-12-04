<script lang="ts">
  import { onMount } from 'svelte';
  import Library from './views/Library.svelte';
  import Inbox from './views/Inbox.svelte';
  import Organize from './views/Organize.svelte';
  import Player from './views/Player.svelte';
  import Settings from './views/Settings.svelte';
  import SyncSpike from './spike/SyncSpike.svelte';
  import { store } from './lib/store.svelte';
  import ImportFiles from './lib/ImportFiles.svelte';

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

  // Drop video files anywhere to import them.
  let dragging = $state(false);
  let depth = 0;
  const hasFiles = (e: DragEvent) => !!e.dataTransfer?.types.includes('Files');
  function dragEnter(e: DragEvent) {
    if (!hasFiles(e) || current === 'spike') return;
    depth++;
    dragging = true;
  }
  function dragLeave(e: DragEvent) {
    if (!hasFiles(e)) return;
    depth = Math.max(0, depth - 1);
    if (depth === 0) dragging = false;
  }
  function dragOver(e: DragEvent) {
    if (!hasFiles(e) || current === 'spike') return;
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy';
  }
  function drop(e: DragEvent) {
    if (!hasFiles(e) || current === 'spike') return;
    e.preventDefault();
    depth = 0;
    dragging = false;
    const files = [...(e.dataTransfer?.files ?? [])];
    if (files.length) store.dropped = files;
  }
</script>

<svelte:window ondragenter={dragEnter} ondragleave={dragLeave} ondragover={dragOver} ondrop={drop} />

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

{#if dragging}
  <div class="dropzone"><span>Drop videos to import them</span></div>
{/if}
{#if store.dropped.length}
  <ImportFiles />
{/if}

<style>
  .dropzone {
    position: fixed;
    inset: 12px;
    z-index: 70;
    pointer-events: none;
    border: 1px dashed var(--accent);
    border-radius: var(--radius);
    background: rgba(14, 15, 17, 0.82);
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 15px;
    color: var(--accent);
  }
</style>

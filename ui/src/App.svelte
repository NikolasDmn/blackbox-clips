<script lang="ts">
  import { onMount } from 'svelte';
  import Library from './views/Library.svelte';
  import Inbox from './views/Inbox.svelte';
  import Organize from './views/Organize.svelte';
  import Player from './views/Player.svelte';
  import Settings from './views/Settings.svelte';
  import Showcase from './views/Showcase.svelte';
  import Trash from './views/Trash.svelte';
  import { store } from './lib/store.svelte';
  import ImportFiles from './lib/ImportFiles.svelte';
  import UpdateNotice from './lib/UpdateNotice.svelte';
  import { applyScale, prefs, SCALES } from './lib/prefs.svelte';

  $effect(() => {
    void prefs.width;
    applyScale(prefs.value.scale);
  });

  // Ctrl and plus or minus change the interface size, like a browser.
  function zoomKeys(e: KeyboardEvent) {
    if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
    const steps: number[] = [...SCALES];
    const i = steps.indexOf(prefs.value.scale);
    if (e.key === '=' || e.key === '+') prefs.set({ scale: steps[Math.min(i + 1, steps.length - 1)] });
    else if (e.key === '-') prefs.set({ scale: steps[Math.max(i - 1, 0)] });
    else if (e.key === '0') prefs.set({ scale: 100 });
    else return;
    e.preventDefault();
  }

  // Hash routes keep working the same under the Tauri custom protocol and a
  // plain web server.
  const route = () => window.location.hash.replace(/^#\/?/, '') || 'library';
  let current = $state(route());
  const clipId = $derived.by(() => {
    const m = /^clip\/(\d+)$/.exec(current);
    return m ? Number(m[1]) : null;
  });

  // Fields save when they lose focus. Closing or hiding the window doesn't
  // blur them, so do it here to save a half-written note.
  function saveFocused() {
    const el = document.activeElement;
    if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) el.blur();
  }

  onMount(() => {
    const onHide = () => document.visibilityState === 'hidden' && saveFocused();
    document.addEventListener('visibilitychange', onHide);
    window.addEventListener('pagehide', saveFocused);
    const onHash = () => (current = route());
    window.addEventListener('hashchange', onHash);
    return () => {
      window.removeEventListener('hashchange', onHash);
      document.removeEventListener('visibilitychange', onHide);
      window.removeEventListener('pagehide', saveFocused);
    };
  });

  $effect(() => {
    if (current !== 'spike') store.start();
  });

  // The desktop app reports file drags itself, with the files' paths.
  type DropHooks = { __blackboxDrag?: (on: boolean) => void; __blackboxDrop?: (paths: string[]) => void };
  onMount(() => {
    const w = window as unknown as DropHooks;
    w.__blackboxDrag = (on) => (dragging = on && current !== 'spike');
    w.__blackboxDrop = (paths) => {
      dragging = false;
      if (current !== 'spike' && paths.length) store.dropped = paths;
    };
    return () => {
      delete w.__blackboxDrag;
      delete w.__blackboxDrop;
    };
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

<svelte:window
  ondragenter={dragEnter}
  ondragleave={dragLeave}
  ondragover={dragOver}
  ondrop={drop}
  onkeydown={zoomKeys}
/>

{#if current === 'spike' && import.meta.env.DEV}
  <!-- The M0 sync spike, only in development builds. -->
  {#await import('./spike/SyncSpike.svelte') then m}
    <m.default />
  {/await}
{:else if current === 'inbox'}
  <Inbox />
{:else if current === 'organize'}
  <Organize />
{:else if current === 'showcase'}
  <Showcase />
{:else if current === 'trash'}
  <Trash />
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
{#if current !== 'spike'}
  <UpdateNotice />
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

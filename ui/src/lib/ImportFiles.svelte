<script lang="ts">
  // Import single video files dropped on the window or picked with
  // "Add files". In a browser each file is sent to the core; the desktop
  // app passes paths, and the core copies those straight from disk. Either
  // way it is imported like an inbox file.

  import { api, importFile, isVideoFile } from './api';
  import { escapeLayer } from './escape';
  import { bytes } from './format';
  import { store } from './store.svelte';

  const GAME_KEY = 'blackbox.dropGame';

  const nameOf = (f: File | string) => (typeof f === 'string' ? (f.split(/[\\/]/).pop() ?? f) : f.name);
  const files = $derived(store.dropped);
  const videos = $derived(files.filter((f) => isVideoFile(nameOf(f))));
  const skipped = $derived(files.length - videos.length);

  function initialGame(): string {
    try {
      const saved = localStorage.getItem(GAME_KEY);
      if (saved) return saved;
    } catch {
      // Storage can be blocked.
    }
    return store.games[0]?.name ?? 'Unsorted';
  }

  let game = $state(initialGame());
  let progress = $state<number[]>([]);
  let errors = $state<(string | null)[]>([]);
  let busy = $state(false);
  let done = $state(false);

  $effect(() => escapeLayer(close));

  function close() {
    if (busy) return;
    store.dropped = [];
  }

  async function run() {
    const g = game.trim();
    if (!g) return;
    try {
      localStorage.setItem(GAME_KEY, g);
    } catch {
      // Not important.
    }
    busy = true;
    progress = videos.map(() => 0);
    errors = videos.map(() => null);
    const paths = videos.filter((f): f is string => typeof f === 'string');
    if (paths.length) {
      try {
        await api.importLocal(paths, g);
        videos.forEach((f, i) => typeof f === 'string' && (progress[i] = 1));
      } catch (e) {
        const msg = e instanceof Error ? e.message : String(e);
        videos.forEach((f, i) => typeof f === 'string' && (errors[i] = msg));
      }
    }
    for (const [i, f] of videos.entries()) {
      if (typeof f === 'string') continue;
      try {
        await importFile(f, g, (p) => (progress[i] = p));
        progress[i] = 1;
      } catch (e) {
        errors[i] = e instanceof Error ? e.message : String(e);
      }
    }
    busy = false;
    done = true;
    if (errors.every((e) => e === null)) store.dropped = [];
  }
</script>

<div class="backdrop" role="presentation" onclick={(e) => e.target === e.currentTarget && close()}>
  <div class="panel dialog" role="dialog" aria-label="Import files">
    <span class="title">Import files</span>
    <label class="game">
      Game
      <input type="text" list="import-games" bind:value={game} disabled={busy || done} aria-label="Game" />
      <datalist id="import-games">
        {#each store.games as g (g.id)}<option value={g.name}></option>{/each}
      </datalist>
    </label>
    <ul class="files">
      {#each videos as f, i (nameOf(f) + i)}
        <li>
          <span class="name" title={typeof f === 'string' ? f : f.name}>{nameOf(f)}</span>
          {#if typeof f !== 'string'}<span class="mono muted">{bytes(f.size)}</span>{/if}
          {#if errors[i]}
            <span class="bad small" title={errors[i]}>{errors[i]}</span>
          {:else if progress[i] === 1}
            <span class="ok small">queued</span>
          {:else if busy && progress[i] !== undefined}
            <span class="mono small">{Math.round(progress[i] * 100)}%</span>
          {/if}
        </li>
      {/each}
    </ul>
    {#if skipped > 0}
      <p class="muted small">
        {skipped} file{skipped === 1 ? ' is' : 's are'} not a video and will be skipped (mp4, mkv, mov, webm, avi, m4v, flv,
        ts).
      </p>
    {/if}
    <p class="muted small">Each file is copied into the library and checked. The file you dropped stays where it is.</p>
    <div class="actions">
      <button onclick={close} disabled={busy}>{done ? 'Close' : 'Cancel'}</button>
      {#if !done}
        <button class="primary" onclick={run} disabled={busy || videos.length === 0 || !game.trim()}>
          Import {videos.length} file{videos.length === 1 ? '' : 's'}
        </button>
      {/if}
    </div>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 55;
    background: rgba(8, 9, 10, 0.72);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 24px;
  }
  .dialog {
    width: min(560px, 100%);
    padding: 22px 20px 16px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .game {
    display: flex;
    align-items: center;
    gap: 10px;
    font-size: 13px;
  }
  .game input {
    flex: 1;
    background: var(--raised);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius);
    padding: 4px 8px;
  }
  .files {
    list-style: none;
    margin: 0;
    padding: 0;
    max-height: 260px;
    overflow: auto;
    border-top: 1px solid var(--line);
  }
  .files li {
    display: flex;
    gap: 12px;
    align-items: center;
    padding: 6px 0;
    border-bottom: 1px solid var(--line);
    font-size: 13px;
  }
  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .mono {
    font-size: 12px;
  }
  p {
    margin: 0;
  }
  .small {
    font-size: 12px;
  }
  .muted {
    color: var(--muted);
  }
  .ok {
    color: var(--accent);
  }
  .bad {
    color: var(--bad);
    max-width: 200px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
</style>

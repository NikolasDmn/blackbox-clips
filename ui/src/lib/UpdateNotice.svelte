<script lang="ts">
  // Tells about a newer version once the check at start found one. Nothing
  // downloads until Update is pressed. Later hides it until the next start;
  // Settings > Updates still offers it.

  import { api } from './api';
  import { store } from './store.svelte';

  let later = $state<string | null>(null);
  let error = $state('');
  // Set once Update was pressed here, so a failed download shows here too.
  let pressed = $state(false);

  const u = $derived(store.update);
  const shown = $derived(
    !!u &&
      ((u.status === 'available' && u.version !== later) ||
        u.status === 'downloading' ||
        !!error ||
        (pressed && u.status === 'error')),
  );

  async function install() {
    error = '';
    pressed = true;
    try {
      await api.installUpdate();
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    }
  }
</script>

{#if shown && u}
  <div class="notice" role="status">
    <span class="title">Update</span>
    {#if u.status === 'downloading'}
      <p>Downloading Blackbox Clips {u.version}…</p>
      <div class="bar"><div style:width="{(u.progress ?? 0) * 100}%"></div></div>
      <p class="muted small">The app closes and restarts by itself when it's done.</p>
    {:else if u.status === 'error'}
      <p class="warn">{u.error ?? 'The update failed.'}</p>
      <div class="row">
        <button onclick={() => api.checkUpdate()}>Try again</button>
        <button onclick={() => (pressed = false)}>Close</button>
      </div>
    {:else}
      <p>Blackbox Clips <span class="mono">{u.version}</span> is available. You have {u.current}.</p>
      {#if u.notes}
        <details class="small">
          <summary>What's new</summary>
          <pre>{u.notes}</pre>
        </details>
      {/if}
      {#if store.activeJobs > 0}
        <p class="warn small">
          {store.activeJobs} job{store.activeJobs === 1 ? ' is' : 's are'} running. Updating stops
          {store.activeJobs === 1 ? 'it' : 'them'}, and {store.activeJobs === 1 ? 'it starts' : 'they start'} again after
          the restart.
        </p>
      {/if}
      {#if error}<p class="warn small">{error}</p>{/if}
      <div class="row">
        <button class="primary" onclick={install}>Update and restart</button>
        <button
          onclick={() => {
            later = u.version;
            error = '';
          }}
        >
          Later
        </button>
      </div>
    {/if}
  </div>
{/if}

<style>
  .notice {
    position: fixed;
    right: 16px;
    bottom: 16px;
    z-index: 60;
    width: 340px;
    padding: 14px 14px 12px;
    border: 1px solid var(--accent);
    border-radius: var(--radius);
    background: var(--panel);
    font-size: 13px;
  }
  .title {
    position: absolute;
    top: -8px;
    left: 10px;
    padding: 0 4px;
    background: var(--panel);
    color: var(--accent);
    font-size: 12px;
  }
  p {
    margin: 0 0 8px;
  }
  .row {
    display: flex;
    gap: 8px;
  }
  .bar {
    height: 6px;
    border-radius: var(--radius);
    background: var(--line-strong);
    overflow: hidden;
    margin-bottom: 8px;
  }
  .bar div {
    height: 100%;
    background: var(--accent);
  }
  pre {
    white-space: pre-wrap;
    font-family: inherit;
    max-height: 160px;
    overflow: auto;
    margin: 6px 0 8px;
    color: var(--muted);
  }
  details {
    margin-bottom: 8px;
  }
  .small {
    font-size: 12px;
  }
  .muted {
    color: var(--muted);
  }
  .warn {
    color: var(--warn);
  }
</style>

<script lang="ts">
  // Clips removed from the library. Restore brings a clip back with its
  // tags, people, cuts and mix. Empty trash deletes the files for good,
  // after a confirmation that says so.

  import { onMount } from 'svelte';
  import { api, type TrashItem } from '../lib/api';
  import Confirm from '../lib/Confirm.svelte';
  import { bytes, date } from '../lib/format';
  import Header from '../lib/Header.svelte';
  import { store } from '../lib/store.svelte';

  let items = $state<TrashItem[]>([]);
  let loaded = $state(false);
  let message = $state('');
  let busy = $state(false);
  // What the confirmation would delete: one item, or everything.
  let emptying = $state<TrashItem[] | null>(null);

  const total = $derived(items.reduce((n, i) => n + (i.sizeBytes ?? 0), 0));

  async function load() {
    try {
      items = await api.trash();
    } catch (e) {
      message = (e as Error).message;
    }
    loaded = true;
  }

  onMount(load);

  async function restore(it: TrashItem) {
    if (it.id === null) return;
    busy = true;
    try {
      const r = await api.restoreTrash(it.id);
      message = `${it.name} is back in the library.`;
      void store.refreshLibrary();
      window.location.hash = `#/clip/${r.id}`;
    } catch (e) {
      message = `${it.name}: ${(e as Error).message}`;
    } finally {
      busy = false;
      void load();
    }
  }

  async function empty() {
    if (!emptying) return;
    const all = emptying.length === items.length;
    const ids = emptying.map((i) => i.id).filter((id): id is number => id !== null);
    busy = true;
    try {
      const r = await api.emptyTrash(all ? undefined : ids);
      message = `Deleted ${r.files} file${r.files === 1 ? '' : 's'}, ${bytes(r.bytes)} freed.`;
    } catch (e) {
      message = (e as Error).message;
    } finally {
      busy = false;
      emptying = null;
      void load();
      void store.refreshLibrary();
    }
  }
</script>

<div class="app">
  <Header back />

  <div class="body">
    <div class="top">
      <h1>Trash</h1>
      <span class="mono muted small">{items.length} item{items.length === 1 ? '' : 's'}, {bytes(total)}</span>
      {#if message}<span class="message mono">{message}</span>{/if}
      <div class="grow"></div>
      <button class="danger" disabled={!items.length || busy} onclick={() => (emptying = items)}>Empty trash…</button>
    </div>

    <section class="panel">
      <span class="title">Removed clips</span>
      <div class="scroll">
        <table>
          <thead>
            <tr><th>Name</th><th>Game</th><th>Removed</th><th class="num">Size</th><th></th></tr>
          </thead>
          <tbody>
            {#each items as it (it.id ?? it.file)}
              <tr>
                <td class="name" title={it.file ?? ''}>{it.name}</td>
                <td>{it.game || '–'}</td>
                <td class="mono small">{it.removedAt ? date(it.removedAt) : '–'}</td>
                <td class="num mono small">{bytes(it.sizeBytes)}</td>
                <td class="end">
                  {#if it.restorable}
                    <button class="small" disabled={busy} onclick={() => restore(it)}>Restore</button>
                  {:else}
                    <span
                      class="small muted"
                      title="Removed by an older version, so its details were not kept. Import the original again to get it back."
                    >
                      No details kept
                    </span>
                  {/if}
                  {#if it.id !== null}
                    <button class="small" disabled={busy} onclick={() => (emptying = [it])}>Delete…</button>
                  {/if}
                </td>
              </tr>
            {:else}
              <tr>
                <td colspan="5" class="muted empty">
                  {loaded ? 'The trash is empty. Clips you remove from the library wait here.' : 'Loading…'}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    </section>
  </div>
</div>

{#if emptying}
  {@const n = emptying.length}
  <Confirm
    title={n === items.length ? 'Empty trash' : 'Delete for good'}
    action={n === items.length ? 'Empty trash' : 'Delete'}
    danger
    {busy}
    onconfirm={empty}
    oncancel={() => (emptying = null)}
  >
    <p>
      {#if n === 1}
        <strong>{emptying[0].name}</strong> will be deleted from the library trash folder
      {:else}
        {n} files ({bytes(emptying.reduce((s, i) => s + (i.sizeBytes ?? 0), 0))}) will be deleted from the library trash
        folder
      {/if}
      for good, with their tags, people, cuts and mix. This can't be undone.
    </p>
    <p class="muted">The originals in your recording folders are not touched.</p>
  </Confirm>
{/if}

<style>
  .app {
    height: 100%;
    display: flex;
    flex-direction: column;
  }
  .body {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 16px;
    padding: 6px 24px 16px;
  }
  .top {
    display: flex;
    align-items: center;
    gap: 16px;
  }
  .grow {
    flex: 1;
  }
  h1 {
    margin: 0;
    font-size: 22px;
  }
  .message {
    font-size: 12px;
    color: var(--muted);
  }
  .panel {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 13px;
  }
  th {
    text-align: left;
    color: var(--muted);
    font-weight: 500;
    font-size: 12px;
    padding: 6px 8px;
    border-bottom: 1px solid var(--line);
  }
  td {
    padding: 6px 8px;
    border-bottom: 1px solid var(--line);
  }
  .name {
    max-width: 360px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .num {
    text-align: right;
  }
  .end {
    text-align: right;
    white-space: nowrap;
  }
  .end > * + * {
    margin-left: 6px;
  }
  .small {
    font-size: 12px;
  }
  .small:is(button) {
    padding: 1px 8px;
  }
  .danger {
    border-color: var(--bad);
    color: var(--bad);
  }
  .muted {
    color: var(--muted);
  }
  .empty {
    text-align: center;
    padding: 20px;
  }
</style>

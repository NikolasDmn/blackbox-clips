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
  /** The last restored clip, with a link to open it. */
  let restored = $state<{ id: number; name: string } | null>(null);
  let busy = $state(false);
  // What the confirmation would delete: one item, or everything.
  let emptying = $state<TrashItem[] | null>(null);

  // Ticked rows, by trash id, for restoring or deleting several at once.
  let picked = $state<Set<number>>(new Set());
  const pickedItems = $derived(items.filter((i) => i.id !== null && picked.has(i.id)));
  const pickable = $derived(items.filter((i) => i.id !== null));
  function pick(id: number, on: boolean) {
    const next = new Set(picked);
    if (on) next.add(id);
    else next.delete(id);
    picked = next;
  }
  function pickAll(on: boolean) {
    picked = new Set(on ? pickable.map((i) => i.id as number) : []);
  }

  const total = $derived(items.reduce((n, i) => n + (i.sizeBytes ?? 0), 0));

  async function load() {
    try {
      items = await api.trash();
      const ids = new Set(items.map((i) => i.id));
      picked = new Set([...picked].filter((id) => ids.has(id)));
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
      restored = { id: r.id, name: it.name };
      message = '';
      void store.refreshLibrary();
    } catch (e) {
      message = `${it.name}: ${(e as Error).message}`;
    } finally {
      busy = false;
      void load();
    }
  }

  async function restorePicked() {
    const list = pickedItems.filter((i) => i.restorable);
    busy = true;
    let back = 0;
    const failed: string[] = [];
    for (const it of list) {
      try {
        const r = await api.restoreTrash(it.id as number);
        restored = list.length === 1 ? { id: r.id, name: it.name } : null;
        back++;
      } catch (e) {
        failed.push(`${it.name}: ${(e as Error).message}`);
      }
    }
    message =
      list.length > 1
        ? `${back} clip${back === 1 ? '' : 's'} back in the library.` + (failed.length ? ` ${failed.join('; ')}` : '')
        : failed.join('; ');
    picked = new Set();
    busy = false;
    void store.refreshLibrary();
    void load();
  }

  async function empty() {
    if (!emptying) return;
    const all = emptying.length === items.length;
    const ids = emptying.map((i) => i.id).filter((id): id is number => id !== null);
    busy = true;
    try {
      const r = await api.emptyTrash(all ? undefined : ids);
      restored = null;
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
      {#if restored}
        <span class="message">
          {restored.name} is back in the library. <a href="#/clip/{restored.id}">Open it</a>
        </span>
      {/if}
      <div class="grow"></div>
      {#if pickedItems.length}
        <span class="small muted">{pickedItems.length} selected</span>
        <button disabled={busy || !pickedItems.some((i) => i.restorable)} onclick={restorePicked}>Restore</button>
        <button disabled={busy} onclick={() => (emptying = pickedItems)}>Delete…</button>
      {/if}
      <button class="danger" disabled={!items.length || busy} onclick={() => (emptying = items)}>Empty trash…</button>
    </div>

    <section class="panel">
      <span class="title">Removed clips</span>
      <div class="scroll">
        <table>
          <thead>
            <tr>
              <th class="pick">
                <input
                  type="checkbox"
                  aria-label="Select all"
                  checked={pickable.length > 0 && pickedItems.length === pickable.length}
                  disabled={!pickable.length}
                  onchange={(e) => pickAll(e.currentTarget.checked)}
                />
              </th>
              <th>Name</th><th>Game</th><th>Removed</th><th class="num">Size</th><th></th>
            </tr>
          </thead>
          <tbody>
            {#each items as it (it.id ?? it.file)}
              <tr>
                <td class="pick">
                  {#if it.id !== null}
                    <input
                      type="checkbox"
                      aria-label="Select {it.name}"
                      checked={picked.has(it.id)}
                      onchange={(e) => pick(it.id as number, e.currentTarget.checked)}
                    />
                  {/if}
                </td>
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
                <td colspan="6" class="muted empty">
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
    title={n > 1 && n === items.length ? 'Empty trash' : 'Delete for good'}
    action={n > 1 && n === items.length ? 'Empty trash' : 'Delete'}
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
    {@const only = emptying.filter((i) => i.onlyCopy === true)}
    {#if only.length}
      <p class="warn">
        {only.length === 1 && n === 1
          ? 'No original of this clip is left in your watched folders, so this is the only copy.'
          : `${only.length} of these have no original left in your watched folders, so these are the only copies.`}
      </p>
    {:else if emptying.every((i) => i.onlyCopy === false)}
      <p class="muted">The originals in your watched folders are not touched.</p>
    {:else}
      <p class="muted">
        Originals still in your watched folders are not touched. A clip imported with “Delete originals” may have no
        other copy.
      </p>
    {/if}
  </Confirm>
{/if}

<style>
  .warn {
    color: var(--warn);
  }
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
  .pick {
    width: 24px;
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

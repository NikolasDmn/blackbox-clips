<script lang="ts">
  import { api, inboxUrl, VIDEO_EXTS, type InboxEntry, type InboxStatus } from '../lib/api';
  import { escapeLayer } from '../lib/escape';
  import { bytes, date, duration, explainError } from '../lib/format';
  import Confirm from '../lib/Confirm.svelte';
  import Header from '../lib/Header.svelte';
  import { store } from '../lib/store.svelte';

  let selected = $state(new Set<string>());
  let game = $state<string | null>(null);
  let showImported = $state(false);
  let showIgnored = $state(false);
  let newPath = $state('');
  let message = $state('');
  let busy = $state(false);
  let filePicker = $state<HTMLInputElement>();
  /** Null until the user touches it; then their choice beats the setting. */
  let deleteChoice = $state<boolean | null>(null);
  const deleteOriginals = $derived(deleteChoice ?? store.settings?.deleteOriginals ?? false);
  let confirming = $state(false);

  const games = $derived.by(() => {
    const counts = new Map<string, number>();
    for (const e of store.inbox) if (e.status === 'new') counts.set(e.game, (counts.get(e.game) ?? 0) + 1);
    return [...counts].sort((a, b) => a[0].localeCompare(b[0]));
  });

  const importedCount = $derived(store.inbox.filter((e) => e.status === 'imported').length);
  const ignoredCount = $derived(store.inbox.filter((e) => e.status === 'ignored').length);

  const rows = $derived(
    store.inbox
      .filter((e) => showImported || e.status !== 'imported')
      .filter((e) => showIgnored || e.status !== 'ignored')
      .filter((e) => game === null || e.game === game)
      .sort((a, b) => b.mtimeMs - a.mtimeMs),
  );

  const selectable = (e: InboxEntry) => e.status === 'new' || e.status === 'error' || e.status === 'missing';

  // Drop selections that are no longer importable.
  $effect(() => {
    const ok = new Set(store.inbox.filter(selectable).map((e) => e.path));
    const kept = [...selected].filter((p) => ok.has(p));
    if (kept.length !== selected.size) selected = new Set(kept);
  });

  const chosen = $derived(store.inbox.filter((e) => selected.has(e.path)));
  const chosenBytes = $derived(chosen.reduce((n, e) => n + e.size, 0));
  const visibleSelectable = $derived(rows.filter(selectable));
  const allChecked = $derived(visibleSelectable.length > 0 && visibleSelectable.every((e) => selected.has(e.path)));

  // Shift-click picks the range from the last clicked row.
  let anchor: string | null = null;
  function toggle(path: string, e?: MouseEvent) {
    const next = new Set(selected);
    if (e?.shiftKey && anchor !== null) {
      const list = rows.filter(selectable).map((r) => r.path);
      const [a, b] = [list.indexOf(anchor), list.indexOf(path)].sort((x, y) => x - y);
      if (a >= 0 && b >= 0) {
        const on = selected.has(anchor);
        for (const p of list.slice(a, b + 1)) {
          if (on) next.add(p);
          else next.delete(p);
        }
        selected = next;
        anchor = path;
        return;
      }
    }
    if (next.has(path)) next.delete(path);
    else next.add(path);
    selected = next;
    anchor = path;
  }

  // A game chip that is gone (all its files imported or ignored) stops filtering.
  $effect(() => {
    if (game !== null && !games.some(([name]) => name === game)) game = null;
  });

  // Preview: plays the file where it is, before importing it.
  let previewing = $state<InboxEntry | null>(null);
  let previewError = $state(false);
  $effect(() => (previewing ? escapeLayer(() => (previewing = null)) : undefined));

  function toggleAll() {
    const next = new Set(selected);
    for (const e of visibleSelectable) {
      if (allChecked) next.delete(e.path);
      else next.add(e.path);
    }
    selected = next;
  }

  async function run(f: () => Promise<unknown>) {
    busy = true;
    message = '';
    try {
      await f();
    } catch (e) {
      message = e instanceof Error ? e.message : String(e);
    } finally {
      busy = false;
      void store.refreshInbox();
    }
  }

  // Empty keeps the game each file's folder names.
  let intoGame = $state('');

  const importSelected = () => {
    if (deleteOriginals && !confirming) {
      confirming = true;
      return;
    }
    confirming = false;
    return run(async () => {
      const { queued } = await api.importPaths([...selected], deleteOriginals, intoGame.trim() || undefined);
      selected = new Set();
      message = `${queued} clip${queued === 1 ? '' : 's'} queued for import.`;
    });
  };

  const ignoreSelected = () =>
    run(async () => {
      const paths = [...selected];
      await api.setIgnored(paths, true);
      selected = new Set();
      message = `${paths.length} file${paths.length === 1 ? '' : 's'} ignored. Turn on “Show ignored” to bring them back.`;
    });

  const unignore = (path: string) => run(() => api.setIgnored([path], false));

  const addTyped = () =>
    run(async () => {
      await api.addSource(newPath);
      newPath = '';
    });

  const pick = () => run(() => api.pickSource());

  const STATUS: Record<InboxStatus, string> = {
    recording: 'still recording',
    checking: 'checking',
    new: 'new',
    importing: 'importing',
    imported: 'in library',
    ignored: 'ignored',
    missing: 'missing in library',
    error: "couldn't import",
  };
</script>

<div class="app">
  <Header back />

  <div class="body">
    <div class="top">
      <h1>Inbox</h1>
      <span class="pill">{store.newCount} new</span>
      <div class="grow"></div>
      <button onclick={() => run(() => api.rescan())} disabled={busy}>Rescan</button>
    </div>

    <section class="panel sources">
      <span class="title">Watched folders</span>
      {#each store.sources as s (s.id)}
        <div class="source">
          <span class="mono path" class:missing={!s.exists}>{s.path}</span>
          {#if !s.exists}<span class="warn small">not found</span>{/if}
          <label
            class="small auto"
            title="New files from this folder are imported as soon as they are finished. Originals are kept."
          >
            <input
              type="checkbox"
              checked={s.autoImport}
              onchange={(e) => run(() => api.setAutoImport(s.id, e.currentTarget.checked))}
            />
            Import new clips automatically
          </label>
          <button class="small" onclick={() => run(() => api.removeSource(s.id))}>Remove</button>
        </div>
      {:else}
        <p class="muted small">
          Add the folder your recorder saves to. Each folder inside it is treated as a game, and files directly in it go
          to Unsorted.
        </p>
      {/each}
      <form
        class="add"
        onsubmit={(e) => {
          e.preventDefault();
          if (newPath.trim()) void addTyped();
        }}
      >
        {#if store.library?.canPickFolders}
          <button type="button" class="primary" onclick={pick} disabled={busy}>Add folder…</button>
          <span class="muted small">or type a path</span>
        {/if}
        <input class="mono" type="text" placeholder="/path/to/clips" bind:value={newPath} aria-label="Folder path" />
        <button type="submit" disabled={busy || !newPath.trim()}>Add</button>
        <div class="grow"></div>
        <button type="button" onclick={() => filePicker?.click()}>Add files…</button>
        <span class="muted small">or drop videos anywhere</span>
        <input
          bind:this={filePicker}
          type="file"
          multiple
          accept={VIDEO_EXTS.map((x) => `.${x}`).join(',')}
          hidden
          onchange={(e) => {
            const picked = [...(e.currentTarget.files ?? [])];
            e.currentTarget.value = '';
            if (picked.length) store.dropped = picked;
          }}
        />
      </form>
    </section>

    {#if message}
      <div class="message mono">{message}</div>
    {/if}

    <div class="filters">
      <button class="chip" class:on={game === null} onclick={() => (game = null)}>All games</button>
      {#each games as [name, count] (name)}
        <button class="chip" class:on={game === name} onclick={() => (game = name)}>
          {name} <span class="mono">{count}</span>
        </button>
      {/each}
      <div class="grow"></div>
      {#if importedCount > 0}
        <label class="muted small check">
          <input type="checkbox" bind:checked={showImported} /> Show {importedCount} already in library
        </label>
      {/if}
      {#if ignoredCount > 0}
        <label class="muted small check">
          <input type="checkbox" bind:checked={showIgnored} /> Show {ignoredCount} ignored
        </label>
      {/if}
    </div>

    <section class="panel table-wrap">
      <span class="title">Files</span>
      <div class="scroll">
        <table>
          <thead>
            <tr>
              <th class="tick">
                <input
                  type="checkbox"
                  checked={allChecked}
                  onchange={toggleAll}
                  aria-label="Select all"
                  disabled={visibleSelectable.length === 0}
                />
              </th>
              <th>File</th>
              <th>Game</th>
              <th>Modified</th>
              <th class="num">Length</th>
              <th class="num">Size</th>
              <th>Status</th>
            </tr>
          </thead>
          <tbody>
            {#each rows as e (e.path)}
              <tr class:dim={!selectable(e)} onclick={(ev) => selectable(e) && toggle(e.path, ev)}>
                <td class="tick">
                  <input
                    type="checkbox"
                    checked={selected.has(e.path)}
                    disabled={!selectable(e)}
                    onclick={(ev) => {
                      ev.stopPropagation();
                      ev.preventDefault();
                      toggle(e.path, ev);
                    }}
                    aria-label="Select {e.name}"
                  />
                </td>
                <td class="file" title={e.path}>
                  <button
                    class="small peek"
                    title="Preview"
                    aria-label="Preview {e.name}"
                    onclick={(ev) => {
                      ev.stopPropagation();
                      previewError = false;
                      previewing = e;
                    }}
                  >
                    ▶
                  </button>
                  {e.name}
                </td>
                <td>{e.game}</td>
                <td class="mono small">{date(e.mtimeMs)}</td>
                <td class="mono small num">{e.durationMs ? duration(e.durationMs) : '–'}</td>
                <td class="mono small num">{bytes(e.size)}</td>
                <td class="mono small status {e.status}" title={e.error ?? ''}>
                  {STATUS[e.status]}
                  {#if e.status === 'error' && e.error}
                    <div class="why">{explainError(e.error)}</div>
                  {:else if e.status === 'missing'}
                    <div class="why">The library's copy is gone. Import this to put it back.</div>
                  {:else if e.status === 'ignored'}
                    <button
                      class="small unignore"
                      onclick={(ev) => {
                        ev.stopPropagation();
                        void unignore(e.path);
                      }}
                    >
                      Show again
                    </button>
                  {/if}
                </td>
              </tr>
            {:else}
              <tr>
                <td colspan="7" class="muted empty">
                  {store.sources.length ? 'No new clips.' : 'No folders watched yet.'}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    </section>

    <div class="actions">
      <span class="muted small">
        {chosen.length ? `${chosen.length} selected · ${bytes(chosenBytes)}. ` : ''}Clips are copied into the library{deleteOriginals
          ? '. Each original goes to the system trash once its copy checks out.'
          : '; the originals stay where they are.'}
      </span>
      <div class="grow"></div>
      <label class="small into">
        Game
        <input
          type="text"
          list="inbox-games"
          bind:value={intoGame}
          placeholder="From folder"
          title="Leave empty to use the game each file's folder names"
        />
        <datalist id="inbox-games">
          {#each store.games as g (g.id)}<option value={g.name}></option>{/each}
        </datalist>
      </label>
      <label class="small delete">
        <input type="checkbox" checked={deleteOriginals} onchange={(e) => (deleteChoice = e.currentTarget.checked)} />
        Delete originals after import
      </label>
      <button onclick={ignoreSelected} disabled={busy || chosen.length === 0}>Ignore</button>
      <button class="primary" onclick={importSelected} disabled={busy || chosen.length === 0}>
        Import {chosen.length || ''} clip{chosen.length === 1 ? '' : 's'}
      </button>
    </div>
  </div>
</div>

{#if previewing}
  {@const pv = previewing}
  <div class="backdrop" role="presentation" onclick={(ev) => ev.target === ev.currentTarget && (previewing = null)}>
    <div class="panel preview" role="dialog" aria-label="Preview">
      <span class="title">Preview</span>
      <!-- svelte-ignore a11y_media_has_caption -->
      <video src={inboxUrl(pv.path)} controls autoplay onerror={() => (previewError = true)}></video>
      {#if previewError}
        <p class="muted small">This file can't be previewed here. It can still be imported.</p>
      {/if}
      <div class="row">
        <span class="mono small name" title={pv.path}>{pv.name}</span>
        <span class="muted small">Plays the first audio track only.</span>
        <div class="grow"></div>
        <button onclick={() => (previewing = null)}>Close</button>
      </div>
    </div>
  </div>
{/if}

{#if confirming}
  <Confirm
    title="Delete originals"
    action="Import and delete {chosen.length} original{chosen.length === 1 ? '' : 's'}"
    danger
    onconfirm={importSelected}
    oncancel={() => (confirming = false)}
  >
    <p>
      After each clip is copied, its size and hash are checked against the original. Only then does the original move to
      the system trash ({bytes(chosenBytes)} in all).
    </p>
    <p>
      The library copy becomes the only copy. If a check fails the original stays where it is. You can restore the
      originals from the system trash until it is emptied.
    </p>
  </Confirm>
{/if}

<style>
  .peek {
    font-size: 10px;
    padding: 0 5px;
    margin-right: 6px;
    vertical-align: 1px;
  }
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
  .preview {
    width: min(900px, 100%);
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 20px 16px 14px;
  }
  .preview video {
    width: 100%;
    max-height: calc(var(--vh, 1vh) * 65);
    background: #000;
    border-radius: var(--radius);
  }
  .preview .row {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .preview .name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .delete {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .delete input {
    accent-color: var(--bad);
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
    gap: 12px;
  }
  h1 {
    margin: 0;
    font-size: 22px;
  }
  .pill {
    background: rgba(111, 211, 180, 0.14);
    color: #b9ecda;
    border-radius: var(--radius);
    padding: 2px 10px;
    font-size: 13px;
  }
  .grow {
    flex: 1;
  }
  .muted {
    color: var(--muted);
  }
  .small {
    font-size: 12px;
  }
  .warn {
    color: var(--warn);
  }
  .sources {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .source {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .path {
    font-size: 13px;
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .path.missing {
    color: var(--muted);
  }
  .add {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-top: 4px;
  }
  .add input {
    flex: 1;
    max-width: 480px;
    background: var(--raised);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius);
    padding: 4px 8px;
    font-size: 13px;
  }
  .small:is(button) {
    padding: 1px 8px;
    font-size: 12px;
  }
  .message {
    font-size: 12px;
    color: var(--muted);
  }
  .filters {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .chip {
    padding: 3px 12px;
    font-size: 13px;
  }
  .chip.on {
    border-color: var(--accent);
    color: #b9ecda;
  }
  .chip .mono {
    color: var(--muted);
    margin-left: 4px;
    font-size: 12px;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .table-wrap {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    padding-top: 12px;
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
    padding: 7px 8px;
    border-bottom: 1px solid var(--line);
  }
  tr:last-child td {
    border-bottom: 0;
  }
  tbody tr:not(.dim) {
    cursor: pointer;
  }
  tbody tr:not(.dim):hover {
    background: var(--raised);
  }
  tr.dim td {
    color: var(--muted);
  }
  .tick {
    width: 28px;
  }
  input[type='checkbox'] {
    accent-color: var(--accent);
  }
  .file {
    max-width: 420px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .num {
    text-align: right;
  }
  .status.new {
    color: var(--accent);
  }
  .status.error {
    color: var(--bad);
  }
  .unignore {
    margin-left: 8px;
  }
  .why {
    font-family: var(--sans);
    color: var(--muted);
    white-space: normal;
    max-width: 260px;
  }
  .status.importing,
  .status.recording {
    color: var(--warn);
  }
  .empty {
    text-align: center;
    padding: 24px;
  }
  .actions {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .auto {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--muted);
  }
  .into {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .into input {
    width: 150px;
    background: var(--raised);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius);
    padding: 3px 8px;
    font-size: 13px;
  }
</style>

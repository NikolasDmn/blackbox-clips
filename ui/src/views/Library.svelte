<script lang="ts">
  import { api, cacheUrl, sinceLaunch, type ClipDetail, type ClipSort } from '../lib/api';
  import { bytes, date, duration, explainError, removeNote } from '../lib/format';
  import { escapeLayer } from '../lib/escape';
  import BulkBar from '../lib/BulkBar.svelte';
  import ClipEditor from '../lib/ClipEditor.svelte';
  import ClipFacts from '../lib/ClipFacts.svelte';
  import ContextMenu, { type MenuItem } from '../lib/ContextMenu.svelte';
  import Confirm from '../lib/Confirm.svelte';
  import Header from '../lib/Header.svelte';
  import PanelToggle from '../lib/PanelToggle.svelte';
  import { prefs } from '../lib/prefs.svelte';
  import { store } from '../lib/store.svelte';

  let detail = $state<ClipDetail | null>(null);
  let removing = $state<{ id: number; name: string } | null>(null);
  let removeError = $state('');

  async function remove() {
    if (!removing) return;
    try {
      await api.deleteClip(removing.id);
      if (store.selected === removing.id) store.selected = null;
      removing = null;
    } catch (e) {
      removeError = e instanceof Error ? e.message : String(e);
    }
  }
  let reported = false;

  const f = $derived(store.filter);
  const current = $derived(store.games.find((g) => g.id === f.game));
  const total = $derived(store.games.reduce((n, g) => n + g.count, 0));
  const allClips = $derived(f.game === null && !f.favourite && !f.people.length && !f.tags.length);
  const title = $derived(f.favourite ? 'Favourites' : (current?.name ?? 'All clips'));
  const filtered = $derived(f.people.length > 0 || f.tags.length > 0 || f.q.trim() !== '');
  const personName = (id: number) => store.people.find((p) => p.id === id)?.name ?? '?';
  const tagName = (id: number) => store.tags.find((t) => t.id === id)?.name ?? '?';

  // Search as you type, without a request per key.
  let search = $state(store.filter.q);
  let searchTimer: ReturnType<typeof setTimeout> | undefined;
  let searchBox = $state<HTMLInputElement>();
  function onSearch() {
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => store.setFilter({ q: search }), 200);
  }
  function clearFilters() {
    search = '';
    store.setFilter({ q: '', people: [], tags: [] });
  }
  // Keyboard extras; each has a mouse way too.
  let bulkRemoving = $state(false);
  function keys(e: KeyboardEvent) {
    const mod = e.ctrlKey || e.metaKey;
    if (mod && e.key.toLowerCase() === 'f') {
      e.preventDefault();
      searchBox?.focus();
      return;
    }
    const t = e.target as HTMLElement;
    if (t.closest('input, textarea, select, [contenteditable]') || removing || menu) return;
    if (mod && e.key.toLowerCase() === 'a' && store.clips.length) {
      e.preventDefault();
      picked = new Set(store.clips.map((c) => c.id));
    } else if (e.key === 'Delete') {
      if (picked.size > 1) bulkRemoving = true;
      else {
        const c = store.clips.find((x) => x.id === store.selected);
        if (c) ((removing = { id: c.id, name: c.name }), (removeError = ''));
      }
    }
  }

  // Launch timing: first time the grid has real data on screen.
  $effect(() => {
    if (store.clipsLoaded && !reported) {
      reported = true;
      requestAnimationFrame(() => void api.timing('launch_to_grid', sinceLaunch()).catch(() => {}));
    }
  });

  $effect(() => {
    const id = store.selected;
    // Refetch when the clip list changes too, so the pane picks up new
    // thumbnails and track info.
    void store.clips;
    if (id === null) {
      detail = null;
      return;
    }
    api.clip(id).then(
      (d) => {
        if (store.selected === id) detail = d;
      },
      () => (detail = null),
    );
  });

  // Right-click on a card: the everyday actions for that clip.
  let menu = $state<{ x: number; y: number; items: MenuItem[] } | null>(null);
  function clipMenu(e: MouseEvent, c: (typeof store.clips)[number]) {
    e.preventDefault();
    if (!picked.has(c.id)) {
      picked = new Set();
      store.selected = c.id;
    }
    const items: MenuItem[] = [
      { label: 'Open', onclick: () => store.openClip(c.id), disabled: !c.cacheReady },
      {
        label: c.favourite ? 'Remove from favourites' : 'Add to favourites',
        onclick: () => void api.updateClip(c.id, { favourite: !c.favourite }),
      },
      {
        label: 'Export…',
        onclick: () => store.openClip(c.id, { export: true }),
        disabled: !c.cacheReady || c.fileMissing,
      },
    ];
    if (store.library?.canReveal)
      items.push({
        label: 'Show in folder',
        onclick: () => void api.reveal({ target: 'clip', id: c.id }),
        disabled: c.fileMissing,
      });
    items.push({
      label: 'Remove from library…',
      onclick: () => ((removing = { id: c.id, name: c.name }), (removeError = '')),
      danger: true,
    });
    menu = { x: e.clientX, y: e.clientY, items };
  }

  // Several clips can be picked with Ctrl or Shift for bulk actions. A plain
  // click picks one and shows it in Details.
  let picked = $state(new Set<number>());
  let anchor: number | null = null;
  function pick(e: MouseEvent, id: number) {
    if (e.shiftKey && anchor !== null) {
      const ids = store.clips.map((c) => c.id);
      const [a, b] = [ids.indexOf(anchor), ids.indexOf(id)].sort((x, y) => x - y);
      if (a >= 0) {
        picked = new Set([...picked, ...ids.slice(a, b + 1)]);
        store.selected = id;
        return;
      }
    }
    if (e.ctrlKey || e.metaKey) {
      const next = new Set(picked.size ? picked : store.selected !== null ? [store.selected] : []);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      picked = next;
    } else {
      picked = new Set([id]);
    }
    anchor = id;
    store.selected = id;
  }
  // Escape clears a multi-selection.
  $effect(() => (picked.size > 1 ? escapeLayer(() => (picked = new Set())) : undefined));
  // Drop picks that left the list, such as removed clips.
  $effect(() => {
    const live = new Set(store.clips.map((c) => c.id));
    if ([...picked].some((id) => !live.has(id))) picked = new Set([...picked].filter((id) => live.has(id)));
  });

  // Thumbnails appear after import; bust the browser cache when they do.
  const thumb = (id: number, ready: boolean) => `${cacheUrl(id, 'thumb.jpg')}&r=${ready ? 1 : 0}`;

  const hide = (e: Event) => ((e.currentTarget as HTMLElement).style.visibility = 'hidden');
  const show = (e: Event) => ((e.currentTarget as HTMLElement).style.visibility = '');

  function initials(name: string): string {
    return name.trim().charAt(0).toUpperCase() || '?';
  }

  const sorts: { value: ClipSort; label: string }[] = [
    { value: 'added', label: 'Date added' },
    { value: 'recorded', label: 'Newest recorded' },
    { value: 'oldest', label: 'Oldest recorded' },
    { value: 'name', label: 'Name' },
    { value: 'length', label: 'Longest' },
    { value: 'size', label: 'Largest' },
  ];
</script>

<svelte:window onkeydown={keys} />

<div class="app">
  <Header />

  <div class="body">
    {#if prefs.sidebar}
      <nav class="panel sidebar">
        <span class="title">Library</span>
        <div class="scroll col">
          <div class="group">
            <button class="item" class:active={allClips} onclick={() => store.setGame(null)}>
              <span>All clips</span><span class="mono count">{total}</span>
            </button>
            <button
              class="item"
              class:active={f.favourite}
              onclick={() => store.setFilter({ favourite: !f.favourite, game: null })}
            >
              <span>Favourites</span><span class="mono count">{store.library?.favouriteCount ?? 0}</span>
            </button>
            <a class="item" href="#/inbox">
              <span>Inbox</span><span class="mono count">{store.newCount}</span>
            </a>
          </div>
          <div class="group">
            <div class="heading row">Games <a class="manage" href="#/organize">Manage</a></div>
            {#each store.games as g (g.id)}
              <button class="item game" class:active={f.game === g.id} onclick={() => store.setGame(g.id)}>
                <span class="tile">{initials(g.name)}</span>
                <span class="gname">{g.name}</span>
                <span class="mono count">{g.count}</span>
              </button>
            {:else}
              <p class="hint">Games appear here after the first import.</p>
            {/each}
          </div>
          <div class="group">
            <div class="heading row">People <a class="manage" href="#/organize">Manage</a></div>
            {#each store.people as p (p.id)}
              <button class="item" class:active={f.people.includes(p.id)} onclick={() => store.toggle('people', p.id)}>
                <span class="gname">{p.name}</span><span class="mono count">{p.count}</span>
              </button>
            {:else}
              <p class="hint">Add people to a clip in its details.</p>
            {/each}
          </div>
          <div class="group">
            <div class="heading row">Tags <a class="manage" href="#/organize">Manage</a></div>
            {#each store.tags as t (t.id)}
              <button class="item" class:active={f.tags.includes(t.id)} onclick={() => store.toggle('tags', t.id)}>
                <span class="gname">{t.name}</span><span class="mono count">{t.count}</span>
              </button>
            {:else}
              <p class="hint">No tags yet.</p>
            {/each}
          </div>
        </div>
      </nav>
    {/if}

    <main>
      <div class="toolbar">
        <PanelToggle
          side="left"
          open={prefs.sidebar}
          label="sidebar"
          onclick={() => prefs.set({ sidebar: !prefs.sidebar })}
        />
        <h1 {title}>{title}</h1>
        <div class="search">
          <input
            type="search"
            bind:this={searchBox}
            bind:value={search}
            oninput={onSearch}
            placeholder="Search clips, people, tags"
            aria-label="Search clips"
          />
        </div>
        <div class="grow"></div>
        <span class="muted">{store.clips.length} clip{store.clips.length === 1 ? '' : 's'}</span>
        <label class="sort">
          <span class="visually-hidden">Sort by</span>
          <select value={store.sort} onchange={(e) => store.setSort(e.currentTarget.value as ClipSort)}>
            {#each sorts as s (s.value)}
              <option value={s.value}>{s.label}</option>
            {/each}
          </select>
        </label>
        <PanelToggle
          side="right"
          open={prefs.details}
          label="details"
          onclick={() => prefs.set({ details: !prefs.details })}
        />
      </div>

      {#if f.people.length || f.tags.length}
        <div class="filters">
          {#each f.people as id (id)}
            <button class="chip" onclick={() => store.toggle('people', id)}>{personName(id)} <span>×</span></button>
          {/each}
          {#each f.tags as id (id)}
            <button class="chip" onclick={() => store.toggle('tags', id)}>#{tagName(id)} <span>×</span></button>
          {/each}
          <button class="link" onclick={clearFilters}>Clear</button>
        </div>
      {/if}

      {#if picked.size > 1}
        <BulkBar ids={[...picked]} onclear={() => (picked = new Set())} bind:removing={bulkRemoving} />
      {/if}

      {#if store.clipsLoaded && store.clips.length === 0 && (filtered || f.favourite || f.game !== null)}
        <div class="empty">
          <p>No clips match.</p>
          {#if filtered}<button class="link" onclick={clearFilters}>Clear search and filters</button>{/if}
        </div>
      {:else if store.clipsLoaded && store.clips.length === 0}
        <div class="empty">
          <p>No clips yet.</p>
          <p class="muted">Add the folders your recorder saves to, then import clips from the inbox.</p>
          <a class="button primary" href="#/inbox">Open inbox</a>
        </div>
      {:else}
        <div class="grid">
          {#each store.clips as c (c.id)}
            <button
              class="card"
              class:selected={store.selected === c.id || picked.has(c.id)}
              onclick={(e) => pick(e, c.id)}
              ondblclick={() => store.openClip(c.id)}
              oncontextmenu={(e) => clipMenu(e, c)}
              onkeydown={(e) => e.key === 'Enter' && store.openClip(c.id)}
              aria-pressed={store.selected === c.id || picked.has(c.id)}
            >
              <div class="poster">
                <img src={thumb(c.id, c.cacheReady)} alt="" loading="lazy" onload={show} onerror={hide} />
                {#if c.fileMissing}
                  <span class="badge failed mono" title="The file is missing from the library folder">
                    file missing
                  </span>
                {:else if !c.cacheReady && c.prepError}
                  <span class="badge failed mono" title={c.prepError}>couldn't prepare</span>
                {:else if !c.cacheReady}
                  <span class="badge preparing mono">preparing</span>
                {/if}
                <span class="badge dur mono">{duration(c.durationMs)}</span>
              </div>
              <div class="cname">
                {#if c.favourite}<span class="star">★</span>{/if}{c.name}
              </div>
              <div class="meta">{c.game} · {date(c.recordedAt ?? c.addedAt)}</div>
              {#if c.people.length || c.tags.length}
                <div class="meta">{[...c.people, ...c.tags.map((t) => `#${t}`)].join(' · ')}</div>
              {/if}
            </button>
          {/each}
        </div>
      {/if}
    </main>

    {#if prefs.details}
      <aside class="panel details">
        <span class="title">Details</span>
        <div class="scroll col">
          {#if detail}
            <div class="big-poster">
              <img src={thumb(detail.id, detail.cacheReady)} alt="" onload={show} onerror={hide} />
            </div>
            {#if !detail.cacheReady && detail.prepError}
              <div class="prep-error small" title={detail.prepError}>
                Couldn't prepare this clip for playback. {explainError(detail.prepError)}
              </div>
              <button class="primary" onclick={() => detail && api.retryPrep(detail.id)}>Try again</button>
            {:else}
              <div class="open-row">
                <button
                  class="primary"
                  onclick={() => detail && store.openClip(detail.id)}
                  disabled={!detail.cacheReady}
                >
                  {detail.cacheReady ? 'Open' : 'Preparing…'}
                </button>
                <button
                  onclick={() => detail && store.openClip(detail.id, { export: true })}
                  disabled={!detail.cacheReady || detail.fileMissing}
                >
                  Export…
                </button>
              </div>
            {/if}
            <ClipEditor clip={detail} />
            <ClipFacts clip={detail} />
            <button class="link remove" onclick={() => ((removing = detail), (removeError = ''))}>
              Remove from library…
            </button>
          {:else}
            <p class="muted small">Select a clip to see its details.</p>
          {/if}
        </div>
      </aside>
    {/if}
  </div>

  <footer class="mono">
    <span class="nowrap">{store.library?.clipCount ?? 0} clips</span>
    <div class="grow"></div>
    <a class="footlink" href="#/trash">Trash</a>
    {#if store.library?.canReveal}
      <button class="footlink" onclick={() => void api.reveal({ target: 'exports' })}>Exports folder</button>
      <button
        class="footlink path"
        title="Open the library folder: {store.library?.root ?? ''}"
        onclick={() => void api.reveal({ target: 'library' })}
      >
        {store.library?.root ?? ''}
      </button>
    {:else}
      <span class="path" title="Library folder: {store.library?.root ?? ''}">{store.library?.root ?? ''}</span>
    {/if}
    <span class="nowrap">{bytes(store.library?.sizeBytes ?? 0)}</span>
  </footer>
</div>

{#if menu}
  <ContextMenu x={menu.x} y={menu.y} items={menu.items} onclose={() => (menu = null)} />
{/if}

{#if removing}
  {@const r = removing}
  <Confirm
    title="Remove from library"
    action="Remove clip"
    danger
    onconfirm={remove}
    oncancel={() => (removing = null)}
  >
    <p>“{r.name}” leaves the library.</p>
    <p>{removeNote(1)}</p>
    {#if removeError}<p class="bad">{removeError}</p>{/if}
  </Confirm>
{/if}

<style>
  .remove {
    background: none;
    border: 0;
    color: var(--muted);
    font-size: 12px;
    padding: 0;
    align-self: flex-start;
  }
  .remove:hover {
    color: var(--bad);
  }
  .bad {
    color: var(--bad);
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
    gap: 16px;
    padding: 10px 16px 12px;
  }
  .sidebar {
    width: 232px;
    flex: none;
    display: flex;
    flex-direction: column;
    padding: 20px 10px 16px;
  }
  .col {
    display: flex;
    flex-direction: column;
    gap: 20px;
  }
  .details .col {
    gap: 14px;
  }
  .details .col > :global(*) {
    flex-shrink: 0;
  }
  .group {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .heading {
    color: var(--muted);
    font-size: 12px;
    font-weight: 600;
    letter-spacing: 0.8px;
    text-transform: uppercase;
    padding: 0 10px 6px;
  }
  .item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 7px 10px;
    border: 0;
    border-radius: var(--radius);
    background: transparent;
    color: inherit;
    text-align: left;
    text-decoration: none;
    font-size: 14px;
  }
  .item:hover {
    background: var(--raised);
  }
  .item.active {
    background: rgba(111, 211, 180, 0.12);
    color: #b9ecda;
  }
  .game {
    padding: 5px 10px;
  }
  .tile {
    width: 24px;
    height: 24px;
    flex: none;
    border-radius: var(--radius);
    background: var(--line-strong);
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 12px;
    font-weight: 700;
    color: var(--text);
  }
  .gname {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .heading.row {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
  }
  .manage {
    color: var(--muted);
    font-size: 11px;
    font-weight: 400;
    letter-spacing: 0;
    text-transform: none;
    text-decoration: none;
  }
  .manage:hover {
    color: var(--text);
  }
  .search {
    margin-left: 8px;
    width: min(320px, 40%);
  }
  .search input {
    width: 100%;
    background: var(--raised);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius);
    padding: 5px 10px;
    font-size: 13px;
  }
  .search input:focus {
    outline: 0;
    border-color: var(--accent);
  }
  .filters {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
  }
  .chip {
    padding: 2px 8px;
    font-size: 13px;
    border-color: var(--accent);
    color: #b9ecda;
  }
  .chip span {
    color: var(--muted);
    margin-left: 4px;
  }
  .link {
    border: 0;
    background: none;
    color: var(--muted);
    font-size: 13px;
    padding: 2px 4px;
  }
  .link:hover {
    color: var(--text);
  }
  .star {
    color: var(--accent);
    margin-right: 5px;
  }
  .count {
    color: var(--muted);
    font-size: 12px;
  }
  .hint {
    color: var(--muted);
    font-size: 12px;
    margin: 0 10px;
  }
  main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .toolbar {
    height: 36px;
    flex: none;
    display: flex;
    align-items: center;
    gap: 12px;
  }
  h1 {
    font-size: 22px;
    font-weight: 700;
    margin: 0;
    min-width: 0;
    flex: 0 1 auto;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .toolbar > :global(*) {
    white-space: nowrap;
  }
  .grow {
    flex: 1;
  }
  .muted {
    color: var(--muted);
    font-size: 13px;
  }
  .small {
    font-size: 12px;
  }
  .grid {
    flex: 1;
    min-height: 0;
    overflow: auto;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(200px, 1fr));
    gap: 14px;
    align-content: start;
    padding: 2px;
  }
  .card {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 8px;
    min-width: 0;
    text-align: left;
    background: #1d1e20;
    border: 1px solid #242527;
    border-radius: var(--radius);
    /* Cards far off screen skip layout and paint, so a library of
       thousands of clips stays quick without a windowed grid. */
    content-visibility: auto;
    contain-intrinsic-size: auto 240px;
  }
  .card:hover {
    border-color: var(--line-strong);
  }
  .card.selected {
    border-color: rgba(111, 211, 180, 0.7);
  }
  .poster {
    position: relative;
    aspect-ratio: 16 / 9;
    border-radius: var(--radius);
    background: #17181a;
    overflow: hidden;
  }
  .poster img,
  .big-poster img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  .badge {
    position: absolute;
    bottom: 6px;
    background: rgba(7, 8, 13, 0.7);
    border-radius: var(--radius);
    padding: 1px 7px;
    font-size: 12px;
    font-weight: 600;
  }
  .dur {
    right: 6px;
  }
  .preparing,
  .failed {
    left: 6px;
    color: var(--muted);
    font-weight: 400;
  }
  .failed {
    color: var(--bad);
  }
  .prep-error {
    color: var(--bad);
  }
  .cname {
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    padding: 0 4px;
  }
  .meta {
    color: var(--muted);
    font-size: 12px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    padding: 0 4px 4px;
  }
  .empty {
    margin: 80px auto;
    text-align: center;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
  }
  .empty p {
    margin: 0;
  }
  .empty .button {
    margin-top: 12px;
  }
  .details {
    width: 320px;
    flex: none;
    display: flex;
    flex-direction: column;
    padding: 20px 16px 16px;
  }
  .big-poster {
    aspect-ratio: 16 / 9;
    border-radius: var(--radius);
    background: #17181a;
    overflow: hidden;
  }
  footer {
    height: 28px;
    flex: none;
    display: flex;
    align-items: center;
    gap: 20px;
    padding: 0 24px;
    border-top: 1px solid var(--line);
    color: var(--muted);
    font-size: 12px;
  }
  .open-row {
    display: flex;
    gap: 8px;
  }
  .open-row .primary {
    flex: 1;
  }
  .nowrap {
    white-space: nowrap;
  }
  .path {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .footlink {
    background: none;
    border: 0;
    padding: 0;
    color: inherit;
    font: inherit;
  }
  .footlink:hover {
    color: var(--text);
    text-decoration: underline;
  }
  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
  }
</style>

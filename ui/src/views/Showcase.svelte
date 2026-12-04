<script lang="ts">
  // Showcase: watch clips as edited, with big previews and nothing to change.
  // It keeps its own filter so the library view stays as it was.

  import { api, cacheUrl, noFilter, type ClipFilter, type ClipSort, type ClipSummary } from '../lib/api';
  import { date, duration } from '../lib/format';
  import Header from '../lib/Header.svelte';
  import ShowcasePlayer from '../lib/ShowcasePlayer.svelte';
  import { store } from '../lib/store.svelte';

  let filter = $state<ClipFilter>(noFilter());
  let sort = $state<ClipSort>('recorded');
  let clips = $state<ClipSummary[]>([]);
  let loaded = $state(false);
  let current = $state<number | null>(null);
  let autoNext = $state(true);
  let search = $state('');
  let top = $state<HTMLElement>();

  let seq = 0;
  async function refresh() {
    const mine = ++seq;
    try {
      const list = await api.clips(filter, sort);
      if (mine === seq) {
        clips = list;
        loaded = true;
      }
    } catch (e) {
      store.error = e instanceof Error ? e.message : String(e);
    }
  }
  // Refetch when the library changes or the filter does.
  $effect(() => {
    void store.clips;
    void filter;
    void sort;
    void refresh();
  });

  let timer: ReturnType<typeof setTimeout> | undefined;
  function onSearch() {
    clearTimeout(timer);
    timer = setTimeout(() => (filter = { ...filter, q: search }), 200);
  }

  const playable = $derived(clips.filter((c) => c.cacheReady));
  const index = $derived(playable.findIndex((c) => c.id === current));
  const shown = $derived(clips.find((c) => c.id === current) ?? null);

  function play(id: number) {
    current = id;
    top?.scrollIntoView({ behavior: 'smooth', block: 'start' });
  }
  let shuffle = $state(false);
  function step(d: number) {
    if (shuffle && d > 0 && playable.length > 1) {
      const others = playable.filter((c) => c.id !== current);
      current = others[Math.floor(Math.random() * others.length)].id;
      return;
    }
    const next = playable[index + d];
    if (next) current = next.id;
  }
  function ended() {
    if (autoNext) step(1);
  }
  function playAll() {
    autoNext = true;
    const first = shuffle ? playable[Math.floor(Math.random() * playable.length)] : playable[0];
    if (first) play(first.id);
  }
  const pickOne = (kind: 'people' | 'tags', v: string) => (filter = { ...filter, [kind]: v === '' ? [] : [Number(v)] });

  const hide = (e: Event) => ((e.currentTarget as HTMLElement).style.visibility = 'hidden');
</script>

<div class="app">
  <Header tab="showcase" />

  <div class="scroller">
    <div class="inner" bind:this={top}>
      <div class="toolbar">
        <div class="chips">
          <button
            class="chip"
            class:on={filter.game === null && !filter.favourite}
            onclick={() => (filter = { ...noFilter(), q: filter.q, people: filter.people, tags: filter.tags })}
          >
            All
          </button>
          <button
            class="chip"
            class:on={filter.favourite}
            onclick={() =>
              (filter = { ...noFilter(), q: filter.q, people: filter.people, tags: filter.tags, favourite: true })}
          >
            Favourites
          </button>
          {#each store.games as g (g.id)}
            <button
              class="chip"
              class:on={filter.game === g.id}
              onclick={() =>
                (filter = { ...noFilter(), q: filter.q, people: filter.people, tags: filter.tags, game: g.id })}
            >
              {g.name}
            </button>
          {/each}
        </div>
        {#if store.people.length}
          <select
            aria-label="Person"
            value={filter.people[0] ?? ''}
            onchange={(e) => pickOne('people', e.currentTarget.value)}
          >
            <option value="">Anyone</option>
            {#each store.people as p (p.id)}<option value={p.id}>{p.name}</option>{/each}
          </select>
        {/if}
        {#if store.tags.length}
          <select
            aria-label="Tag"
            value={filter.tags[0] ?? ''}
            onchange={(e) => pickOne('tags', e.currentTarget.value)}
          >
            <option value="">Any tag</option>
            {#each store.tags as t (t.id)}<option value={t.id}>#{t.name}</option>{/each}
          </select>
        {/if}
        <select aria-label="Order" bind:value={sort}>
          <option value="recorded">Newest first</option>
          <option value="oldest">Oldest first</option>
          <option value="name">Name</option>
          <option value="length">Longest first</option>
        </select>
        <button onclick={playAll} disabled={!playable.length}>Play all</button>
        <label class="muted small"><input type="checkbox" bind:checked={shuffle} /> Shuffle</label>
        <input
          type="search"
          bind:value={search}
          oninput={onSearch}
          placeholder="Search clips, people, tags"
          aria-label="Search clips"
        />
      </div>

      {#if shown}
        <section class="now">
          {#key shown.id}
            <ShowcasePlayer id={shown.id} onended={ended} />
          {/key}
          <div class="caption">
            <div>
              <h2>{shown.name}</h2>
              <div class="muted">
                {shown.game} · {date(shown.recordedAt ?? shown.addedAt)}{shown.people.length
                  ? ` · ${shown.people.join(', ')}`
                  : ''}{shown.tags.length ? ` · ${shown.tags.map((t) => `#${t}`).join(' ')}` : ''}
              </div>
            </div>
            <div class="grow"></div>
            <label class="muted small"><input type="checkbox" bind:checked={autoNext} /> Play next</label>
            <button onclick={() => step(-1)} disabled={index <= 0}>‹ Previous</button>
            <button onclick={() => step(1)} disabled={index < 0 || index >= playable.length - 1}>Next ›</button>
            <a class="button" href="#/clip/{shown.id}">Edit</a>
            <button onclick={() => (current = null)}>Close</button>
          </div>
        </section>
      {/if}

      {#if loaded && clips.length === 0}
        <p class="muted empty">
          {filter.q || filter.game !== null || filter.favourite ? 'No clips match.' : 'No clips yet.'}
        </p>
      {/if}

      <div class="grid">
        {#each clips as c (c.id)}
          <button class="card" class:playing={c.id === current} onclick={() => play(c.id)} disabled={!c.cacheReady}>
            <div class="poster">
              <img src="{cacheUrl(c.id, 'thumb.jpg')}&r={c.cacheReady ? 1 : 0}" alt="" loading="lazy" onerror={hide} />
              <span class="dur mono">{duration(c.durationMs)}</span>
              {#if c.favourite}<span class="star">★</span>{/if}
            </div>
            <div class="name">{c.name}</div>
            <div class="muted small">{c.game} · {date(c.recordedAt ?? c.addedAt)}</div>
          </button>
        {/each}
      </div>
    </div>
  </div>
</div>

<style>
  .app {
    height: 100%;
    display: flex;
    flex-direction: column;
  }
  .scroller {
    flex: 1;
    min-height: 0;
    overflow: auto;
  }
  .inner {
    max-width: 1600px;
    margin: 0 auto;
    padding: 8px 24px 32px;
    display: flex;
    flex-direction: column;
    gap: 18px;
  }
  .toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px;
  }
  .toolbar select {
    background: var(--raised);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius);
    color: var(--text);
    padding: 4px 6px;
    font-size: 13px;
  }
  .chips {
    flex: 1;
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .chip {
    padding: 3px 12px;
    font-size: 13px;
  }
  .chip.on {
    border-color: var(--accent);
    color: var(--accent);
  }
  input[type='search'] {
    width: min(300px, 35%);
    background: var(--raised);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius);
    padding: 5px 10px;
    font-size: 13px;
  }
  .now {
    display: flex;
    flex-direction: column;
  }
  .caption {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-top: 10px;
    flex-wrap: wrap;
  }
  h2 {
    margin: 0;
    font-size: 20px;
  }
  .grow {
    flex: 1;
  }
  .small {
    font-size: 12px;
  }
  .empty {
    text-align: center;
    padding: 40px 0;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(300px, 1fr));
    gap: 18px;
  }
  .card {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 0;
    border: 0;
    background: none;
    text-align: left;
    min-width: 0;
  }
  .card:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .poster {
    position: relative;
    aspect-ratio: 16 / 9;
    background: #17181a;
    border: 1px solid var(--line);
    border-radius: var(--radius);
    overflow: hidden;
  }
  .card:hover:not(:disabled) .poster,
  .card.playing .poster {
    border-color: var(--accent);
  }
  .poster img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  .dur,
  .star {
    position: absolute;
    bottom: 6px;
    background: rgba(7, 8, 13, 0.7);
    border-radius: var(--radius);
    padding: 1px 7px;
    font-size: 12px;
  }
  .dur {
    right: 6px;
  }
  .star {
    left: 6px;
    color: var(--accent);
  }
  .name {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>

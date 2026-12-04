<script lang="ts">
  // Editable metadata for one clip. Each field saves on its own when it loses
  // focus or changes; the core then reports the change and the views refresh.

  import { untrack } from 'svelte';
  import { api, type ClipDetail } from './api';
  import ChipInput from './ChipInput.svelte';
  import { store } from './store.svelte';

  let { clip }: { clip: ClipDetail } = $props();

  let name = $state('');
  let game = $state('');
  let notes = $state('');
  let people = $state<string[]>([]);
  let tags = $state<string[]>([]);
  let error = $state('');
  let note = $state('');
  let renaming = $state(false);
  let nameBox = $state<HTMLInputElement>();

  // Show another clip's values when the clip changes. For the same clip,
  // take newly saved values only in fields the user has not edited, so a
  // refresh while typing never wipes what was typed.
  let shown: { id: number; name: string; game: string; notes: string; people: string[]; tags: string[] } | null = null;
  const same = (a: string[], b: string[]) => a.length === b.length && a.every((x, i) => x === b[i]);
  $effect(() => {
    const next = {
      id: clip.id,
      name: clip.name,
      game: clip.game,
      notes: clip.notes,
      people: clip.people,
      tags: clip.tags,
    };
    untrack(() => {
      const prev = shown?.id === next.id ? shown : null;
      if (!prev || name === prev.name) name = next.name;
      if (!prev || game === prev.game) game = next.game;
      if (!prev || notes === prev.notes) notes = next.notes;
      if (!prev || same(people, prev.people)) people = next.people;
      if (!prev || same(tags, prev.tags)) tags = next.tags;
      if (!prev) error = '';
      shown = next;
    });
  });
  // A new clip starts with its name shown, not in edit mode.
  $effect(() => {
    void clip.id;
    renaming = false;
    note = '';
  });

  async function save(f: () => Promise<unknown>) {
    try {
      const res = (await f()) as { fileNote?: string | null } | undefined;
      note = res?.fileNote ? `Saved. ${res.fileNote.charAt(0).toUpperCase()}${res.fileNote.slice(1)}.` : '';
      error = '';
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    }
  }

  const id = $derived(clip.id);

  function startRename() {
    renaming = true;
    name = clip.name;
    requestAnimationFrame(() => nameBox?.select());
  }
  function saveName() {
    if (!renaming) return;
    renaming = false;
    if (name.trim() && name !== clip.name) void save(() => api.updateClip(id, { name }));
    else name = clip.name;
  }
  function nameKey(e: KeyboardEvent) {
    if (e.key === 'Enter') saveName();
    else if (e.key === 'Escape') {
      e.stopPropagation();
      name = clip.name;
      renaming = false;
    }
  }
  function saveGame() {
    if (game.trim() && game !== clip.game) void save(() => api.updateClip(id, { game }));
    else game = clip.game;
  }
  function saveNotes() {
    if (notes !== clip.notes) void save(() => api.updateClip(id, { notes }));
  }
  function setPeople(v: string[]) {
    people = v;
    void save(() => api.setClipPeople(id, v));
  }
  function setTags(v: string[]) {
    tags = v;
    void save(() => api.setClipTags(id, v));
  }
  const toggleFavourite = () => save(() => api.updateClip(id, { favourite: !clip.favourite }));

  const enterBlurs = (e: KeyboardEvent) => {
    if (e.key === 'Enter') (e.currentTarget as HTMLElement).blur();
  };

  const personNames = $derived(store.people.map((p) => p.name));
  const tagNames = $derived(store.tags.map((t) => t.name));
  const gameNames = $derived(store.games.map((g) => g.name));
</script>

<div class="editor">
  <div class="row">
    {#if renaming}
      <input
        class="dname"
        bind:this={nameBox}
        bind:value={name}
        onblur={saveName}
        onkeydown={nameKey}
        aria-label="Clip name"
      />
    {:else}
      <h2 class="dname shown" title="Rename" ondblclick={startRename}>{clip.name}</h2>
      <button class="rename" onclick={startRename} title="Rename the clip and its file">Rename</button>
    {/if}
    <button
      class="fav"
      class:on={clip.favourite}
      onclick={toggleFavourite}
      aria-pressed={clip.favourite}
      title={clip.favourite ? 'Remove from favourites' : 'Add to favourites'}
    >
      {clip.favourite ? '★' : '☆'}
    </button>
  </div>

  <label class="field">
    <span class="heading">Game</span>
    <input bind:value={game} list="bb-games" onblur={saveGame} onkeydown={enterBlurs} />
    <datalist id="bb-games">
      {#each gameNames as g (g)}<option value={g}></option>{/each}
    </datalist>
  </label>

  <div class="field">
    <span class="heading">People</span>
    <ChipInput
      values={people}
      suggestions={personNames}
      label="Add person"
      placeholder="Add person…"
      onchange={setPeople}
    />
  </div>

  <div class="field">
    <span class="heading">Tags</span>
    <ChipInput values={tags} suggestions={tagNames} label="Add tag" placeholder="Add tag…" onchange={setTags} />
  </div>

  <label class="field">
    <span class="heading">Notes</span>
    <textarea bind:value={notes} onblur={saveNotes} rows="3" placeholder="Anything worth remembering"></textarea>
  </label>

  {#if error}
    <div class="error mono">{error}</div>
  {:else if note}
    <div class="note">{note}</div>
  {/if}
</div>

<style>
  .editor {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .row {
    display: flex;
    align-items: flex-start;
    gap: 6px;
  }
  .heading {
    color: var(--muted);
    font-size: 12px;
    font-weight: 600;
    letter-spacing: 0.8px;
    text-transform: uppercase;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  input,
  textarea {
    background: transparent;
    border: 1px solid transparent;
    border-radius: var(--radius);
    padding: 3px 6px;
    margin: 0 -6px;
    font: inherit;
    font-size: 13px;
    color: var(--text);
  }
  input:hover,
  textarea:hover {
    border-color: var(--line);
  }
  input:focus,
  textarea:focus {
    outline: 0;
    border-color: var(--line-strong);
    background: var(--raised);
  }
  textarea {
    resize: vertical;
    min-height: 54px;
    border-color: var(--line);
  }
  .dname {
    flex: 1;
    min-width: 0;
    font-size: 18px;
    font-weight: 700;
  }
  .dname.shown {
    margin: 0;
    padding: 3px 0;
    line-height: 1.25;
    overflow-wrap: anywhere;
    cursor: text;
  }
  .rename {
    align-self: flex-start;
    margin-top: 3px;
    font-size: 12px;
    padding: 2px 8px;
    color: var(--muted);
  }
  .note {
    color: var(--muted);
    font-size: 12px;
  }
  .fav {
    border: 0;
    background: none;
    font-size: 18px;
    padding: 0 4px;
    color: var(--muted);
  }
  .fav.on {
    color: var(--accent);
  }
  .error {
    padding: 6px 10px;
    border: 1px solid var(--bad);
    border-radius: var(--radius);
    color: var(--bad);
    font-size: 12px;
  }
</style>

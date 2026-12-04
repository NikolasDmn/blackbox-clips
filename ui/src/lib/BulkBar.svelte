<script lang="ts">
  // Actions for several selected clips at once.

  import { api } from './api';
  import Confirm from './Confirm.svelte';
  import { removeNote } from './format';
  import { store } from './store.svelte';

  let {
    ids,
    onclear,
    removing = $bindable(false),
  }: { ids: number[]; onclear: () => void; removing?: boolean } = $props();

  type Field = 'tag' | 'person' | 'untag' | 'unperson' | 'game';
  let field = $state<Field | null>(null);
  let value = $state('');
  let message = $state('');
  let busy = $state(false);

  const LABEL: Record<Field, string> = {
    tag: 'Tag to add',
    person: 'Person to add',
    untag: 'Tag to remove',
    unperson: 'Person to remove',
    game: 'Move to game',
  };
  // Names on the picked clips, for the remove fields.
  const picked = $derived(store.clips.filter((c) => ids.includes(c.id)));
  const onPicked = (key: 'tags' | 'people') => [...new Set(picked.flatMap((c) => c[key]))].sort();
  const options = $derived(
    field === 'tag'
      ? store.tags.map((t) => t.name)
      : field === 'person'
        ? store.people.map((p) => p.name)
        : field === 'untag'
          ? onPicked('tags')
          : field === 'unperson'
            ? onPicked('people')
            : store.games.map((g) => g.name),
  );
  const allFavourite = $derived(ids.every((id) => store.clips.find((c) => c.id === id)?.favourite));

  async function run(f: () => Promise<string>) {
    busy = true;
    try {
      message = await f();
    } catch (e) {
      message = e instanceof Error ? e.message : String(e);
    } finally {
      busy = false;
    }
  }

  function open(f: Field) {
    field = field === f ? null : f;
    value = '';
    message = '';
  }

  const n = $derived(`${ids.length} clip${ids.length === 1 ? '' : 's'}`);

  function apply(e: Event) {
    e.preventDefault();
    const v = value.trim();
    if (!v || !field) return;
    const f = field;
    void run(async () => {
      if (f === 'tag') await api.bulkUpdate(ids, { addTags: [v] });
      if (f === 'person') await api.bulkUpdate(ids, { addPeople: [v] });
      if (f === 'untag') await api.bulkUpdate(ids, { removeTags: [v.replace(/^#/, '')] });
      if (f === 'unperson') await api.bulkUpdate(ids, { removePeople: [v] });
      if (f === 'game') {
        const r = await api.bulkUpdate(ids, { game: v });
        field = null;
        return r.filesKept
          ? `Moved. ${r.filesKept} file${r.filesKept === 1 ? ' is' : 's are'} in use and kept the old folder.`
          : `Moved ${n} to ${v}.`;
      }
      field = null;
      if (f === 'untag') return `Removed #${v.replace(/^#/, '')} from ${n}.`;
      if (f === 'unperson') return `Removed ${v} from ${n}.`;
      return f === 'tag' ? `Tagged ${n} #${v}.` : `Added ${v} to ${n}.`;
    });
  }

  const favourite = () =>
    run(async () => {
      await api.bulkUpdate(ids, { favourite: !allFavourite });
      return allFavourite ? `Removed ${n} from favourites.` : `Added ${n} to favourites.`;
    });

  const remove = () =>
    run(async () => {
      const r = await api.bulkRemove(ids);
      removing = false;
      onclear();
      return r.kept.length
        ? `Removed ${r.removed}. ${r.kept.length} still ha${r.kept.length === 1 ? 's' : 've'} jobs running and stayed.`
        : `Removed ${r.removed} clip${r.removed === 1 ? '' : 's'}.`;
    });
</script>

<div class="bulk">
  <span class="count">{n} selected</span>
  <button class="small" class:on={field === 'tag'} onclick={() => open('tag')} disabled={busy}>Add tag</button>
  <button class="small" class:on={field === 'person'} onclick={() => open('person')} disabled={busy}>Add person</button>
  <button class="small" class:on={field === 'untag'} onclick={() => open('untag')} disabled={busy}>Remove tag</button>
  <button class="small" class:on={field === 'unperson'} onclick={() => open('unperson')} disabled={busy}>
    Remove person
  </button>
  <button class="small" class:on={field === 'game'} onclick={() => open('game')} disabled={busy}>Set game</button>
  <button class="small" onclick={favourite} disabled={busy}>{allFavourite ? 'Unfavourite' : 'Favourite'}</button>
  <button class="small" onclick={() => (removing = true)} disabled={busy}>Remove…</button>
  <div class="grow"></div>
  {#if message}<span class="message">{message}</span>{/if}
  <button class="small" onclick={onclear}>Clear selection</button>
</div>
{#if field}
  <form class="bulk field" onsubmit={apply}>
    <label>
      {LABEL[field]}
      <!-- svelte-ignore a11y_autofocus -->
      <input bind:value list="bb-bulk-options" autofocus />
    </label>
    <datalist id="bb-bulk-options">
      {#each options as o (o)}<option value={o}></option>{/each}
    </datalist>
    <button class="small primary" type="submit" disabled={busy || !value.trim()}>Apply to {n}</button>
    <button class="small" type="button" onclick={() => (field = null)}>Cancel</button>
  </form>
{/if}

{#if removing}
  <Confirm
    title="Remove clips"
    action="Remove {n}"
    danger
    {busy}
    onconfirm={remove}
    oncancel={() => (removing = false)}
  >
    <p>{n} leave the library.</p>
    <p>{removeNote(ids.length)}</p>
  </Confirm>
{/if}

<style>
  .bulk {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
    padding: 6px 10px;
    border: 1px solid var(--accent);
    border-radius: var(--radius);
    background: rgba(111, 211, 180, 0.06);
    font-size: 13px;
  }
  .small {
    padding: 2px 9px;
    font-size: 12px;
  }
  .field {
    border-color: var(--line-strong);
    background: var(--panel);
  }
  .count {
    font-weight: 600;
  }
  .grow {
    flex: 1;
  }
  .message {
    color: var(--muted);
  }
  .on {
    border-color: var(--accent);
  }
  label {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  input {
    background: var(--raised);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius);
    padding: 3px 8px;
    min-width: 200px;
  }
  p {
    margin: 0 0 8px;
  }
</style>

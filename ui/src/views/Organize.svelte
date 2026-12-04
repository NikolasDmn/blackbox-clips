<script lang="ts">
  // Rename, merge and delete people and tags, and rename or merge games.
  // Removing a person or tag only unlinks it from clips. Renaming or merging
  // a game moves its clips' files to the folder with the new name.

  import { api, type Game, type Person, type Tag } from '../lib/api';
  import Confirm from '../lib/Confirm.svelte';
  import Header from '../lib/Header.svelte';
  import { store } from '../lib/store.svelte';

  let message = $state('');
  let confirming = $state<string | null>(null);
  let newPerson = $state('');
  let newTag = $state('');

  async function run(f: () => Promise<unknown>, done = '') {
    try {
      await f();
      if (done) message = done;
    } catch (e) {
      message = e instanceof Error ? e.message : String(e);
    } finally {
      confirming = null;
      void store.refreshLibrary();
    }
  }

  const splitAliases = (s: string) =>
    s
      .split(',')
      .map((a) => a.trim())
      .filter(Boolean);

  function renamePerson(p: Person, e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    if (input.value.trim() && input.value !== p.name) void run(() => api.updatePerson(p.id, { name: input.value }));
    else input.value = p.name;
  }

  function setAliases(p: Person, e: Event) {
    const v = splitAliases((e.currentTarget as HTMLInputElement).value);
    if (v.join(',') !== p.aliases.join(',')) void run(() => api.updatePerson(p.id, { aliases: v }));
  }

  // Merging can't be undone, so each one asks first.
  let merging = $state<{ title: string; body: string; go: () => void } | null>(null);

  function mergePerson(p: Person, e: Event) {
    const select = e.currentTarget as HTMLSelectElement;
    const into = Number(select.value);
    select.value = '';
    const target = store.people.find((x) => x.id === into);
    if (target)
      merging = {
        title: 'Merge people',
        body: `${p.name} becomes ${target.name} on ${clips(p.count)}, and “${p.name}” is kept as an alias. This can't be undone.`,
        go: () => void run(() => api.mergePerson(p.id, into), `Merged ${p.name} into ${target.name}.`),
      };
  }

  function renameTag(t: Tag, e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    if (input.value.trim() && input.value !== t.name) void run(() => api.renameTag(t.id, input.value));
    else input.value = t.name;
  }

  function mergeTag(t: Tag, e: Event) {
    const select = e.currentTarget as HTMLSelectElement;
    const into = Number(select.value);
    select.value = '';
    const target = store.tags.find((x) => x.id === into);
    if (target)
      merging = {
        title: 'Merge tags',
        body: `#${t.name} becomes #${target.name} on ${clips(t.count)}, and #${t.name} is deleted. This can't be undone.`,
        go: () => void run(() => api.mergeTag(t.id, into), `Merged ${t.name} into ${target.name}.`),
      };
  }

  const moved = (r: { clips: number; filesKept: number }) =>
    r.filesKept ? ` ${r.filesKept} file${r.filesKept === 1 ? ' was' : 's were'} in use and kept the old folder.` : '';

  function renameGame(g: Game, e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const name = input.value;
    if (name.trim() && name !== g.name)
      void run(async () => {
        const r = await api.renameGame(g.id, name);
        message = `Renamed ${g.name} to ${name.trim()}.${moved(r)}`;
      }).then(() => (input.value = store.games.find((x) => x.id === g.id)?.name ?? input.value));
    else input.value = g.name;
  }

  function mergeGame(g: Game, e: Event) {
    const select = e.currentTarget as HTMLSelectElement;
    const into = Number(select.value);
    select.value = '';
    const target = store.games.find((x) => x.id === into);
    if (target)
      merging = {
        title: 'Merge games',
        body: `${clips(g.count)} move from ${g.name} to ${target.name}, and their files move to the ${target.name} folder. ${g.name} is removed. This can't be undone.`,
        go: () =>
          void run(async () => {
            const r = await api.mergeGame(g.id, into);
            message = `Moved ${clips(r.clips)} from ${g.name} to ${target.name}.${moved(r)}`;
          }),
      };
  }

  // Enter saves; Escape puts the old name back before leaving the field.
  const enterBlurs = (e: KeyboardEvent, saved: string) => {
    const input = e.currentTarget as HTMLInputElement;
    if (e.key === 'Escape') {
      input.value = saved;
      input.blur();
    } else if (e.key === 'Enter') input.blur();
  };

  const clips = (n: number) => `${n} clip${n === 1 ? '' : 's'}`;
</script>

<div class="app">
  <Header back />

  <div class="body">
    <div class="top">
      <h1>People, tags and games</h1>
      {#if message}<span class="message mono">{message}</span>{/if}
    </div>

    <div class="cols">
      <section class="panel">
        <span class="title">People</span>
        <div class="scroll">
          <form
            class="add"
            onsubmit={(e) => {
              e.preventDefault();
              const n = newPerson;
              if (n.trim()) void run(() => api.createPerson(n)).then(() => (newPerson = ''));
            }}
          >
            <input type="text" bind:value={newPerson} placeholder="New person" aria-label="New person" />
            <button type="submit" disabled={!newPerson.trim()}>Add</button>
          </form>
          <table>
            <thead>
              <tr><th>Name</th><th>Aliases</th><th class="num">Clips</th><th>Merge into</th><th></th></tr>
            </thead>
            <tbody>
              {#each store.people as p (p.id)}
                <tr>
                  <td>
                    <input
                      value={p.name}
                      aria-label="Name"
                      onblur={(e) => renamePerson(p, e)}
                      onkeydown={(e) => enterBlurs(e, p.name)}
                    />
                  </td>
                  <td>
                    <input
                      value={p.aliases.join(', ')}
                      placeholder="none"
                      aria-label="Aliases for {p.name}"
                      onblur={(e) => setAliases(p, e)}
                      onkeydown={(e) => enterBlurs(e, p.aliases.join(', '))}
                    />
                  </td>
                  <td class="num mono small">{p.count}</td>
                  <td>
                    <select aria-label="Merge {p.name} into" onchange={(e) => mergePerson(p, e)}>
                      <option value="">–</option>
                      {#each store.people.filter((x) => x.id !== p.id) as x (x.id)}
                        <option value={x.id}>{x.name}</option>
                      {/each}
                    </select>
                  </td>
                  <td class="end">
                    {#if confirming === `p${p.id}`}
                      <span class="small muted">Remove from {clips(p.count)}?</span>
                      <button
                        class="small danger"
                        onclick={() => run(() => api.deletePerson(p.id), `Deleted ${p.name}.`)}
                      >
                        Delete
                      </button>
                      <button class="small" onclick={() => (confirming = null)}>Keep</button>
                    {:else}
                      <button class="small" onclick={() => (confirming = `p${p.id}`)}>Delete</button>
                    {/if}
                  </td>
                </tr>
              {:else}
                <tr><td colspan="5" class="muted empty">No people yet.</td></tr>
              {/each}
            </tbody>
          </table>
          <p class="muted small">
            Aliases are other names for the same person, separated by commas. Merging keeps the merged name as an alias.
          </p>
        </div>
      </section>

      <div class="stack">
        <section class="panel">
          <span class="title">Tags</span>
          <div class="scroll">
            <form
              class="add"
              onsubmit={(e) => {
                e.preventDefault();
                const n = newTag;
                if (n.trim()) void run(() => api.createTag(n)).then(() => (newTag = ''));
              }}
            >
              <input type="text" bind:value={newTag} placeholder="New tag" aria-label="New tag" />
              <button type="submit" disabled={!newTag.trim()}>Add</button>
            </form>
            <table>
              <thead>
                <tr><th>Name</th><th class="num">Clips</th><th>Merge into</th><th></th></tr>
              </thead>
              <tbody>
                {#each store.tags as t (t.id)}
                  <tr>
                    <td>
                      <input
                        value={t.name}
                        aria-label="Tag name"
                        onblur={(e) => renameTag(t, e)}
                        onkeydown={(e) => enterBlurs(e, t.name)}
                      />
                    </td>
                    <td class="num mono small">{t.count}</td>
                    <td>
                      <select aria-label="Merge {t.name} into" onchange={(e) => mergeTag(t, e)}>
                        <option value="">–</option>
                        {#each store.tags.filter((x) => x.id !== t.id) as x (x.id)}
                          <option value={x.id}>{x.name}</option>
                        {/each}
                      </select>
                    </td>
                    <td class="end">
                      {#if confirming === `t${t.id}`}
                        <span class="small muted">Remove from {clips(t.count)}?</span>
                        <button
                          class="small danger"
                          onclick={() => run(() => api.deleteTag(t.id), `Deleted ${t.name}.`)}
                        >
                          Delete
                        </button>
                        <button class="small" onclick={() => (confirming = null)}>Keep</button>
                      {:else}
                        <button class="small" onclick={() => (confirming = `t${t.id}`)}>Delete</button>
                      {/if}
                    </td>
                  </tr>
                {:else}
                  <tr><td colspan="4" class="muted empty">No tags yet. Add one here or on a clip.</td></tr>
                {/each}
              </tbody>
            </table>
          </div>
        </section>
        <section class="panel">
          <span class="title">Games</span>
          <div class="scroll">
            <table>
              <thead>
                <tr><th>Name</th><th class="num">Clips</th><th>Merge into</th></tr>
              </thead>
              <tbody>
                {#each store.games as g (g.id)}
                  <tr>
                    <td>
                      <input
                        value={g.name}
                        aria-label="Game name"
                        onblur={(e) => renameGame(g, e)}
                        onkeydown={(e) => enterBlurs(e, g.name)}
                      />
                    </td>
                    <td class="num mono small">{g.count}</td>
                    <td>
                      <select aria-label="Merge {g.name} into" onchange={(e) => mergeGame(g, e)}>
                        <option value="">–</option>
                        {#each store.games.filter((x) => x.id !== g.id) as x (x.id)}
                          <option value={x.id}>{x.name}</option>
                        {/each}
                      </select>
                    </td>
                  </tr>
                {:else}
                  <tr><td colspan="3" class="muted empty">Games appear here once a clip is imported.</td></tr>
                {/each}
              </tbody>
            </table>
            <p class="muted small">Renaming or merging a game moves its clips' files to the matching library folder.</p>
          </div>
        </section>
      </div>
    </div>
  </div>
</div>

{#if merging}
  {@const m = merging}
  <Confirm
    title={m.title}
    action="Merge"
    danger
    onconfirm={() => {
      merging = null;
      m.go();
    }}
    oncancel={() => (merging = null)}
  >
    <p>{m.body}</p>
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
  h1 {
    margin: 0;
    font-size: 22px;
  }
  .message {
    font-size: 12px;
    color: var(--muted);
  }
  .cols {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 3fr 2fr;
    gap: 16px;
  }
  .panel {
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .stack {
    min-height: 0;
    display: grid;
    grid-template-rows: 1fr 1fr;
    gap: 16px;
  }
  .add {
    display: flex;
    gap: 8px;
    margin-bottom: 8px;
  }
  .add input {
    flex: 1;
    max-width: 280px;
    background: var(--raised);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius);
    padding: 4px 8px;
    font-size: 13px;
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
    padding: 4px 8px;
    border-bottom: 1px solid var(--line);
  }
  td input {
    width: 100%;
    background: transparent;
    border: 1px solid transparent;
    border-radius: var(--radius);
    padding: 3px 6px;
    font-size: 13px;
  }
  td input:hover {
    border-color: var(--line);
  }
  td input:focus {
    outline: 0;
    border-color: var(--line-strong);
    background: var(--raised);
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

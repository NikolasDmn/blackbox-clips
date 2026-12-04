<script lang="ts">
  // Export presets in Settings. The shipped ones are fixed; Duplicate makes
  // an editable copy, and copies can be edited or deleted.

  import { onMount } from 'svelte';
  import { api, type Preset } from './api';

  type Draft = {
    id: number | null;
    name: string;
    height: string;
    fps: string;
    limit: string;
    video: string;
    audio: string;
  };

  let presets = $state<Preset[]>([]);
  let editing = $state<Draft | null>(null);
  let deleting = $state<number | null>(null);
  let error = $state('');

  const HEIGHTS = ['', '2160', '1440', '1080', '720', '480', '360'];
  const AUDIO = ['', '96', '128', '160', '192', '256', '320'];

  async function load() {
    try {
      presets = await api.presets();
    } catch (e) {
      error = (e as Error).message;
    }
  }
  onMount(load);

  const res = (h: number | null) => (h === null ? 'source' : `${h}p`);
  const str = (n: number | null) => (n === null ? '' : String(n));
  const num = (s: string) => (s.trim() === '' ? null : Number(s));

  function freeName(base: string) {
    const taken = new Set(presets.map((p) => p.name.toLowerCase()));
    for (let i = 1; ; i++) {
      const n = i === 1 ? `${base} copy` : `${base} copy ${i}`;
      if (!taken.has(n.toLowerCase())) return n;
    }
  }

  function startEdit(p: Preset, copy: boolean) {
    error = '';
    editing = {
      id: copy ? null : p.id,
      name: copy ? freeName(p.name) : p.name,
      height: str(p.height),
      fps: str(p.fps),
      limit: str(p.sizeLimitMb),
      video: str(p.videoKbps),
      audio: str(p.audioKbps),
    };
  }

  async function save() {
    if (!editing) return;
    const d = editing;
    const body = {
      name: d.name,
      height: num(d.height),
      fps: num(d.fps),
      sizeLimitMb: num(d.limit),
      videoKbps: num(d.video),
      audioKbps: num(d.audio),
    };
    if (Object.values(body).some((v) => typeof v === 'number' && Number.isNaN(v))) {
      error = 'Use plain numbers, or leave a box empty.';
      return;
    }
    try {
      if (d.id === null) await api.createPreset(body);
      else await api.updatePreset(d.id, body);
      editing = null;
      error = '';
      await load();
    } catch (e) {
      error = (e as Error).message;
    }
  }

  async function remove(id: number) {
    try {
      await api.deletePreset(id);
      deleting = null;
      await load();
    } catch (e) {
      error = (e as Error).message;
    }
  }
</script>

<table class="presets">
  <thead>
    <tr>
      <th>Preset</th><th>Resolution</th><th>Frame rate</th><th>Size limit</th><th>Video</th><th>Audio</th><th></th>
    </tr>
  </thead>
  <tbody>
    {#each presets as p (p.id)}
      <tr>
        <td>{p.name}</td>
        <td class="mono">{res(p.height)}</td>
        <td class="mono">{p.fps ?? 'source'}</td>
        <td class="mono">{p.sizeLimitMb === null ? 'none' : `${p.sizeLimitMb} MB`}</td>
        <td class="mono">
          {p.videoKbps === null ? (p.sizeLimitMb ? 'auto' : 'source') : `${p.videoKbps / 1000} Mbps`}
        </td>
        <td class="mono">{p.audioKbps === null ? 'copy' : `${p.audioKbps} kbps`}</td>
        <td class="end">
          <button class="small" onclick={() => startEdit(p, true)}>Duplicate</button>
          {#if !p.builtin}
            <button class="small" onclick={() => startEdit(p, false)}>Edit</button>
            {#if deleting === p.id}
              <button class="small danger" onclick={() => remove(p.id)}>Delete</button>
              <button class="small" onclick={() => (deleting = null)}>Keep</button>
            {:else}
              <button class="small" onclick={() => (deleting = p.id)}>Delete</button>
            {/if}
          {/if}
        </td>
      </tr>
    {/each}
  </tbody>
</table>

{#if editing}
  <div class="edit">
    <span class="heading">{editing.id === null ? 'New preset' : 'Edit preset'}</span>
    <div class="fields">
      <label>Name <input type="text" bind:value={editing.name} maxlength="60" /></label>
      <label>
        Resolution
        <select bind:value={editing.height}>
          {#each HEIGHTS as h (h)}<option value={h}>{h ? `${h}p` : 'Source'}</option>{/each}
        </select>
      </label>
      <label>Frame rate <input type="text" class="mono" bind:value={editing.fps} placeholder="source" /></label>
      <label>Size limit, MB <input type="text" class="mono" bind:value={editing.limit} placeholder="none" /></label>
      <label>Video, kbps <input type="text" class="mono" bind:value={editing.video} placeholder="auto" /></label>
      <label>
        Audio
        <select bind:value={editing.audio}>
          {#each AUDIO as a (a)}<option value={a}>{a ? `${a} kbps` : 'Copy'}</option>{/each}
        </select>
      </label>
    </div>
    <div class="row">
      <span class="muted small">
        Leave a box empty to keep the source's value. With a size limit, the video bitrate is worked out.
      </span>
      <div class="grow"></div>
      <button onclick={() => ((editing = null), (error = ''))}>Cancel</button>
      <button class="primary" onclick={save} disabled={!editing.name.trim()}>Save preset</button>
    </div>
  </div>
{/if}
{#if error}<p class="error small">{error}</p>{/if}

<style>
  .presets {
    border-collapse: collapse;
    font-size: 12px;
  }
  .presets th {
    text-align: left;
    color: var(--muted);
    font-weight: 500;
    padding: 4px 12px 4px 0;
    border-bottom: 1px solid var(--line);
  }
  .presets td {
    padding: 5px 12px 5px 0;
    border-bottom: 1px solid var(--line);
  }
  .end {
    white-space: nowrap;
  }
  .end > * + * {
    margin-left: 4px;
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
  .edit {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px;
    border: 1px solid var(--line-strong);
    border-radius: var(--radius);
  }
  .heading {
    font-size: 12px;
    color: var(--muted);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  .fields {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(160px, 1fr));
    gap: 10px;
  }
  .fields label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12px;
    color: var(--muted);
  }
  .fields input,
  .fields select {
    background: var(--raised);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius);
    padding: 4px 8px;
    font-size: 13px;
    color: var(--text);
  }
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .grow {
    flex: 1;
  }
  .muted {
    color: var(--muted);
  }
  .error {
    color: var(--bad);
    margin: 0;
  }
</style>

<script lang="ts">
  // Export the clip's saved cuts and mix. The core works out sizes and the
  // quality warning; this only collects choices and shows the result.

  import { onMount } from 'svelte';
  import { api, type TrackMix, type ClipDetail, type ExportEstimate, type ExportSettings, type Preset } from './api';
  import { escapeLayer } from './escape';
  import { bytes } from './format';
  import { store } from './store.svelte';
  import { timecode } from './segments';

  let {
    clip,
    segmentCount,
    mix,
    onclose,
    ondone,
  }: {
    clip: ClipDetail;
    segmentCount: number;
    /** The player's current mix; the export uses it as heard. */
    mix: TrackMix[];
    onclose: () => void;
    ondone: (msg: string) => void;
  } = $props();

  let presets = $state<Preset[]>([]);
  let presetId = $state<number | null>(null);
  let settings = $state<ExportSettings>({
    output: 'separate',
    mode: 'fast',
    mixdown: false,
    keepMuted: false,
    height: null,
    fps: null,
    sizeLimitMb: null,
    videoKbps: null,
    audioKbps: 160,
  });
  let estimate = $state<ExportEstimate | null>(null);
  /** Empty uses the clip name. */
  let fileName = $state('');
  const sep = $derived(store.library?.root.includes('\\') ? '\\' : '/');
  const destination = $derived(
    store.library ? [store.library.root, 'exports', clip.game].join(sep) : `exports${sep}${clip.game}`,
  );
  const shownName = $derived(
    `${fileName.trim() || clip.name}${settings.output === 'separate' && segmentCount > 1 ? ' (1), (2)…' : ''}.mp4`,
  );
  let error = $state('');
  let busy = $state(false);

  $effect(() => escapeLayer(() => onclose()));

  const PRESET_KEY = 'blackbox.exportPreset';

  onMount(async () => {
    try {
      presets = await api.presets();
      let saved: number | null = null;
      try {
        saved = Number(localStorage.getItem(`${PRESET_KEY}.${clip.gameId}`)) || null;
      } catch {
        // Storage can be blocked; fall back to the first preset.
      }
      applyPreset(presets.find((p) => p.id === saved) ?? presets[0]);
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    }
  });

  function applyPreset(p: Preset | undefined) {
    if (!p) return;
    presetId = p.id;
    settings = {
      ...settings,
      // Never scale up: past the source, the source size is the answer.
      height: p.height !== null && clip.height !== null && p.height >= clip.height ? null : p.height,
      fps: p.fps !== null && clip.fps !== null && p.fps >= clip.fps - 0.5 ? null : p.fps,
      sizeLimitMb: p.sizeLimitMb,
      videoKbps: p.videoKbps,
      audioKbps: p.audioKbps ?? 160,
    };
  }

  // Re-estimate whenever a choice changes.
  let timer: ReturnType<typeof setTimeout> | undefined;
  let seq = 0;
  let lastAsked = '';
  $effect(() => {
    const s = { ...$state.snapshot(settings), mix: $state.snapshot(mix) };
    // A new mix array with the same values is not a change; restarting the
    // timer for it could keep the estimate from ever being asked for.
    const key = JSON.stringify(s);
    if (key === lastAsked) return;
    lastAsked = key;
    clearTimeout(timer);
    timer = setTimeout(async () => {
      const mine = ++seq;
      try {
        const e = await api.estimateExport(clip.id, s);
        if (mine === seq) {
          estimate = e;
          error = '';
        }
      } catch (e) {
        if (mine === seq) error = e instanceof Error ? e.message : String(e);
      }
    }, 120);
  });

  const num = (v: string) => (v.trim() === '' ? null : Number(v));

  async function run() {
    busy = true;
    try {
      const { queued } = await api.startExport(clip.id, {
        ...$state.snapshot(settings),
        mix: $state.snapshot(mix),
        name: fileName.trim() || undefined,
      });
      try {
        if (presetId !== null) localStorage.setItem(`${PRESET_KEY}.${clip.gameId}`, String(presetId));
      } catch {
        // Not remembering the preset is fine.
      }
      ondone(`${queued} export${queued === 1 ? '' : 's'} queued. Progress is in Jobs.`);
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    } finally {
      busy = false;
    }
  }

  const warning = $derived(store.settings?.sizeWarnings === false ? null : (estimate?.warning ?? null));
  const mutedCount = $derived(mix.filter((t) => t.muted).length);
  const mb = (n: number) => `${n.toFixed(1)} MB`;
</script>

<div class="backdrop" role="presentation" onclick={(e) => e.target === e.currentTarget && onclose()}>
  <div class="panel dialog" role="dialog" aria-label="Export">
    <span class="title">Export</span>
    <div class="cols">
      <div class="form">
        <label class="fname">
          <span>File name</span>
          <input type="text" bind:value={fileName} placeholder={clip.name} maxlength="120" aria-label="File name" />
        </label>
        {#if segmentCount > 1}
          <fieldset>
            <legend>Segments</legend>
            <label><input type="radio" bind:group={settings.output} value="separate" /> A file per segment</label>
            <label><input type="radio" bind:group={settings.output} value="joined" /> Joined into one file</label>
          </fieldset>
        {/if}
        <fieldset>
          <legend>Cut</legend>
          <label><input type="radio" bind:group={settings.mode} value="fast" /> Fast (copies the video)</label>
          <label><input type="radio" bind:group={settings.mode} value="accurate" /> Frame-accurate (re-encodes)</label>
        </fieldset>
        <fieldset>
          <legend>Audio</legend>
          <label><input type="radio" bind:group={settings.mixdown} value={false} /> Keep tracks separate</label>
          <label><input type="radio" bind:group={settings.mixdown} value={true} /> Squash tracks into one</label>
          <p class="muted small hint">Uses each track's volume, mute and solo as set in the player right now.</p>
          {#if mutedCount > 0}
            <label class="muted small">
              <input type="checkbox" bind:checked={settings.keepMuted} /> Keep {mutedCount} muted track{mutedCount === 1
                ? ''
                : 's'} as silence
            </label>
          {/if}
        </fieldset>

        <fieldset>
          <legend>Preset</legend>
          <div class="presets">
            {#each presets as p (p.id)}
              <button class="chip" class:on={presetId === p.id} onclick={() => applyPreset(p)}>{p.name}</button>
            {/each}
          </div>
          <div class="grid">
            <label for="ex-h">Resolution</label>
            <select
              id="ex-h"
              value={settings.height ?? ''}
              onchange={(e) => {
                settings.height = num(e.currentTarget.value);
                presetId = null;
              }}
            >
              <option value="">Source{clip.height ? ` (${clip.height}p)` : ''}</option>
              {#each [1080, 720, 480, 360] as h (h)}
                <option value={h} disabled={clip.height !== null && h >= clip.height}>{h}p</option>
              {/each}
            </select>
            <label for="ex-fps">Frame rate</label>
            <select
              id="ex-fps"
              value={settings.fps ?? ''}
              onchange={(e) => {
                settings.fps = num(e.currentTarget.value);
                presetId = null;
              }}
            >
              <option value="">Source{clip.fps ? ` (${Math.round(clip.fps)})` : ''}</option>
              {#each [60, 30] as f (f)}
                <option value={f}>{f}</option>
              {/each}
            </select>
            <label for="ex-limit">Size limit</label>
            <span class="unit">
              <input
                id="ex-limit"
                type="number"
                min="1"
                step="1"
                placeholder="none"
                value={settings.sizeLimitMb ?? ''}
                oninput={(e) => {
                  settings.sizeLimitMb = num(e.currentTarget.value);
                  presetId = null;
                }}
              /> MB
            </span>
            <label for="ex-vk">Video bitrate</label>
            <span class="unit">
              <input
                id="ex-vk"
                type="number"
                min="100"
                step="100"
                placeholder={settings.sizeLimitMb ? 'from limit' : 'auto'}
                disabled={settings.sizeLimitMb !== null}
                value={settings.videoKbps ?? ''}
                oninput={(e) => {
                  settings.videoKbps = num(e.currentTarget.value);
                  presetId = null;
                }}
              /> kbps
            </span>
            <label for="ex-ak">Audio bitrate</label>
            <select
              id="ex-ak"
              value={settings.audioKbps}
              onchange={(e) => {
                settings.audioKbps = Number(e.currentTarget.value);
                presetId = null;
              }}
            >
              {#each [64, 96, 128, 160, 192, 256] as k (k)}
                <option value={k}>{k} kbps</option>
              {/each}
            </select>
          </div>
        </fieldset>
      </div>

      <div class="result">
        <div class="heading">Result</div>
        {#if estimate}
          <dl class="mono">
            <dt>Files</dt>
            <dd>{estimate.files}</dd>
            <dt>Length</dt>
            <dd>{timecode(estimate.durationMs)}{estimate.files > 1 ? ' (longest)' : ''}</dd>
            <dt>Container</dt>
            <dd>MP4</dd>
            <dt>Video</dt>
            <dd>
              {estimate.video === 'copy' ? 'copied' : 'H.264'}
              {estimate.height ? ` · ${estimate.height}p` : ''}{estimate.fps
                ? ` · ${Math.round(estimate.fps)} fps`
                : ''}
              {estimate.videoKbps ? ` · ${Math.round(estimate.videoKbps)} kbps` : ''}
            </dd>
            <dt>Audio</dt>
            <dd>
              {estimate.audioTracks === 0
                ? 'none'
                : `${estimate.audioTracks} track${estimate.audioTracks === 1 ? '' : 's'} · AAC ${settings.audioKbps} kbps`}
            </dd>
            <dt>Size</dt>
            <dd>
              {estimate.estimatedBytes !== null
                ? `about ${bytes(estimate.estimatedBytes)}${estimate.files > 1 ? ' each at most' : ''}`
                : 'depends on the picture'}
            </dd>
          </dl>
          {#if estimate.snapsToKeyframe}
            <p class="muted small">
              Fast cuts start at the keyframe before each in-point, so a part can begin a moment early.
            </p>
          {/if}
          {#if warning}
            {@const w = warning}
            <div class="warning">
              <strong>Low quality</strong>
              <p class="small">
                That limit leaves {Math.round(estimate.videoKbps ?? 0)} kbps for video; {Math.round(w.floorKbps)} kbps is
                about the least that looks fine at this size. Ways to fix it:
              </p>
              <ul class="small">
                <li>Keep at most {timecode(w.maxDurationS * 1000)} of the clip.</li>
                {#if w.stepDownHeight}
                  <li>
                    <button class="link" onclick={() => ((settings.height = w.stepDownHeight), (presetId = null))}>
                      Export at {w.stepDownHeight}p
                    </button>
                  </li>
                {/if}
                <li>
                  <button
                    class="link"
                    onclick={() => ((settings.sizeLimitMb = Math.ceil(w.neededMb)), (presetId = null))}
                  >
                    Raise the limit to {mb(Math.ceil(w.neededMb))}
                  </button>
                  <span class="muted">(the app you share to may refuse it)</span>
                </li>
              </ul>
            </div>
          {/if}
        {:else}
          <p class="muted small">Working it out…</p>
        {/if}
        {#if error}<div class="error mono">{error}</div>{/if}
        <div class="grow"></div>
        <p class="muted small dest" title={destination}>
          Saves as <span class="mono">{shownName}</span> in <span class="mono">{destination}</span>
        </p>
        <div class="actions">
          <button onclick={onclose}>Cancel</button>
          <button class="primary" onclick={run} disabled={busy || !estimate}>
            {warning ? 'Export anyway' : 'Export'}
          </button>
        </div>
      </div>
    </div>
  </div>
</div>

<style>
  .fname {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12px;
    color: var(--muted);
  }
  .dest {
    margin: 0 0 10px;
    overflow-wrap: anywhere;
  }
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 50;
    background: rgba(8, 9, 10, 0.72);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 24px;
  }
  .dialog {
    width: min(860px, 100%);
    background: var(--panel);
    padding: 22px 20px 18px;
  }
  .cols {
    max-height: calc(var(--vh, 1vh) * 100 - 110px);
    overflow: auto;
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 24px;
  }
  .form {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  fieldset {
    border: 0;
    padding: 0;
    margin: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  legend,
  .heading {
    color: var(--muted);
    font-size: 12px;
    font-weight: 600;
    letter-spacing: 0.8px;
    text-transform: uppercase;
    padding: 0 0 6px;
  }
  label {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
  }
  input[type='radio'],
  input[type='checkbox'] {
    accent-color: var(--accent);
  }
  .presets {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-bottom: 6px;
  }
  .chip {
    padding: 3px 12px;
    font-size: 13px;
  }
  .chip.on {
    border-color: var(--accent);
    color: #b9ecda;
  }
  .grid {
    display: grid;
    grid-template-columns: 110px 1fr;
    gap: 8px 12px;
    align-items: center;
  }
  .grid label {
    color: var(--muted);
  }
  .unit {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
    color: var(--muted);
  }
  input[type='number'] {
    width: 110px;
  }
  .result {
    display: flex;
    flex-direction: column;
    gap: 10px;
    border-left: 1px solid var(--line);
    padding-left: 24px;
  }
  dl {
    display: grid;
    grid-template-columns: 90px 1fr;
    gap: 6px 10px;
    margin: 0;
    font-size: 12px;
  }
  dt {
    color: var(--muted);
  }
  dd {
    margin: 0;
  }
  .muted {
    color: var(--muted);
  }
  .small {
    font-size: 12px;
  }
  p {
    margin: 0;
  }
  .warning {
    border: 1px solid var(--warn);
    border-radius: var(--radius);
    padding: 10px 12px;
    color: var(--text);
  }
  .warning strong {
    color: var(--warn);
    font-size: 13px;
  }
  .warning p {
    margin: 6px 0;
  }
  .warning ul {
    margin: 0;
    padding-left: 18px;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .link {
    border: 0;
    background: none;
    padding: 0;
    color: var(--accent);
    font-size: 12px;
    text-decoration: underline;
  }
  .error {
    padding: 6px 10px;
    border: 1px solid var(--bad);
    border-radius: var(--radius);
    color: var(--bad);
    font-size: 12px;
  }
  .hint {
    margin: 0 0 0 22px;
  }
  .grow {
    flex: 1;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
</style>

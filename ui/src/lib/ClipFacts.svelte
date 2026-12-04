<script lang="ts">
  // The read-only facts about a clip, shown the same way in the library's
  // Details and the player's Details.

  import { api, type ClipDetail } from './api';
  import { bytes, channels, codec, date } from './format';
  import { store } from './store.svelte';

  let { clip }: { clip: ClipDetail } = $props();
</script>

<div class="muted small">Recorded {date(clip.recordedAt ?? clip.addedAt)}</div>
<div class="mono tech">
  {clip.width}×{clip.height} · {clip.fps ? Math.round(clip.fps) : '–'} fps · {codec(clip.videoCodec)} · {bytes(
    clip.sizeBytes,
  )}
</div>
<div>
  <div class="heading">Audio tracks</div>
  {#each clip.tracks as t (t.idx)}
    <div class="track"><span>{t.label}</span><span class="muted">{channels(t.channels)}</span></div>
  {/each}
</div>
<div class="mono path" title={clip.filePath}>{clip.filePath}</div>
{#if clip.fileMissing}
  <div class="bad small">
    The file is missing from the library folder. If you still have the original, import it again from the Inbox to put
    it back. Until then it can play but not export.
  </div>
{:else if store.library?.canReveal}
  <button class="small reveal" onclick={() => void api.reveal({ target: 'clip', id: clip.id })}>Show in folder</button>
{/if}

<style>
  .muted {
    color: var(--muted);
  }
  .small {
    font-size: 12px;
  }
  .tech {
    color: var(--muted);
    font-size: 12px;
  }
  .heading {
    color: var(--muted);
    font-size: 12px;
    font-weight: 600;
    letter-spacing: 0.8px;
    text-transform: uppercase;
    padding: 0 0 6px;
  }
  .track {
    display: flex;
    justify-content: space-between;
    padding: 5px 0;
    border-bottom: 1px solid var(--line);
    font-size: 13px;
  }
  .path {
    color: var(--muted);
    font-size: 11px;
    word-break: break-all;
  }
  .bad {
    color: var(--bad);
  }
  .reveal {
    align-self: flex-start;
    padding: 1px 8px;
  }
</style>

<script lang="ts">
  // Watch one clip as it was edited: saved cuts and saved mix, nothing to
  // change. Used by the Showcase view.

  import { onDestroy, onMount } from 'svelte';
  import { api, cacheUrl, type ClipDetail } from './api';
  import { duration } from './format';
  import { createBackend } from './player/backends';
  import { MultiTrackPlayer } from './player/MultiTrackPlayer';
  import * as seg from './segments';
  import { store } from './store.svelte';
  import { prefs } from './prefs.svelte';
  import { escapeLayer } from './escape';

  let { id, onended }: { id: number; onended?: () => void } = $props();

  let video = $state<HTMLVideoElement>();
  let clip = $state<ClipDetail | null>(null);
  let player: MultiTrackPlayer | null = null;
  let segments = $state<seg.Segment[]>([]);
  let playIndex = 0;
  let playing = $state(false);
  let ready = $state(false);
  let failed = $state('');
  let nowMs = $state(0);
  let raf = 0;

  const keptMs = $derived(clip ? seg.keptMs(seg.kept(clip.segments, clip.durationMs ?? 0)) : 0);
  // Position within the kept parts, for the progress bar.
  const playedMs = $derived.by(() => {
    let n = 0;
    for (const s of segments) {
      if (nowMs >= s.endMs) n += s.endMs - s.startMs;
      else if (nowMs > s.startMs) n += nowMs - s.startMs;
    }
    return n;
  });

  async function open() {
    try {
      const d = await api.clip(id);
      clip = d;
      if (!d.cacheReady || !video) {
        failed = d.prepError ? "This clip couldn't be prepared for playback." : 'This clip is still being prepared.';
        return;
      }
      segments = seg.kept(d.segments, d.durationMs ?? 0);
      video.src = cacheUrl(d.id, 'proxy.mp4');
      const p = new MultiTrackPlayer(video, createBackend('hybrid'), { avOffsetMs: store.settings?.avOffsetMs ?? 0 });
      player = p;
      await p.load(d.tracks.map((t) => cacheUrl(d.id, `a${t.idx}.m4a`)));
      if (player !== p) return;
      d.tracks.forEach((t, i) => {
        p.setGain(i, t.gain);
        p.setMuted(i, t.muted);
      });
      p.setVolume(prefs.value.volume);
      ready = true;
      p.seek(segments[0].startMs / 1000);
      await p.play().catch(() => {});
    } catch (e) {
      failed = e instanceof Error ? e.message : String(e);
    }
  }

  function tick() {
    raf = requestAnimationFrame(tick);
    if (!video || !player) return;
    nowMs = video.currentTime * 1000;
    if (!video.paused && !video.seeking && segments.length) {
      const step = seg.follow(segments, playIndex, nowMs);
      playIndex = step.index;
      if (step.stop) {
        player.pause();
        player.seek(segments[0].startMs / 1000);
        playIndex = 0;
        onended?.();
      } else if (step.seekMs !== undefined) {
        player.seek(step.seekMs / 1000);
      }
    }
  }

  function toggle() {
    if (!player || !ready) return;
    if (video?.paused) void player.play();
    else player.pause();
  }

  /** Seek to a fraction of the kept length. */
  function seekTo(e: MouseEvent) {
    if (!player || !ready) return;
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    let target = ((e.clientX - r.left) / r.width) * keptMs;
    for (const [i, s] of segments.entries()) {
      const len = s.endMs - s.startMs;
      if (target <= len) {
        playIndex = i;
        player.seek((s.startMs + target) / 1000);
        return;
      }
      target -= len;
    }
  }

  // Full view: real fullscreen where allowed, the whole window otherwise.
  let full = $state(false);
  let wrap = $state<HTMLElement>();
  function setFull(on: boolean) {
    full = on;
    try {
      if (on && !document.fullscreenElement) void wrap?.requestFullscreen?.().catch(() => {});
      else if (!on && document.fullscreenElement) void document.exitFullscreen().catch(() => {});
    } catch {
      // The full-window view still works.
    }
  }
  $effect(() => (full ? escapeLayer(() => setFull(false)) : undefined));
  function setVolume(v: number) {
    prefs.set({ volume: v });
    player?.setVolume(v);
  }

  onMount(() => {
    raf = requestAnimationFrame(tick);
    void open();
  });
  onDestroy(() => {
    cancelAnimationFrame(raf);
    player?.destroy();
    player = null;
  });
</script>

<svelte:document onfullscreenchange={() => !document.fullscreenElement && full && (full = false)} />

<div class="wrap" class:full bind:this={wrap}>
  <div class="stage">
    <!-- svelte-ignore a11y_media_has_caption -->
    <video
      bind:this={video}
      muted
      playsinline
      preload="auto"
      onclick={toggle}
      onplaying={() => (playing = true)}
      onpause={() => (playing = false)}
    ></video>
    {#if failed}
      <div class="overlay">{failed}</div>
    {:else if !ready}
      <div class="overlay mono">loading…</div>
    {/if}
  </div>
  <div class="bar">
    <button class="play" onclick={toggle} disabled={!ready} aria-label={playing ? 'Pause' : 'Play'}>
      {playing ? 'Pause' : 'Play'}
    </button>
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div class="progress" onclick={seekTo}>
      <div style:width="{keptMs ? (playedMs / keptMs) * 100 : 0}%"></div>
    </div>
    <span class="mono time">{duration(playedMs)} / {duration(keptMs)}</span>
    <input
      class="volume"
      type="range"
      min="0"
      max="1"
      step="0.01"
      value={prefs.value.volume}
      oninput={(e) => setVolume(Number(e.currentTarget.value))}
      aria-label="Listening volume"
      title="Volume"
    />
    <button onclick={() => setFull(!full)}>{full ? 'Exit full view' : 'Full view'}</button>
  </div>
</div>

<style>
  .wrap.full {
    position: fixed;
    inset: 0;
    z-index: 50;
    display: flex;
    flex-direction: column;
    padding: 12px;
    background: #000;
  }
  .wrap.full .stage {
    flex: 1;
    max-height: none;
    aspect-ratio: auto;
  }
  .volume {
    width: 80px;
    accent-color: var(--accent);
  }
  .stage {
    position: relative;
    background: #000;
    border-radius: var(--radius);
    overflow: hidden;
    aspect-ratio: 16 / 9;
    max-height: calc(var(--vh, 1vh) * 70);
    width: 100%;
  }
  video {
    width: 100%;
    height: 100%;
    display: block;
    object-fit: contain;
  }
  .overlay {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--muted);
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 12px;
    margin-top: 8px;
  }
  .play {
    width: 72px;
  }
  .progress {
    flex: 1;
    height: 6px;
    background: var(--raised);
    border-radius: var(--radius);
    cursor: pointer;
    overflow: hidden;
  }
  .progress div {
    height: 100%;
    background: var(--accent);
  }
  .time {
    font-size: 12px;
    color: var(--muted);
  }
</style>

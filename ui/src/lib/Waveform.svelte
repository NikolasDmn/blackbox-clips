<script lang="ts">
  // One track's peaks drawn across the whole clip. Parts that are cut are
  // drawn faint.

  import type { Segment } from './segments';

  let {
    peaks,
    peaksPerSecond,
    durationMs,
    segments,
    color,
    viewStartMs = 0,
    viewMs = 0,
  }: {
    peaks: number[] | null;
    peaksPerSecond: number;
    durationMs: number;
    segments: Segment[];
    color: string;
    /** The visible part of the clip when the timeline is zoomed. */
    viewStartMs?: number;
    viewMs?: number;
  } = $props();

  let canvas = $state<HTMLCanvasElement>();
  let width = $state(0);
  let height = $state(0);

  $effect(() => {
    const c = canvas;
    if (!c || width === 0 || height === 0) return;
    const dpr = window.devicePixelRatio || 1;
    c.width = Math.round(width * dpr);
    c.height = Math.round(height * dpr);
    const g = c.getContext('2d');
    if (!g) return;
    g.clearRect(0, 0, c.width, c.height);
    const mid = c.height / 2;
    if (!peaks || peaks.length === 0 || durationMs <= 0) {
      g.fillStyle = color;
      g.globalAlpha = 0.35;
      g.fillRect(0, mid - dpr / 2, c.width, dpr);
      return;
    }
    const span = viewMs > 0 ? viewMs : durationMs;
    const msPerPx = span / c.width;
    const msAt = (x: number) => viewStartMs + x * msPerPx;
    const keptAt = (ms: number) => segments.some((s) => ms >= s.startMs && ms < s.endMs);
    g.fillStyle = color;
    for (let x = 0; x < c.width; x++) {
      const a = Math.floor((msAt(x) / 1000) * peaksPerSecond);
      const b = Math.max(a + 1, Math.floor((msAt(x + 1) / 1000) * peaksPerSecond));
      let max = 0;
      for (let i = a; i < b && i < peaks.length; i++) max = Math.max(max, peaks[i]);
      const h = Math.max(dpr, (max / 255) * (c.height - 2 * dpr));
      g.globalAlpha = keptAt(msAt(x + 0.5)) ? 0.9 : 0.18;
      g.fillRect(x, mid - h / 2, 1, h);
    }
  });
</script>

<div class="wave" bind:clientWidth={width} bind:clientHeight={height}>
  <canvas bind:this={canvas}></canvas>
</div>

<style>
  .wave {
    position: relative;
    width: 100%;
    height: 100%;
    min-height: 0;
  }
  canvas {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    display: block;
  }
</style>

<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { listFixtures, fixtureUrl as mediaUrl, type Fixture } from '../lib/api';
  import { MultiTrackPlayer, type DriftStats } from '../lib/player/MultiTrackPlayer';
  import { HybridBackend, createBackend, type BackendName } from '../lib/player/backends';
  import { runStress, type StressStep } from './stress';

  const COLORS = ['#6aa8ff', '#e58bb8', '#d9b45f', '#a99bff', '#86d39a', '#f0a070', '#7fd6e0', '#d6d07f'];
  const RATES = [0.5, 1, 1.5, 2];

  let fixtures = $state<Fixture[]>([]);
  let fixtureName = $state('');
  let mode = $state<BackendName>('hybrid');
  let error = $state('');
  let loading = $state(false);
  let loadMs = $state<number | null>(null);
  /** What is actually loaded, which can differ from the menus while loading. */
  let loaded = $state<{ fixture: Fixture; mode: BackendName } | null>(null);

  let video: HTMLVideoElement;
  let player = $state<MultiTrackPlayer | null>(null);
  let tracks = $state<{ gain: number; muted: boolean; solo: boolean }[]>([]);
  let levels = $state<number[]>([]);
  let stats = $state<DriftStats | null>(null);
  let latencyMs = $state(0);
  let hybrid: HybridBackend | null = null;
  let buffersReady = $state(0);
  let avOffsetMs = $state(0);

  let paused = $state(true);
  let time = $state(0);
  let duration = $state(0);
  let rate = $state(1);

  let stressing = $state<AbortController | null>(null);
  let stressSeconds = $state(60);
  let stressLog = $state<StressStep[]>([]);
  let copied = $state(false);

  const fixture = $derived(fixtures.find((f) => f.name === fixtureName));

  onMount(() => {
    listFixtures()
      .then((list) => {
        fixtures = list;
        fixtureName = list[0]?.name ?? '';
        if (fixtureName) return load();
      })
      .catch((e) => (error = String(e)));
    let raf = 0;
    const frame = () => {
      if (player) {
        levels = player.levels();
        stats = player.stats();
        latencyMs = player.outputLatency() * 1000;
        buffersReady = hybrid?.upgradedCount() ?? 0;
      }
      if (video) {
        time = video.currentTime;
        paused = video.paused;
      }
      raf = requestAnimationFrame(frame);
    };
    raf = requestAnimationFrame(frame);
    return () => cancelAnimationFrame(raf);
  });

  onDestroy(() => player?.destroy());

  async function load() {
    if (!fixture) return;
    stressing?.abort();
    player?.destroy();
    player = null;
    error = '';
    loading = true;
    loadMs = null;
    loaded = null;
    try {
      video.src = mediaUrl(`${fixture.name}/proxy.mp4`);
      const urls = Array.from({ length: fixture.tracks }, (_, i) => mediaUrl(`${fixture.name}/a${i}.m4a`));
      const backend = createBackend(mode);
      hybrid = backend instanceof HybridBackend ? backend : null;
      const p = new MultiTrackPlayer(video, backend, { avOffsetMs });
      loadMs = await p.load(urls);
      player = p;
      loaded = { fixture, mode };
      tracks = p.tracks.map((t) => ({ ...t }));
      levels = tracks.map(() => 0);
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  }

  function toggle() {
    if (!player) return;
    if (video.paused) void player.play();
    else player.pause();
  }

  function setMuted(i: number) {
    tracks[i].muted = !tracks[i].muted;
    player?.setMuted(i, tracks[i].muted);
  }

  function setSolo(i: number) {
    tracks[i].solo = !tracks[i].solo;
    player?.setSolo(i, tracks[i].solo);
  }

  function setGain(i: number, value: number) {
    tracks[i].gain = value / 100;
    player?.setGain(i, tracks[i].gain);
  }

  function setRate(r: number) {
    rate = r;
    player?.setRate(r);
  }

  function setOffset(v: number) {
    avOffsetMs = v;
    if (player) player.avOffsetMs = v;
  }

  async function stress() {
    if (!player) return;
    if (stressing) {
      stressing.abort();
      return;
    }
    const ctl = new AbortController();
    stressing = ctl;
    stressLog = [];
    try {
      await runStress(player, video, stressSeconds, (s) => (stressLog = [...stressLog, s]), ctl.signal);
    } finally {
      stressing = null;
    }
  }

  function report(): string {
    const s = player?.stats();
    return JSON.stringify(
      {
        userAgent: navigator.userAgent,
        fixture: loaded?.fixture,
        video: { width: video.videoWidth, height: video.videoHeight, duration: video.duration },
        backend: loaded?.mode,
        loadMs: loadMs && Math.round(loadMs),
        outputLatencyMs: Math.round(latencyMs),
        avOffsetMs,
        thresholdMs: player?.driftThresholdMs,
        stats: s && {
          ...s,
          maxMs: +s.maxMs.toFixed(1),
          p95Ms: +s.p95Ms.toFixed(1),
          meanAbsMs: +s.meanAbsMs.toFixed(1),
          lastMs: s.lastMs.map((v) => (v === null ? null : +v.toFixed(1))),
          perTrackMaxMs: s.perTrackMaxMs.map((v) => +v.toFixed(1)),
        },
        stress: stressLog.length ? `${stressLog.length} steps, last: ${stressLog.at(-1)!.action}` : 'not run',
      },
      null,
      2,
    );
  }

  async function copyReport() {
    const text = report();
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      const ta = document.createElement('textarea');
      ta.value = text;
      document.body.append(ta);
      ta.select();
      document.execCommand('copy');
      ta.remove();
    }
    copied = true;
    setTimeout(() => (copied = false), 1500);
  }

  const tc = (s: number) => {
    if (!Number.isFinite(s)) return '0:00.0';
    const m = Math.floor(s / 60);
    return `${m}:${(s - m * 60).toFixed(1).padStart(4, '0')}`;
  };
  const ms = (v: number | null | undefined) => (v === null || v === undefined ? '–' : `${v.toFixed(1)} ms`);
  const driftClass = (v: number | null | undefined) =>
    v === null || v === undefined ? '' : Math.abs(v) > 40 ? 'bad' : Math.abs(v) > 20 ? 'warn' : 'ok';
</script>

<div class="shell">
  <header>
    <a class="brand" href="#/">Blackbox Clips</a>
    <span class="muted">Sync spike</span>
    <div class="grow"></div>
    <label>
      <span class="muted">clip</span>
      <select bind:value={fixtureName} onchange={load} disabled={loading}>
        {#each fixtures as f (f.name)}
          <option value={f.name}>{f.name}</option>
        {/each}
      </select>
    </label>
    <label>
      <span class="muted">audio</span>
      <select bind:value={mode} onchange={load} disabled={loading}>
        <option value="hybrid">Hybrid</option>
        <option value="buffer">AudioBuffer</option>
        <option value="element">Media element</option>
      </select>
    </label>
    <button onclick={load} disabled={loading || !fixture}>{loading ? 'Loading…' : 'Reload'}</button>
  </header>

  {#if error}
    <div class="error mono">{error}</div>
  {/if}

  <main>
    <section class="left">
      <div class="player">
        <div class="video-box">
          <!-- svelte-ignore a11y_media_has_caption -->
          <video
            bind:this={video}
            muted
            playsinline
            preload="auto"
            crossorigin="anonymous"
            onloadedmetadata={() => (duration = video.duration)}
            onclick={toggle}
          ></video>
        </div>
        <div class="controls">
          <button class="primary play" onclick={toggle} disabled={!player} aria-label="Play or pause">
            {paused ? 'Play' : 'Pause'}
          </button>
          <span class="mono">{tc(time)}</span>
          <span class="mono muted">/ {tc(duration)}</span>
          <input
            class="scrub"
            type="range"
            min="0"
            max={duration || 1}
            step="0.01"
            value={time}
            oninput={(e) => player?.seek(+e.currentTarget.value)}
            disabled={!player}
            aria-label="Seek"
          />
          <select
            class="mono"
            value={rate}
            onchange={(e) => setRate(+e.currentTarget.value)}
            aria-label="Playback rate"
          >
            {#each RATES as r (r)}
              <option value={r}>{r}×</option>
            {/each}
          </select>
        </div>
      </div>

      <div class="panel">
        <span class="title">Tracks</span>
        {#each tracks as t, i (i)}
          <div class="track">
            <span class="swatch" style:background={COLORS[i % COLORS.length]}></span>
            <span class="name">Track {i + 1}</span>
            <button class:on={t.muted} onclick={() => setMuted(i)} aria-label="Mute track {i + 1}">M</button>
            <button class:on={t.solo} onclick={() => setSolo(i)} aria-label="Solo track {i + 1}">S</button>
            <input
              type="range"
              min="0"
              max="200"
              value={Math.round(t.gain * 100)}
              oninput={(e) => setGain(i, +e.currentTarget.value)}
              aria-label="Track {i + 1} volume"
            />
            <span class="mono gain">{Math.round(t.gain * 100)}%</span>
            <div class="meter">
              <div style:width="{(levels[i] ?? 0) * 100}%" style:background={COLORS[i % COLORS.length]}></div>
            </div>
            <span class="mono drift {driftClass(stats?.lastMs[i])}">{ms(stats?.lastMs[i])}</span>
          </div>
        {:else}
          <p class="muted">No clip loaded.</p>
        {/each}
      </div>
    </section>

    <aside>
      <div class="panel">
        <span class="title">Sync</span>
        <dl class="mono">
          <dt>clip</dt>
          <dd>{loaded?.fixture.name ?? '–'}</dd>
          <dt>backend</dt>
          <dd>{loaded?.mode ?? '–'}</dd>
          {#if loaded?.mode === 'hybrid'}
            <dt>buffers ready</dt>
            <dd>{buffersReady} / {loaded.fixture.tracks}</dd>
          {/if}
          <dt>audio load</dt>
          <dd>{loadMs === null ? '–' : `${Math.round(loadMs)} ms`}</dd>
          <dt>output latency</dt>
          <dd>{latencyMs.toFixed(1)} ms</dd>
          <dt>threshold</dt>
          <dd>{player?.driftThresholdMs ?? 40} ms</dd>
          <dt>samples</dt>
          <dd>{stats?.samples ?? 0}</dd>
          <dt>max drift</dt>
          <dd class={driftClass(stats?.maxMs)}>{ms(stats?.maxMs)}</dd>
          <dt>p95 drift</dt>
          <dd class={driftClass(stats?.p95Ms)}>{ms(stats?.p95Ms)}</dd>
          <dt>mean drift</dt>
          <dd>{ms(stats?.meanAbsMs)}</dd>
          <dt>resyncs</dt>
          <dd>{stats?.resyncs ?? 0}</dd>
          <dt>seek restart</dt>
          <dd>{ms(stats?.lastSeekRestartMs)}</dd>
        </dl>
        <label class="row">
          <span class="muted">A/V offset</span>
          <input
            type="number"
            step="5"
            value={avOffsetMs}
            onchange={(e) => setOffset(+e.currentTarget.value)}
            aria-label="A/V offset in ms"
          />
          <span class="muted mono">ms</span>
        </label>
        <div class="row">
          <button onclick={() => player?.resetStats()} disabled={!player}>Reset stats</button>
          <button onclick={copyReport} disabled={!player}>{copied ? 'Copied' : 'Copy report'}</button>
        </div>
      </div>

      <div class="panel">
        <span class="title">Stress test</span>
        <p class="muted small">Random seeks, pauses and rate changes. Stats reset when it starts.</p>
        <div class="row">
          <input
            type="number"
            min="10"
            max="600"
            step="10"
            bind:value={stressSeconds}
            aria-label="Duration in seconds"
          />
          <span class="muted mono">s</span>
          <button class:primary={!stressing} onclick={stress} disabled={!player}>{stressing ? 'Stop' : 'Run'}</button>
        </div>
        <ol class="log mono">
          {#each stressLog.slice(-12) as s, i (i)}
            <li><span class="muted">{s.at.toFixed(1).padStart(5)}</span> {s.action}</li>
          {/each}
        </ol>
      </div>
    </aside>
  </main>
</div>

<style>
  .shell {
    height: 100vh;
    display: flex;
    flex-direction: column;
  }
  header {
    height: 56px;
    flex: none;
    display: flex;
    align-items: center;
    gap: 16px;
    padding: 0 20px;
    border-bottom: 1px solid var(--line);
  }
  header label {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
  }
  .brand {
    color: inherit;
    text-decoration: none;
    font-weight: 600;
    font-size: 16px;
  }
  .grow {
    flex: 1;
  }
  .muted {
    color: var(--muted);
  }
  .small {
    font-size: 12px;
    margin: 0 0 10px;
  }
  .error {
    margin: 12px 20px 0;
    padding: 8px 12px;
    border: 1px solid var(--bad);
    border-radius: var(--radius);
    color: var(--bad);
    font-size: 12px;
  }
  main {
    flex: 1;
    min-height: 0;
    display: flex;
    gap: 16px;
    padding: 20px 16px 16px;
    overflow: auto;
  }
  .left {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 20px;
  }
  aside {
    width: 300px;
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 20px;
  }
  .player {
    border: 1px solid var(--line);
    border-radius: var(--radius);
    background: #050506;
    overflow: hidden;
  }
  .video-box {
    aspect-ratio: 16 / 9;
    max-height: 52vh;
    margin: 0 auto;
    display: flex;
    align-items: center;
    justify-content: center;
    overflow: hidden;
  }
  video {
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  .controls {
    height: 44px;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 0 12px;
    background: var(--panel);
    border-top: 1px solid var(--line);
    font-size: 13px;
  }
  .play {
    min-width: 64px;
    padding: 2px 10px;
  }
  .scrub {
    flex: 1;
  }
  .track {
    display: grid;
    grid-template-columns: 10px 70px 30px 30px 140px 48px 1fr 80px;
    align-items: center;
    gap: 10px;
    height: 36px;
    border-bottom: 1px solid var(--line);
  }
  .track:last-child {
    border-bottom: 0;
  }
  .track button {
    padding: 2px 0;
    font-size: 12px;
  }
  .swatch {
    width: 10px;
    height: 10px;
  }
  .gain,
  .drift {
    font-size: 12px;
    text-align: right;
  }
  .meter {
    height: 6px;
    background: var(--raised);
    border: 1px solid var(--line);
  }
  .meter > div {
    height: 100%;
  }
  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 4px 12px;
    margin: 0 0 12px;
    font-size: 12px;
  }
  dt {
    color: var(--muted);
  }
  dd {
    margin: 0;
    text-align: right;
  }
  .ok {
    color: var(--accent);
  }
  .warn {
    color: var(--warn);
  }
  .bad {
    color: var(--bad);
  }
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 8px;
  }
  .row input[type='number'] {
    width: 72px;
  }
  .log {
    list-style: none;
    margin: 10px 0 0;
    padding: 0;
    font-size: 11px;
    white-space: pre;
  }
</style>

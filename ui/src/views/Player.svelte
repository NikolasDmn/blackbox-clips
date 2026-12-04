<script lang="ts">
  // Player and editor for one clip: proxy video as the clock, one lane per
  // audio track with live mute, solo and gain, and a segment bar for cuts.
  // Cuts and the mix save as soon as they change; Undo steps back through
  // both. Solo is for listening only and is never saved.

  import { onDestroy, onMount, untrack } from 'svelte';
  import { api, cacheUrl, type BakePreview, type ClipDetail, type ExportRow, type Waveforms } from '../lib/api';
  import Confirm from '../lib/Confirm.svelte';
  import { bytes, explainError } from '../lib/format';
  import ClipEditor from '../lib/ClipEditor.svelte';
  import ExportDialog from '../lib/ExportDialog.svelte';
  import { trackColor } from '../lib/colors';
  import Header from '../lib/Header.svelte';
  import Waveform from '../lib/Waveform.svelte';
  import { createBackend } from '../lib/player/backends';
  import { MultiTrackPlayer } from '../lib/player/MultiTrackPlayer';
  import * as seg from '../lib/segments';
  import PanelToggle from '../lib/PanelToggle.svelte';
  import ClipFacts from '../lib/ClipFacts.svelte';
  import { prefs } from '../lib/prefs.svelte';
  import { History } from '../lib/history';
  import * as tl from '../lib/timeline';
  import { store } from '../lib/store.svelte';
  import { escapeLayer } from '../lib/escape';

  let { id }: { id: number } = $props();

  let clip = $state<ClipDetail | null>(null);
  let error = $state('');
  let video = $state<HTMLVideoElement>();
  let player: MultiTrackPlayer | null = null;
  let ready = $state(false);
  /** The clip opened before its playback files were ready. */
  let waitingForCache = $state(false);
  let playing = $state(false);
  let nowMs = $state(0);
  let durationMs = $state(0);

  // Live mix, one entry per track.
  let gains = $state<number[]>([]);
  let muted = $state<boolean[]>([]);
  let solo = $state<boolean[]>([]);
  let levels = $state<number[]>([]);

  // Cuts, in playback order.
  let segments = $state<seg.Segment[]>([]);
  let selected = $state(0);
  let preview = $state(true);
  let playIndex = 0;
  let waves = $state<Waveforms | null>(null);
  let notice = $state('');
  let exporting = $state(false);
  let exports = $state<ExportRow[]>([]);

  const loadExports = () =>
    api.exports(id).then(
      (r) => (exports = r),
      () => {},
    );

  async function fileAction(f: () => Promise<unknown>, done = '') {
    try {
      await f();
      notice = done;
    } catch (e) {
      notice = e instanceof Error ? e.message : String(e);
    }
  }

  async function openExport() {
    // Exports read the saved cuts; make sure the latest ones are stored.
    clearTimeout(saveTimer);
    if (pendingSave) await pendingSave();
    await flushMix();
    exporting = true;
  }

  // Save storage mode: bake the saved cuts and mix into the library file.
  let bake = $state<BakePreview | null>(null);
  let bakeMode = $state<'fast' | 'accurate'>('fast');
  let deleting = $state(false);
  let busy = $state(false);
  const saveMode = $derived(store.settings?.storageMode === 'save');

  async function openBake() {
    clearTimeout(saveTimer);
    if (pendingSave) await pendingSave();
    await flushMix();
    await loadBake();
  }

  async function loadBake() {
    try {
      bake = await api.bakePreview(id, bakeMode);
    } catch (e) {
      notice = e instanceof Error ? e.message : String(e);
    }
  }

  async function runBake() {
    busy = true;
    try {
      await api.bake(id, bakeMode);
      bake = null;
      // The player reloads from the new file once its cache is rebuilt.
      window.location.hash = '#/';
    } catch (e) {
      notice = e instanceof Error ? e.message : String(e);
      bake = null;
    } finally {
      busy = false;
    }
  }

  async function runDelete() {
    busy = true;
    try {
      player?.pause();
      await api.deleteClip(id);
      deleting = false;
      window.location.hash = '#/';
    } catch (e) {
      notice = e instanceof Error ? e.message : String(e);
      deleting = false;
    } finally {
      busy = false;
    }
  }

  const openedAt = store.openRequestedAt ?? performance.now();
  let reportedPlay = false;

  const prepJob = $derived(
    store.jobs.find(
      (j) => j.kind === 'build_cache' && j.clipId === id && (j.state === 'running' || j.state === 'queued'),
    ),
  );
  const anySolo = $derived(solo.some(Boolean));
  const mixDirty = $derived(
    clip !== null && clip.tracks.some((t, i) => Math.abs(t.gain - (gains[i] ?? 1)) > 0.001 || t.muted !== muted[i]),
  );
  /** The mix as heard right now: volume, mute, and solo muting the rest. */
  const liveMix = $derived(
    clip?.tracks.map((t, i) => ({
      idx: t.idx,
      gain: gains[i] ?? 1,
      muted: (muted[i] ?? false) || (anySolo && !solo[i]),
    })) ?? [],
  );
  const keptMs = $derived(seg.keptMs(segments));
  const cut = $derived(!seg.isWhole(segments, durationMs));

  async function open() {
    try {
      const detail = await api.clip(id);
      clip = detail;
      if (detail.fileMissing)
        notice =
          'The file is missing from the library folder, so export is off. Import the original again to put it back.';
      store.selected = id;
      durationMs = detail.durationMs ?? 0;
      segments = seg.kept(detail.segments, durationMs);
      gains = detail.tracks.map((t) => t.gain);
      muted = detail.tracks.map((t) => t.muted);
      solo = detail.tracks.map(() => false);
      levels = detail.tracks.map(() => 0);
      if (store.exportOnOpen) {
        store.exportOnOpen = false;
        if (!detail.fileMissing) void openExport();
      }
      if (!detail.cacheReady) {
        // The details effect below loads the media once the cache is ready.
        waitingForCache = true;
        return;
      }
      await loadMedia(detail);
      void loadWaves();
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    }
  }

  async function loadMedia(detail: ClipDetail) {
    if (!video) return;
    video.src = cacheUrl(detail.id, 'proxy.mp4');
    const p = new MultiTrackPlayer(video, createBackend('hybrid'), {
      avOffsetMs: store.settings?.avOffsetMs ?? 0,
    });
    player = p;
    await p.load(detail.tracks.map((t) => cacheUrl(detail.id, `a${t.idx}.m4a`)));
    if (player !== p) return;
    detail.tracks.forEach((_, i) => {
      p.setGain(i, gains[i]);
      p.setMuted(i, muted[i]);
    });
    p.setVolume(prefs.value.volume);
    ready = true;
    // Start where the first kept part begins, and play right away: the click
    // that opened the clip lets audio start.
    if (segments[0].startMs > 0) p.seek(segments[0].startMs / 1000);
    p.play().catch(() => {});
  }

  // Waveforms are built after the clip can play. They are fetched again on
  // each library change until they exist.
  async function loadWaves() {
    if (waves) return;
    const w = await api.waveforms(id).catch(() => null);
    waves ??= w;
  }

  // Keep the details pane current after edits, without touching live state.
  // Only a library change triggers this. The reply sets `clip`, so reading
  // it must not count as a dependency or every reply asks again.
  $effect(() => {
    void store.clips;
    untrack(refreshDetails);
  });

  function refreshDetails() {
    void loadExports();
    if (!clip) return;
    api.clip(id).then(
      (d) => {
        // Tracks only change here, and a slow reply could undo a saved mix.
        if (clip) clip = { ...d, tracks: clip.tracks };
        if (waitingForCache && d.cacheReady) {
          waitingForCache = false;
          void loadMedia(d).then(loadWaves);
        } else if (ready) {
          void loadWaves();
        }
      },
      () => {},
    );
  }

  let raf = 0;
  function tick() {
    raf = requestAnimationFrame(tick);
    if (!video || !player) return;
    nowMs = video.currentTime * 1000;
    if (zoomed && !video.paused) view = tl.follow(view, nowMs, durationMs);
    if (!durationMs && Number.isFinite(video.duration)) durationMs = video.duration * 1000;
    levels = player.levels();
    if (preview && !video.paused && !video.seeking && segments.length) {
      const step = seg.follow(segments, playIndex, nowMs);
      playIndex = step.index;
      if (step.stop && loop) {
        playIndex = 0;
        player.seek(segments[0].startMs / 1000);
      } else if (step.stop) {
        player.pause();
        player.seek(segments[step.index].endMs / 1000);
      } else if (step.seekMs !== undefined) {
        player.seek(step.seekMs / 1000);
      }
    }
  }

  function onPlaying() {
    playing = true;
    if (!reportedPlay) {
      reportedPlay = true;
      void api.timing('click_to_playing', performance.now() - openedAt).catch(() => {});
    }
  }

  onMount(() => {
    raf = requestAnimationFrame(tick);
    void open();
  });

  onDestroy(() => {
    cancelAnimationFrame(raf);
    clearTimeout(saveTimer);
    if (pendingSave) void pendingSave();
    void flushMix();
    player?.destroy();
    player = null;
  });

  // ---- transport

  function toggle() {
    if (!player || !video) return;
    if (video.paused) {
      // From the end of the last kept part, start over.
      const last = segments[segments.length - 1];
      if (preview && last && nowMs >= last.endMs - 50) {
        playIndex = 0;
        player.seek(segments[0].startMs / 1000);
      }
      void player.play();
    } else {
      player.pause();
    }
  }

  function seekMs(ms: number) {
    if (!player) return;
    const t = Math.min(Math.max(0, ms), durationMs);
    playIndex = Math.max(0, seg.at(segments, t));
    player.seek(t / 1000);
    nowMs = t;
  }

  const step = (ms: number) => seekMs(nowMs + ms);

  // Viewing: speed, single frames, a full-window view, and the clips next to
  // this one in the library's current order.
  const RATES = [0.25, 0.5, 1, 1.5, 2];
  let rate = $state(1);
  function setRate(r: number) {
    rate = r;
    player?.setRate(r);
  }
  function frame(dir: -1 | 1) {
    if (!player || !video) return;
    if (!video.paused) player.pause();
    step((dir * 1000) / (clip?.fps || 30));
  }
  let full = $state(false);
  let stage = $state<HTMLElement>();
  /** Real fullscreen where the webview allows it; the window-filling view otherwise. */
  function setFull(on: boolean) {
    full = on;
    try {
      if (on && !document.fullscreenElement) void stage?.requestFullscreen?.().catch(() => {});
      else if (!on && document.fullscreenElement) void document.exitFullscreen().catch(() => {});
    } catch {
      // The full-window view still works.
    }
  }
  function fullscreenChanged() {
    if (!document.fullscreenElement && full) full = false;
  }
  $effect(() => (full ? escapeLayer(() => setFull(false)) : undefined));
  let loop = $state(false);
  function setVolume(v: number) {
    prefs.set({ volume: v });
    player?.setVolume(v);
  }
  const order = $derived(store.clips.map((c) => c.id));
  const at = $derived(order.indexOf(id));
  const prevId = $derived(at > 0 ? order[at - 1] : null);
  const nextId = $derived(at >= 0 && at < order.length - 1 ? order[at + 1] : null);

  // ---- mix

  function setGain(i: number, v: number) {
    checkpoint(`gain${i}`);
    gains[i] = v;
    player?.setGain(i, v);
    queueMix();
  }
  function toggleMute(i: number) {
    checkpoint('mute');
    muted[i] = !muted[i];
    player?.setMuted(i, muted[i]);
    queueMix();
  }
  function toggleSolo(i: number) {
    solo[i] = !solo[i];
    player?.setSolo(i, solo[i]);
  }

  // The mix saves a moment after the last change, like cuts do.
  let mixTimer: ReturnType<typeof setTimeout> | undefined;
  function queueMix() {
    clearTimeout(mixTimer);
    mixTimer = setTimeout(() => void saveMix(), 400);
  }
  async function flushMix() {
    clearTimeout(mixTimer);
    if (mixDirty) await saveMix();
  }

  async function saveMix() {
    if (!clip) return;
    const tracks = clip.tracks.map((t, i) => ({ idx: t.idx, gain: gains[i], muted: muted[i] }));
    try {
      await api.setMix(clip.id, tracks);
      clip = { ...clip, tracks: clip.tracks.map((t, i) => ({ ...t, gain: gains[i], muted: muted[i] })) };
    } catch (e) {
      notice = e instanceof Error ? e.message : String(e);
    }
  }

  function resetMix() {
    checkpoint('reset-mix');
    gains.forEach((_, i) => {
      gains[i] = 1;
      muted[i] = false;
      player?.setGain(i, 1);
      player?.setMuted(i, false);
    });
    queueMix();
  }
  const mixIsFlat = $derived(gains.every((g) => Math.abs(g - 1) < 0.001) && muted.every((m) => !m));

  // ---- undo

  interface Snapshot {
    segments: seg.Segment[];
    gains: number[];
    muted: boolean[];
  }
  const history = new History<Snapshot>();
  let canUndo = $state(false);
  let canRedo = $state(false);
  const snapshot = (): Snapshot => ({
    segments: segments.map((x) => ({ ...x })),
    gains: [...gains],
    muted: [...muted],
  });
  function checkpoint(group: string) {
    history.record(snapshot(), group);
    canUndo = history.canUndo;
    canRedo = history.canRedo;
  }
  function restore(snap: Snapshot | null) {
    canUndo = history.canUndo;
    canRedo = history.canRedo;
    if (!snap) return;
    setSegments(
      snap.segments.map((x) => ({ ...x })),
      '',
      false,
    );
    snap.gains.forEach((g, i) => {
      gains[i] = g;
      muted[i] = snap.muted[i];
      player?.setGain(i, g);
      player?.setMuted(i, snap.muted[i]);
    });
    queueMix();
  }
  const undo = () => restore(history.undo(snapshot()));
  const redo = () => restore(history.redo(snapshot()));

  // ---- cuts

  let saveTimer: ReturnType<typeof setTimeout> | undefined;
  let pendingSave: (() => Promise<void>) | null = null;

  // Track names: double-click a name, or use the pencil, to change it.
  let naming = $state<{ idx: number; label: string; wholeGame: boolean } | null>(null);
  let nameError = $state('');

  function startNaming(idx: number, label: string) {
    naming = { idx, label, wholeGame: false };
    nameError = '';
  }

  async function saveName() {
    if (!clip || !naming) return;
    const n = naming;
    try {
      const r = await api.renameTrack(clip.id, n.idx, n.label, n.wholeGame);
      const t = clip.tracks.find((x) => x.idx === n.idx);
      if (t) t.label = n.label.trim();
      naming = null;
      if (n.wholeGame && r.changed > 1) notice = `Renamed in ${r.changed} ${clip.game} clips`;
    } catch (e) {
      nameError = (e as Error).message;
    }
  }

  function focusSelect(el: HTMLInputElement) {
    el.focus();
    el.select();
  }

  function nameKey(e: KeyboardEvent) {
    e.stopPropagation();
    if (e.key === 'Enter') saveName();
    if (e.key === 'Escape') naming = null;
  }

  function setSegments(next: seg.Segment[] | null, why = '', record = true) {
    if (!next) {
      if (why) notice = why;
      return;
    }
    if (record) checkpoint('cut');
    segments = next;
    notice = '';
    selected = Math.min(selected, next.length - 1);
    const list = seg.isWhole(next, durationMs) ? [] : next;
    pendingSave = async () => {
      pendingSave = null;
      try {
        await api.setSegments(id, list);
      } catch (e) {
        notice = e instanceof Error ? e.message : String(e);
      }
    };
    clearTimeout(saveTimer);
    saveTimer = setTimeout(() => void pendingSave?.(), 300);
  }

  function splitHere() {
    const next = seg.split(segments, nowMs);
    setSegments(next, 'Move the playhead inside a segment, at least half a second from its edges.');
    if (next) selected = seg.at(next, nowMs);
  }

  function removeSelected() {
    setSegments(seg.remove(segments, selected), 'The last segment cannot be removed.');
  }

  function moveSelected(dir: -1 | 1) {
    const next = seg.move(segments, selected, dir);
    if (next) {
      setSegments(next);
      selected += dir;
    }
  }

  const resetCuts = () => setSegments([{ startMs: 0, endMs: durationMs }]);

  // ---- timeline geometry

  let bar = $state<HTMLElement>();
  // The visible part of the clip. Zoomed out it is the whole clip.
  let view = $state<tl.View>({ startMs: 0, spanMs: 0 });
  const viewSpan = $derived(view.spanMs > 0 ? view.spanMs : durationMs);
  const zoomed = $derived(view.spanMs > 0 && view.spanMs < durationMs);
  const pct = (ms: number) => (viewSpan > 0 ? ((ms - view.startMs) / viewSpan) * 100 : 0);
  const pctLen = (ms: number) => (viewSpan > 0 ? (ms / viewSpan) * 100 : 0);
  function msAt(e: PointerEvent | MouseEvent, el: HTMLElement): number {
    const r = el.getBoundingClientRect();
    return view.startMs + ((e.clientX - r.left) / r.width) * viewSpan;
  }
  function zoomBy(factor: number, anchorMs = nowMs) {
    if (durationMs <= 0) return;
    const next = tl.zoom({ startMs: view.startMs, spanMs: viewSpan }, factor, anchorMs, durationMs);
    view = next.spanMs >= durationMs ? { startMs: 0, spanMs: 0 } : next;
  }
  const fit = () => (view = { startMs: 0, spanMs: 0 });
  // Ctrl and the wheel zoom at the pointer; the wheel alone pans when zoomed.
  function wheel(e: WheelEvent) {
    const lane = (e.target as HTMLElement).closest('.lane, .segbar, .ruler') as HTMLElement | null;
    if (!lane) return;
    if (e.ctrlKey || e.metaKey) {
      e.preventDefault();
      zoomBy(e.deltaY < 0 ? 1.25 : 0.8, msAt(e, lane));
    } else if (zoomed) {
      e.preventDefault();
      const d = (Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : e.deltaY) / lane.clientWidth;
      view = tl.clamp({ startMs: view.startMs + d * viewSpan, spanMs: view.spanMs }, durationMs);
    }
  }
  const rulerTicks = $derived(tl.ticks({ startMs: view.startMs, spanMs: viewSpan }));
  const tickStep = $derived(rulerTicks.length > 1 ? rulerTicks[1].ms - rulerTicks[0].ms : 1000);

  /** Press and drag on the ruler, a lane or the full-view bar to scrub. */
  function scrub(e: PointerEvent) {
    if (e.button !== 0) return;
    const el = e.currentTarget as HTMLElement;
    const at = (ev: PointerEvent) => {
      if (el.classList.contains('full-scrub')) {
        const r = el.getBoundingClientRect();
        return ((ev.clientX - r.left) / r.width) * durationMs;
      }
      return msAt(ev, el);
    };
    e.preventDefault();
    el.setPointerCapture(e.pointerId);
    seekMs(at(e));
    const move = (ev: PointerEvent) => seekMs(at(ev));
    const up = () => {
      el.removeEventListener('pointermove', move);
      el.removeEventListener('pointerup', up);
      el.removeEventListener('pointercancel', up);
    };
    el.addEventListener('pointermove', move);
    el.addEventListener('pointerup', up);
    el.addEventListener('pointercancel', up);
  }

  function clickBar(e: MouseEvent) {
    const ms = msAt(e, e.currentTarget as HTMLElement);
    const i = seg.at(segments, ms);
    if (i >= 0) selected = i;
    seekMs(ms);
  }

  function dragEdge(e: PointerEvent, i: number, edge: 'start' | 'end') {
    e.stopPropagation();
    e.preventDefault();
    const el = bar;
    if (!el) return;
    selected = i;
    checkpoint('drag');
    const target = e.currentTarget as HTMLElement;
    target.setPointerCapture(e.pointerId);
    const move = (ev: PointerEvent) => {
      segments = seg.setEdge(segments, i, edge, msAt(ev, el), durationMs);
      const s = segments[i];
      seekMs(edge === 'start' ? s.startMs : s.endMs - 1);
    };
    const up = () => {
      target.removeEventListener('pointermove', move);
      target.removeEventListener('pointerup', up);
      setSegments(segments, '', false);
    };
    target.addEventListener('pointermove', move);
    target.addEventListener('pointerup', up);
  }

  // ---- keyboard (optional; everything has a button)

  function key(e: KeyboardEvent) {
    if (exporting || bake || deleting) return;
    const t = e.target as HTMLElement;
    if (t.closest('input, textarea, select, [contenteditable]')) return;
    if ((e.ctrlKey || e.metaKey) && !e.altKey) {
      const k = e.key.toLowerCase();
      if (k === 'z' && !e.shiftKey) undo();
      else if (k === 'y' || (k === 'z' && e.shiftKey)) redo();
      else return;
      e.preventDefault();
      return;
    }
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    if (e.key === ' ') {
      e.preventDefault();
      toggle();
    } else if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
      e.preventDefault();
      step((e.key === 'ArrowLeft' ? -1 : 1) * (e.shiftKey ? 5000 : 1000));
    } else if (e.key === 's' || e.key === 'S') {
      splitHere();
    } else if (e.key === 'Delete') {
      // Same as the Delete button: the selected segment.
      removeSelected();
    } else if (/^[1-9]$/.test(e.key)) {
      const i = Number(e.key) - 1;
      if (i < gains.length) toggleMute(i);
    } else if (e.key === 'e' || e.key === 'E') {
      void openExport();
    } else if (e.key === ',' || e.key === '.') {
      frame(e.key === ',' ? -1 : 1);
    } else if (e.key === 'f' || e.key === 'F') {
      setFull(!full);
    }
  }
</script>

<svelte:window onkeydown={key} />
<svelte:document onfullscreenchange={fullscreenChanged} />

<div class="app">
  <Header back />

  <div class="body">
    <main>
      <div class="stage" class:full bind:this={stage}>
        <!-- svelte-ignore a11y_media_has_caption -->
        <video
          bind:this={video}
          muted
          playsinline
          preload="auto"
          onplaying={onPlaying}
          onpause={() => (playing = false)}
          onended={() => {
            playing = false;
            if (loop && player) {
              playIndex = 0;
              player.seek((preview ? segments[0].startMs : 0) / 1000);
              void player.play();
            }
          }}
          onclick={toggle}
        ></video>
        {#if error}
          <div class="overlay muted">{error}</div>
        {:else if waitingForCache && clip?.prepError}
          <div class="overlay" title={clip.prepError}>
            <p>Couldn't prepare this clip for playback. {explainError(clip.prepError)}</p>
            <button class="primary" onclick={() => clip && api.retryPrep(clip.id)}>Try again</button>
          </div>
        {:else if waitingForCache}
          <div class="overlay muted">
            Preparing this clip for playback{prepJob ? ` · ${Math.round(prepJob.progress * 100)}%` : ''}. It starts as
            soon as it is ready.
          </div>
        {:else if !ready}
          <div class="overlay muted mono">loading…</div>
        {/if}
        {#if full}
          <div class="full-bar">
            <button class="primary small" onclick={toggle} disabled={!ready}>{playing ? 'Pause' : 'Play'}</button>
            <span class="mono small">{seg.timecode(nowMs)} / {seg.timecode(durationMs)}</span>
            <!-- svelte-ignore a11y_no_static_element_interactions -->
            <div class="full-scrub" onpointerdown={scrub}>
              <div style:width="{durationMs ? (nowMs / durationMs) * 100 : 0}%"></div>
            </div>
            {#each clip?.tracks ?? [] as t, i (t.idx)}
              <button
                class="small tog"
                class:on={muted[i]}
                onclick={() => toggleMute(i)}
                aria-pressed={muted[i]}
                title="Mute {t.label}"
              >
                {t.label}
              </button>
            {/each}
            <button class="small" onclick={() => setFull(false)}>Exit full view</button>
          </div>
        {/if}
      </div>

      <div class="viewbar">
        <button class="small" onclick={() => prevId !== null && store.openClip(prevId)} disabled={prevId === null}>
          ‹ Previous clip
        </button>
        <button class="small" onclick={() => nextId !== null && store.openClip(nextId)} disabled={nextId === null}>
          Next clip ›
        </button>
        {#if at >= 0}<span class="muted small mono">{at + 1} of {order.length}</span>{/if}
        <div class="grow"></div>
        <button class="small" onclick={() => frame(-1)} disabled={!ready} title="Back one frame (comma)">
          ‹ Frame
        </button>
        <button class="small" onclick={() => frame(1)} disabled={!ready} title="Forward one frame (full stop)">
          Frame ›
        </button>
        <label class="small muted speed">
          Speed
          <select value={rate} onchange={(e) => setRate(Number(e.currentTarget.value))} disabled={!ready}>
            {#each RATES as r (r)}<option value={r}>{r}×</option>{/each}
          </select>
        </label>
        <label class="small muted speed" title="Listening volume. It is not saved in the clip's mix.">
          Volume
          <input
            class="volume"
            type="range"
            min="0"
            max="1"
            step="0.01"
            value={prefs.value.volume}
            oninput={(e) => setVolume(Number(e.currentTarget.value))}
            aria-label="Listening volume"
          />
        </label>
        <button class="small" onclick={() => setFull(true)} title="Fill the screen with the video (F)">
          Full view
        </button>
        <PanelToggle
          side="right"
          open={prefs.playerDetails}
          label="details"
          onclick={() => prefs.set({ playerDetails: !prefs.playerDetails })}
        />
      </div>

      <div class="transport">
        <button class="primary play" onclick={toggle} disabled={!ready} aria-label={playing ? 'Pause' : 'Play'}>
          {playing ? 'Pause' : 'Play'}
        </button>
        <span class="mono time">{seg.timecode(nowMs)} <span class="muted">/ {seg.timecode(durationMs)}</span></span>
        {#if cut}
          <span class="mono muted small">kept {seg.timecode(keptMs)}</span>
        {/if}
        <div class="sep"></div>
        <button onclick={splitHere} disabled={!ready}>Split</button>
        <button onclick={removeSelected} disabled={!ready || segments.length < 2} aria-label="Delete selected segment">
          Delete
        </button>
        <button onclick={() => moveSelected(-1)} disabled={selected <= 0} aria-label="Play selected segment earlier">
          ‹ Earlier
        </button>
        <button
          onclick={() => moveSelected(1)}
          disabled={selected >= segments.length - 1}
          aria-label="Play selected segment later"
        >
          Later ›
        </button>
        <button onclick={undo} disabled={!canUndo} title="Undo (Ctrl+Z)">Undo</button>
        <button onclick={redo} disabled={!canRedo} title="Redo (Ctrl+Y)">Redo</button>
        {#if cut}<button class="link" onclick={resetCuts}>Reset cuts</button>{/if}
        <span class="muted small notice" title={notice}>{notice}</span>
        {#if saveMode}
          <button onclick={openBake} disabled={!clip}>Bake…</button>
        {/if}
        <button class="primary" onclick={openExport} disabled={!clip || clip.fileMissing}>Export…</button>
      </div>

      <section class="panel tracks">
        <span class="title">Tracks</span>
        <span class="mix-actions">
          <button onclick={() => zoomBy(0.5)} disabled={!zoomed} title="Zoom out (Ctrl and wheel)">−</button>
          <button
            onclick={() => zoomBy(2)}
            disabled={durationMs <= 2000 || (zoomed && viewSpan <= 2000)}
            title="Zoom in (Ctrl and wheel)"
          >
            +
          </button>
          <button onclick={fit} disabled={!zoomed}>Fit</button>
          <button onclick={resetMix} disabled={mixIsFlat} title="Every track at 100 percent and unmuted">
            Reset mix
          </button>
        </span>
        <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
        <div class="ruler" onpointerdown={scrub} onwheel={wheel}>
          {#each rulerTicks.filter((t) => pct(t.ms) < 95) as t (t.ms)}
            <span class="tick mono" style:left="{pct(t.ms)}%">{tl.label(t.ms, tickStep)}</span>
          {/each}
        </div>
        <div
          class="grid"
          style:grid-template-rows="repeat({gains.length}, {gains.length > 3 ? 40 : 56}px) 34px"
          onwheel={wheel}
        >
          {#each clip?.tracks ?? [] as t, i (t.idx)}
            {@const gone = muted[i] || (anySolo && !solo[i])}
            <div class="controls" style:grid-row={i + 1}>
              <span class="swatch" style:background={trackColor(i)}></span>
              <!-- svelte-ignore a11y_no_static_element_interactions -->
              <span
                class="label"
                class:gone
                title="{t.label}. Double-click to rename."
                ondblclick={() => startNaming(t.idx, t.label)}
              >
                {t.label}
              </span>
              {#if naming?.idx === t.idx}
                <div class="naming" class:up={i > 0} role="dialog" aria-label="Rename track">
                  <input bind:value={naming.label} maxlength="40" use:focusSelect onkeydown={nameKey} />
                  {#if clip?.game}
                    <label class="whole">
                      <input type="checkbox" bind:checked={naming.wholeGame} />
                      Use for all {clip.game} clips
                    </label>
                  {/if}
                  {#if nameError}<p class="err">{nameError}</p>{/if}
                  <div class="row">
                    <button onclick={() => (naming = null)}>Cancel</button>
                    <button class="primary" onclick={saveName} disabled={!naming.label.trim()}>Rename</button>
                  </div>
                </div>
              {/if}
              <button
                class="tog"
                class:on={muted[i]}
                onclick={() => toggleMute(i)}
                aria-pressed={muted[i]}
                title="Mute"
              >
                M
              </button>
              <button class="tog" class:on={solo[i]} onclick={() => toggleSolo(i)} aria-pressed={solo[i]} title="Solo">
                S
              </button>
              <input
                type="range"
                min="0"
                max="2"
                step="0.01"
                value={gains[i]}
                oninput={(e) => setGain(i, Number(e.currentTarget.value))}
                ondblclick={() => setGain(i, 1)}
                aria-label="Volume for {t.label}"
              />
              <span class="mono pct">{Math.round((gains[i] ?? 1) * 100)}%</span>
              <span class="meter">
                <span
                  style:height="{Math.min(1, (levels[i] ?? 0) * 1.4) * 100}%"
                  style:background={gone ? 'var(--line-strong)' : trackColor(i)}
                ></span>
              </span>
            </div>
            <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
            <div class="lane" style:grid-row={i + 1} class:gone onpointerdown={scrub}>
              <Waveform
                peaks={waves?.tracks[i] ?? null}
                peaksPerSecond={waves?.peaksPerSecond ?? 1}
                {durationMs}
                {segments}
                color={trackColor(i)}
                viewStartMs={view.startMs}
                viewMs={viewSpan}
              />
            </div>
          {/each}

          <div class="controls seglabel" style:grid-row={gains.length + 1}>
            <span class="muted small">Segments <span class="mono">{segments.length}</span></span>
            <label class="check muted small" title="Jump over the parts that are cut away">
              <input type="checkbox" bind:checked={preview} /> Skip cut parts
            </label>
            <label class="check muted small" title="Start again from the beginning at the end">
              <input type="checkbox" bind:checked={loop} /> Loop
            </label>
          </div>
          <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
          <div class="segbar" style:grid-row={gains.length + 1} bind:this={bar} onclick={clickBar}>
            {#each segments as s, i (`${s.startMs}-${i}`)}
              <div
                class="seg"
                class:sel={i === selected}
                style:left="{pct(s.startMs)}%"
                style:width="{pctLen(s.endMs - s.startMs)}%"
                title="{seg.timecode(s.startMs)} to {seg.timecode(s.endMs)}"
              >
                <span class="handle start" onpointerdown={(e) => dragEdge(e, i, 'start')}></span>
                {#if segments.length > 1}<span class="num mono">{i + 1}</span>{/if}
                <span class="handle end" onpointerdown={(e) => dragEdge(e, i, 'end')}></span>
              </div>
            {/each}
          </div>

          <div class="playhead-layer" style:grid-row="1 / {gains.length + 2}">
            <div class="playhead" style:left="{pct(nowMs)}%"></div>
          </div>
        </div>
      </section>
    </main>

    {#if prefs.playerDetails}
      <aside class="panel drawer">
        <span class="title">Details</span>
        <div class="scroll">
          {#if clip}
            <ClipEditor {clip} />
            <div class="facts"><ClipFacts {clip} /></div>
            <button class="link remove" onclick={() => (deleting = true)}>Remove from library…</button>
            {#if exports.length}
              <div class="exports">
                <div class="heading">Exports</div>
                {#each exports as x (x.id)}
                  <div class="xrow">
                    <div class="mono xpath" class:gone={!x.exists} title={x.filePath}>
                      {x.filePath.split(/[\\/]/).pop()}{x.exists ? '' : ' (moved or deleted)'}
                    </div>
                    {#if x.exists && store.library?.canReveal}
                      <button
                        class="small"
                        onclick={() => fileAction(() => api.reveal({ target: 'export', id: x.id }))}
                      >
                        Show
                      </button>
                      <button
                        class="small"
                        title="Copy the file, then paste it into a chat or a folder"
                        onclick={() =>
                          fileAction(
                            () => api.copyFile({ target: 'export', id: x.id }),
                            'Copied. Paste it into a chat or a folder.',
                          )}
                      >
                        Copy
                      </button>
                    {/if}
                  </div>
                {/each}
                <div class="mono muted tiny" title={exports[0].filePath}>
                  in {exports[0].filePath.replace(/[\\/][^\\/]*$/, '')}
                </div>
                {#if store.library?.canReveal}
                  <button class="small" onclick={() => fileAction(() => api.reveal({ target: 'exports' }))}>
                    Open exports folder
                  </button>
                {/if}
              </div>
            {/if}
          {/if}
        </div>
      </aside>
    {/if}
  </div>
</div>

{#if exporting && clip}
  <ExportDialog
    {clip}
    mix={liveMix}
    segmentCount={segments.length}
    onclose={() => (exporting = false)}
    ondone={(msg) => {
      exporting = false;
      notice = msg;
    }}
  />
{/if}

{#if bake}
  {@const b = bake}
  <Confirm
    title="Bake edits into the file"
    action={b.changes ? 'Bake' : 'Nothing to bake'}
    danger
    busy={busy || !b.changes}
    onconfirm={runBake}
    oncancel={() => (bake = null)}
  >
    <p>
      The library file is replaced by one with only the kept parts (<span class="mono">{seg.timecode(b.keptMs)}</span>
      of <span class="mono">{seg.timecode(b.durationMs)}</span>) and the saved mix. {b.tracksAfter < b.tracksBefore
        ? `${b.tracksBefore - b.tracksAfter} muted track${b.tracksBefore - b.tracksAfter === 1 ? '' : 's'} will be dropped.`
        : ''}
    </p>
    <p>
      Size: <span class="mono">{b.currentBytes === null ? 'unknown' : bytes(b.currentBytes)}</span> now, about
      <span class="mono">{b.expectedBytes === null ? 'unknown' : bytes(b.expectedBytes)}</span> after.
    </p>
    <div class="bake-mode">
      <label>
        <input type="radio" bind:group={bakeMode} value="fast" onchange={loadBake} /> Fast: copies the video, cuts snap to
        keyframes
      </label>
      <label>
        <input type="radio" bind:group={bakeMode} value="accurate" onchange={loadBake} /> Frame-accurate: re-encodes the video
        once, a small permanent quality loss
      </label>
    </div>
    <p class="warn">
      {b.keepPreviousDays > 0
        ? `The current file is kept in the library trash for ${b.keepPreviousDays} day${b.keepPreviousDays === 1 ? '' : 's'}, then deleted.`
        : 'The current file is deleted. The cut parts and dropped tracks cannot be recovered.'}
    </p>
  </Confirm>
{/if}

{#if deleting && clip}
  <Confirm
    title="Remove from library"
    action="Remove clip"
    danger
    {busy}
    onconfirm={runDelete}
    oncancel={() => (deleting = false)}
  >
    <p>
      “{clip.name}” leaves the library with its people, tags, cuts and mix. Exports already made are not touched.
    </p>
    <p>The library file moves to the library's trash folder, where you can still get it back.</p>
  </Confirm>
{/if}

<style>
  .mix-actions {
    position: absolute;
    top: -11px;
    right: 12px;
    display: flex;
    gap: 6px;
    padding: 0 6px;
    background: var(--bg);
  }
  .mix-actions button {
    font-size: 12px;
    padding: 1px 10px;
  }
  .remove {
    margin-top: 14px;
    color: var(--muted);
    font-size: 12px;
    padding: 0;
  }
  .remove:hover {
    color: var(--bad);
  }
  .bake-mode {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .bake-mode label {
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .bake-mode input {
    accent-color: var(--accent);
  }
  .warn {
    color: var(--warn);
  }
  .app {
    height: 100%;
    display: flex;
    flex-direction: column;
  }
  .body {
    flex: 1;
    min-height: 0;
    display: flex;
    gap: 16px;
    padding: 6px 16px 12px;
  }
  main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .stage {
    position: relative;
    flex: 1;
    min-height: 120px;
    background: #000;
    border: 1px solid var(--line);
    border-radius: var(--radius);
    overflow: hidden;
  }
  video {
    width: 100%;
    height: 100%;
    object-fit: contain;
    display: block;
  }
  .overlay {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    flex-direction: column;
    gap: 12px;
    padding: 24px;
    text-align: center;
  }
  .overlay p {
    margin: 0;
  }
  .facts {
    display: flex;
    flex-direction: column;
    gap: 10px;
    margin: 14px 0;
  }
  .stage.full {
    position: fixed;
    inset: 0;
    z-index: 50;
    border: 0;
    border-radius: 0;
  }
  .full-bar {
    position: absolute;
    left: 12px;
    right: 12px;
    bottom: 12px;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 10px;
    border: 1px solid var(--line);
    border-radius: var(--radius);
    background: rgba(14, 15, 17, 0.85);
    opacity: 0;
    transition: opacity 0.2s;
  }
  .stage.full:hover .full-bar,
  .full-bar:focus-within {
    opacity: 1;
  }
  .full-bar .small {
    flex: none;
    white-space: nowrap;
    font-size: 12px;
    padding: 2px 8px;
  }
  .full-bar .tog.on {
    color: var(--muted);
    text-decoration: line-through;
  }
  .full-scrub {
    flex: 1;
    height: 8px;
    border-radius: var(--radius);
    background: var(--line-strong);
    cursor: pointer;
    overflow: hidden;
  }
  .full-scrub div {
    height: 100%;
    background: var(--accent);
  }
  .volume {
    width: 80px;
    accent-color: var(--accent);
  }
  .viewbar {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: -4px;
  }
  .viewbar .small {
    font-size: 12px;
  }
  .viewbar button.small {
    padding: 1px 8px;
  }
  .viewbar .grow {
    flex: 1;
  }
  .speed {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .speed select {
    font-size: 12px;
    background: var(--raised);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius);
    color: var(--text);
    padding: 1px 4px;
  }
  .transport {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .play {
    min-width: 72px;
  }
  .time {
    font-size: 13px;
    min-width: 150px;
  }
  .sep {
    width: 1px;
    height: 20px;
    background: var(--line);
    margin: 0 4px;
  }
  .muted {
    color: var(--muted);
  }
  .small {
    font-size: 12px;
  }
  /* Takes the free space and never pushes the buttons to a new row. */
  .notice {
    flex: 1 1 0;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    text-align: right;
  }
  .link {
    border: 0;
    background: none;
    color: var(--muted);
  }
  .link:hover {
    color: var(--text);
  }
  .check {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .tracks {
    flex: 0 1 auto;
    min-height: 150px;
    display: flex;
    flex-direction: column;
  }
  .grid {
    position: relative;
    min-height: 0;
    overflow-y: auto;
    overflow-x: hidden;
    display: grid;
    grid-template-columns: 300px 1fr;
    column-gap: 12px;
    row-gap: 4px;
  }
  .controls {
    position: relative;
    grid-column: 1;
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .swatch {
    width: 4px;
    height: 28px;
    border-radius: var(--radius);
    flex: none;
  }
  .label {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13px;
  }
  .label {
    cursor: text;
  }
  .naming {
    position: absolute;
    top: 46px;
    left: 0;
    z-index: 20;
    width: 260px;
    padding: 10px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    background: var(--raised);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius);
  }
  .naming.up {
    top: auto;
    bottom: 46px;
  }
  .naming .whole {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    color: var(--muted);
  }
  .naming .row {
    display: flex;
    justify-content: flex-end;
    gap: 6px;
  }
  .naming .err {
    margin: 0;
    font-size: 12px;
    color: var(--bad);
  }
  .label.gone {
    color: var(--muted);
  }
  .tog {
    width: 26px;
    padding: 2px 0;
    font-size: 12px;
    font-weight: 600;
  }
  .tog.on {
    border-color: var(--accent);
    color: var(--accent);
  }
  input[type='range'] {
    width: 80px;
  }
  .pct {
    width: 38px;
    text-align: right;
    font-size: 12px;
    color: var(--muted);
  }
  .meter {
    width: 6px;
    height: 28px;
    background: var(--raised);
    border-radius: var(--radius);
    overflow: hidden;
    display: flex;
    flex-direction: column-reverse;
  }
  .meter span {
    display: block;
    width: 100%;
  }
  .lane {
    grid-column: 2;
    background: #17181a;
    border-radius: var(--radius);
    cursor: pointer;
    min-width: 0;
    overflow: hidden;
  }
  .lane.gone {
    opacity: 0.4;
  }
  .seglabel {
    gap: 12px;
    padding-left: 10px;
    position: sticky;
    bottom: 0;
    background: var(--panel);
  }
  .ruler {
    position: relative;
    height: 16px;
    margin-left: 312px;
    overflow: hidden;
    cursor: pointer;
  }
  .tick {
    position: absolute;
    top: 0;
    padding-left: 3px;
    border-left: 1px solid var(--line-strong);
    font-size: 10px;
    color: var(--muted);
    line-height: 14px;
    white-space: nowrap;
  }
  .segbar {
    grid-column: 2;
    /* Stays in view when many tracks scroll. */
    position: sticky;
    bottom: 0;
    overflow: hidden;
    background: #17181a;
    border-radius: var(--radius);
    cursor: pointer;
  }
  .seg {
    position: absolute;
    top: 3px;
    bottom: 3px;
    background: rgba(111, 211, 180, 0.18);
    border: 1px solid rgba(111, 211, 180, 0.45);
    border-radius: var(--radius);
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .seg.sel {
    background: rgba(111, 211, 180, 0.32);
    border-color: var(--accent);
  }
  .num {
    font-size: 11px;
    color: #b9ecda;
  }
  .handle {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 8px;
    cursor: ew-resize;
  }
  .handle.start {
    left: -4px;
  }
  .handle.end {
    right: -4px;
  }
  .playhead-layer {
    grid-column: 2;
    position: relative;
    overflow: hidden;
    pointer-events: none;
  }
  .playhead {
    position: absolute;
    top: -2px;
    bottom: -2px;
    width: 1px;
    background: var(--text);
  }
  .xrow {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .xrow .xpath {
    flex: 1;
    min-width: 0;
  }
  .exports {
    margin-top: 16px;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .heading {
    color: var(--muted);
    font-size: 12px;
    font-weight: 600;
    letter-spacing: 0.8px;
    text-transform: uppercase;
    padding-bottom: 4px;
  }
  .xpath {
    font-size: 12px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .xpath.gone {
    color: var(--muted);
  }
  .tiny {
    font-size: 11px;
    word-break: break-all;
  }
  .drawer {
    width: 320px;
    flex: none;
    display: flex;
    flex-direction: column;
    padding: 20px 16px 16px;
  }
</style>

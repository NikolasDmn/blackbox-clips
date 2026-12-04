import { beforeEach, describe, expect, it } from 'vitest';
import {
  MultiTrackPlayer,
  effectiveGain,
  type AudioBackend,
  type TrackHandle,
  type VideoClock,
} from './MultiTrackPlayer';

class FakeVideo implements VideoClock {
  currentTime = 0;
  paused = true;
  seeking = false;
  private rate = 1;
  private listeners = new Map<string, Set<() => void>>();

  get playbackRate() {
    return this.rate;
  }
  set playbackRate(r: number) {
    this.rate = r;
    this.emit('ratechange');
  }
  async play() {
    this.paused = false;
    this.emit('playing');
  }
  pause() {
    this.paused = true;
    this.emit('pause');
  }
  seekTo(t: number) {
    this.seeking = true;
    this.currentTime = t;
    this.emit('seeking');
    this.seeking = false;
    this.emit('seeked');
  }
  addEventListener(type: string, fn: () => void) {
    if (!this.listeners.has(type)) this.listeners.set(type, new Set());
    this.listeners.get(type)!.add(fn);
  }
  removeEventListener(type: string, fn: () => void) {
    this.listeners.get(type)?.delete(fn);
  }
  emit(type: string) {
    for (const fn of this.listeners.get(type) ?? []) fn();
  }
  listenerCount() {
    return [...this.listeners.values()].reduce((n, s) => n + s.size, 0);
  }
}

class FakeTrack implements TrackHandle {
  starts: { offset: number; rate: number }[] = [];
  playing = false;
  pos = 0;
  gain = 1;
  disposed = false;
  start(offset: number, rate: number) {
    this.starts.push({ offset, rate });
    this.playing = true;
    this.pos = offset;
  }
  stop() {
    this.playing = false;
  }
  position() {
    return this.playing ? this.pos : null;
  }
  setGain(g: number) {
    this.gain = g;
  }
  level() {
    return 0;
  }
  dispose() {
    this.disposed = true;
  }
}

class FakeBackend implements AudioBackend {
  readonly name = 'fake';
  tracks: FakeTrack[] = [];
  resumed = 0;
  disposed = false;
  constructor(private n: number) {}
  async load(urls: string[]) {
    expect(urls.length).toBe(this.n);
    this.tracks = urls.map(() => new FakeTrack());
    return this.tracks;
  }
  async resume() {
    this.resumed++;
  }
  outputLatency() {
    return 0;
  }
  dispose() {
    this.disposed = true;
  }
}

const urls = (n: number) => Array.from({ length: n }, (_, i) => `a${i}.m4a`);

describe('MultiTrackPlayer', () => {
  let video: FakeVideo;
  let backend: FakeBackend;
  let player: MultiTrackPlayer;
  let clock: number;
  let tick: () => void;

  async function setup(n: number, opts = {}) {
    video = new FakeVideo();
    backend = new FakeBackend(n);
    clock = 0;
    player = new MultiTrackPlayer(video, backend, {
      now: () => clock,
      every: (fn) => {
        tick = fn;
        return () => {};
      },
      ...opts,
    });
    await player.load(urls(n));
  }

  /** Advance time; tracks follow the video exactly unless skewed. */
  function advance(ms: number, skew: number[] = []) {
    clock += ms;
    video.currentTime += ms / 1000;
    backend.tracks.forEach((t, i) => {
      if (t.playing) t.pos += ms / 1000 + (skew[i] ?? 0) / 1000;
    });
  }

  beforeEach(() => setup(3));

  it('handles any number of tracks', async () => {
    for (const n of [1, 2, 7]) {
      await setup(n);
      await player.play();
      expect(backend.tracks).toHaveLength(n);
      expect(backend.tracks.every((t) => t.playing)).toBe(true);
    }
  });

  it('starts every track at the video time when playback starts', async () => {
    video.currentTime = 12.5;
    await player.play();
    expect(backend.resumed).toBe(1);
    for (const t of backend.tracks) expect(t.starts).toEqual([{ offset: 12.5, rate: 1 }]);
  });

  it('stops on pause and waiting, and restarts on playing', async () => {
    await player.play();
    player.pause();
    expect(backend.tracks.some((t) => t.playing)).toBe(false);
    await player.play();
    video.emit('waiting');
    expect(backend.tracks.some((t) => t.playing)).toBe(false);
    video.emit('playing');
    expect(backend.tracks.every((t) => t.playing)).toBe(true);
  });

  it('restarts all tracks at the new position after a seek while playing', async () => {
    await player.play();
    advance(500);
    video.seekTo(40);
    for (const t of backend.tracks) expect(t.starts.at(-1)).toEqual({ offset: 40, rate: 1 });
    expect(player.stats().lastSeekRestartMs).toBe(0);
  });

  it('does not start audio when seeking while paused', async () => {
    video.seekTo(10);
    expect(backend.tracks.every((t) => t.starts.length === 0)).toBe(true);
  });

  it('ignores a second playing event while already running', async () => {
    await player.play();
    video.emit('playing');
    for (const t of backend.tracks) expect(t.starts).toHaveLength(1);
  });

  it('restarts tracks at the new rate', async () => {
    await player.play();
    video.currentTime = 3;
    player.setRate(1.5);
    for (const t of backend.tracks) expect(t.starts.at(-1)).toEqual({ offset: 3, rate: 1.5 });
  });

  it('records drift without resyncing below the threshold', async () => {
    await player.play();
    advance(300);
    advance(100, [0, 30, -20]);
    tick();
    const s = player.stats();
    expect(s.resyncs).toBe(0);
    expect(s.lastMs[0]).toBeCloseTo(0);
    expect(s.lastMs[1]).toBeCloseTo(30);
    expect(s.lastMs[2]).toBeCloseTo(-20);
    expect(s.maxMs).toBeCloseTo(30);
  });

  it('resyncs only the track that drifted past the threshold', async () => {
    await player.play();
    advance(300);
    advance(100, [0, 45, 0]);
    tick();
    // One reading over the threshold is not enough.
    expect(player.stats().resyncs).toBe(0);
    advance(100);
    tick();
    expect(player.stats().resyncs).toBe(1);
    expect(backend.tracks[1].starts).toHaveLength(2);
    expect(backend.tracks[1].starts[1].offset).toBeCloseTo(video.currentTime);
    expect(backend.tracks[0].starts).toHaveLength(1);
  });

  it('ignores a single noisy reading', async () => {
    await player.play();
    advance(300);
    advance(100, [0, 60, 0]);
    tick();
    advance(100, [0, -60, 0]);
    tick();
    advance(100);
    tick();
    expect(player.stats().resyncs).toBe(0);
    expect(backend.tracks[1].starts).toHaveLength(1);
  });

  it('can resync on the first reading when asked', async () => {
    await setup(1, { resyncAfter: 1 });
    await player.play();
    advance(300);
    advance(100, [45]);
    tick();
    expect(player.stats().resyncs).toBe(1);
  });

  it('does not measure tracks that are still settling', async () => {
    await player.play();
    advance(100, [0, 500, 0]);
    tick();
    expect(player.stats().samples).toBe(0);
    expect(player.stats().resyncs).toBe(0);
  });

  it('skips tracks that have ended', async () => {
    await player.play();
    advance(300);
    backend.tracks[2].playing = false;
    tick();
    expect(player.stats().samples).toBe(2);
    expect(player.stats().lastMs[2]).toBeNull();
  });

  it('applies the A/V offset to start and drift', async () => {
    await setup(2, { avOffsetMs: 100 });
    video.currentTime = 5;
    await player.play();
    expect(backend.tracks[0].starts[0].offset).toBeCloseTo(4.9);
    advance(300);
    tick();
    expect(player.stats().maxMs).toBeCloseTo(0);
  });

  it('computes mute and solo gains', () => {
    player.setGain(0, 1.5);
    player.setGain(1, 0.5);
    expect(backend.tracks.map((t) => t.gain)).toEqual([1.5, 0.5, 1]);
    player.setMuted(0, true);
    expect(backend.tracks[0].gain).toBe(0);
    player.setSolo(2, true);
    expect(backend.tracks.map((t) => t.gain)).toEqual([0, 0, 1]);
    player.setSolo(1, true);
    expect(backend.tracks.map((t) => t.gain)).toEqual([0, 0.5, 1]);
    player.setSolo(1, false);
    player.setSolo(2, false);
    player.setMuted(0, false);
    expect(backend.tracks.map((t) => t.gain)).toEqual([1.5, 0.5, 1]);
  });

  it('scales every track by the listening volume', () => {
    player.setGain(0, 1.5);
    player.setMuted(2, true);
    player.setVolume(0.5);
    expect(backend.tracks.map((t) => t.gain)).toEqual([0.75, 0.5, 0]);
    player.setVolume(2);
    expect(backend.tracks.map((t) => t.gain)).toEqual([1.5, 1, 0]);
  });

  it('clamps gain to 0 to 200 percent', () => {
    expect(effectiveGain({ gain: 3, muted: false, solo: false }, false)).toBe(2);
    expect(effectiveGain({ gain: -1, muted: false, solo: false }, false)).toBe(0);
    expect(effectiveGain({ gain: 1, muted: true, solo: true }, true)).toBe(0);
  });

  it('computes p95 and mean from samples', async () => {
    await player.play();
    advance(300);
    for (let i = 0; i < 20; i++) {
      advance(100, [i === 19 ? 35 : 1, 0, 0]);
      tick();
    }
    const s = player.stats();
    expect(s.samples).toBe(60);
    expect(s.p95Ms).toBeLessThan(35);
    expect(s.maxMs).toBeGreaterThanOrEqual(35);
  });

  it('detaches and disposes on destroy', async () => {
    await player.play();
    player.destroy();
    expect(video.listenerCount()).toBe(0);
    expect(backend.disposed).toBe(true);
    expect(backend.tracks.every((t) => t.disposed && !t.playing)).toBe(true);
  });
});

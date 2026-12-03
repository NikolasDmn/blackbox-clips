import { describe, expect, it } from 'vitest';
import { HybridTrack } from './hybrid';
import type { TrackHandle } from './MultiTrackPlayer';

class Fake implements TrackHandle {
  log: string[] = [];
  playing = false;
  pos = 0;
  gain = 1;
  disposed = false;
  start(offset: number, rate: number) {
    this.log.push(`start ${offset} ${rate}`);
    this.playing = true;
    this.pos = offset;
  }
  stop() {
    this.log.push('stop');
    this.playing = false;
  }
  position() {
    return this.playing ? this.pos : null;
  }
  setGain(g: number) {
    this.gain = g;
  }
  level() {
    return this.gain;
  }
  dispose() {
    this.disposed = true;
    this.playing = false;
  }
}

function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const flush = () => new Promise((r) => setTimeout(r, 0));

describe('HybridTrack', () => {
  it('plays from the first handle until the upgrade arrives', () => {
    const first = new Fake();
    const t = new HybridTrack(first, deferred<TrackHandle | null>().promise);
    t.start(3, 1);
    first.pos = 3.5;
    expect(t.position()).toBe(3.5);
    expect(t.upgraded).toBe(false);
  });

  it('switches while playing at the current position with a crossfade', async () => {
    const first = new Fake();
    const next = new Fake();
    const up = deferred<TrackHandle | null>();
    const pending: (() => void)[] = [];
    const t = new HybridTrack(first, up.promise, { later: (fn) => pending.push(fn) });
    t.setGain(0.5);
    t.start(10, 1.5);
    first.pos = 12.25;

    up.resolve(next);
    await flush();

    expect(t.upgraded).toBe(true);
    expect(next.log).toEqual(['start 12.25 1.5']);
    expect(next.gain).toBe(0.5);
    expect(first.gain).toBe(0);
    expect(first.disposed).toBe(false);
    pending.forEach((fn) => fn());
    expect(first.disposed).toBe(true);
    expect(t.position()).toBe(12.25);
  });

  it('switches while stopped without starting anything', async () => {
    const first = new Fake();
    const next = new Fake();
    const up = deferred<TrackHandle | null>();
    const t = new HybridTrack(first, up.promise);
    t.setGain(1.5);
    up.resolve(next);
    await flush();
    expect(next.log).toEqual([]);
    expect(next.gain).toBe(1.5);
    expect(first.disposed).toBe(true);
    t.start(1, 1);
    expect(next.log).toEqual(['start 1 1']);
  });

  it('stops the fading handle at once on a seek', async () => {
    const first = new Fake();
    const next = new Fake();
    const up = deferred<TrackHandle | null>();
    const t = new HybridTrack(first, up.promise, { later: () => {} });
    t.start(0, 1);
    up.resolve(next);
    await flush();
    expect(first.playing).toBe(true);
    t.stop();
    expect(first.playing).toBe(false);
    expect(next.playing).toBe(false);
  });

  it('keeps the first handle when the upgrade fails or is skipped', async () => {
    for (const outcome of ['reject', 'null'] as const) {
      const first = new Fake();
      const up = deferred<TrackHandle | null>();
      const t = new HybridTrack(first, up.promise);
      if (outcome === 'reject') up.reject(new Error('decode failed'));
      else up.resolve(null);
      await flush();
      expect(t.upgraded).toBe(false);
      t.start(2, 1);
      expect(first.log).toEqual(['start 2 1']);
    }
  });

  it('disposes a late upgrade after the track is gone', async () => {
    const first = new Fake();
    const next = new Fake();
    const up = deferred<TrackHandle | null>();
    const t = new HybridTrack(first, up.promise);
    t.dispose();
    up.resolve(next);
    await flush();
    expect(first.disposed).toBe(true);
    expect(next.disposed).toBe(true);
  });
});

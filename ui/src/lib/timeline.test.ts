import { describe, expect, it } from 'vitest';
import { clamp, follow, label, ticks, zoom } from './timeline';

describe('timeline', () => {
  const D = 300_000;
  it('zooms around the anchor', () => {
    const v = zoom({ startMs: 0, spanMs: D }, 2, 150_000, D);
    expect(v).toEqual({ startMs: 75_000, spanMs: 150_000 });
    const out = zoom(v, 0.25, 150_000, D);
    expect(out).toEqual({ startMs: 0, spanMs: D });
  });
  it('never zooms past two seconds or outside the clip', () => {
    expect(zoom({ startMs: 0, spanMs: 3000 }, 10, 0, D).spanMs).toBe(2000);
    expect(clamp({ startMs: -5, spanMs: 10_000 }, D).startMs).toBe(0);
    expect(clamp({ startMs: D, spanMs: 10_000 }, D).startMs).toBe(D - 10_000);
  });
  it('follows the playhead', () => {
    expect(follow({ startMs: 0, spanMs: 10_000 }, 5000, D).startMs).toBe(0);
    expect(follow({ startMs: 0, spanMs: 10_000 }, 20_000, D).startMs).toBe(19_000);
  });
  it('picks round ticks', () => {
    const t = ticks({ startMs: 0, spanMs: 60_000 });
    expect(t.map((x) => x.ms)).toEqual([0, 10_000, 20_000, 30_000, 40_000, 50_000, 60_000]);
    expect(label(65_000, 5000)).toBe('1:05');
    expect(label(12_500, 500)).toBe('0:12.5');
  });
});

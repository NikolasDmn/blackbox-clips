import { describe, expect, it } from 'vitest';
import { edgeBounds, follow, isWhole, kept, keptMs, move, remove, setEdge, split, timecode } from './segments';

const s = (startMs: number, endMs: number) => ({ startMs, endMs });

describe('segment editing', () => {
  it('treats no segments as the whole clip', () => {
    expect(kept([], 60000)).toEqual([s(0, 60000)]);
    expect(isWhole([], 60000)).toBe(true);
    expect(isWhole([s(0, 60000)], 60000)).toBe(true);
    expect(isWhole([s(0, 50000)], 60000)).toBe(false);
  });

  it('splits at the playhead unless a half is too short', () => {
    expect(split([s(0, 60000)], 10000)).toEqual([s(0, 10000), s(10000, 60000)]);
    expect(split([s(0, 60000)], 300)).toBeNull();
    expect(split([s(0, 60000)], 59800)).toBeNull();
    expect(split([s(0, 10000), s(20000, 30000)], 15000)).toBeNull();
    // A split keeps the pieces where the original was in playback order.
    expect(split([s(20000, 30000), s(0, 10000)], 5000)).toEqual([s(20000, 30000), s(0, 5000), s(5000, 10000)]);
  });

  it('removes and reorders, but never removes the last segment', () => {
    const list = [s(0, 1000), s(2000, 3000), s(4000, 5000)];
    expect(remove(list, 1)).toEqual([s(0, 1000), s(4000, 5000)]);
    expect(remove([s(0, 1000)], 0)).toBeNull();
    expect(move(list, 0, 1)).toEqual([s(2000, 3000), s(0, 1000), s(4000, 5000)]);
    expect(move(list, 0, -1)).toBeNull();
    expect(move(list, 2, 1)).toBeNull();
  });

  it('clamps dragged edges to neighbours, the clip and the minimum length', () => {
    const list = [s(5000, 10000), s(0, 2000), s(12000, 20000)];
    expect(edgeBounds(list, 0, 30000)).toEqual([2000, 12000]);
    expect(setEdge(list, 0, 'start', 1000, 30000)[0]).toEqual(s(2000, 10000));
    expect(setEdge(list, 0, 'start', 9900, 30000)[0]).toEqual(s(9500, 10000));
    expect(setEdge(list, 0, 'end', 15000, 30000)[0]).toEqual(s(5000, 12000));
    expect(setEdge(list, 2, 'end', 99999, 30000)[2]).toEqual(s(12000, 30000));
    expect(keptMs(list)).toBe(15000);
  });
});

describe('preview playback', () => {
  const list = [s(30000, 40000), s(0, 5000), s(10000, 12000)];

  it('stays inside the current segment', () => {
    expect(follow(list, 0, 35000)).toEqual({ index: 0 });
  });

  it('jumps to the next segment in list order at the end of one', () => {
    expect(follow(list, 0, 40010)).toEqual({ index: 1, seekMs: 0 });
    expect(follow(list, 1, 5000)).toEqual({ index: 2, seekMs: 10000 });
    expect(follow(list, 2, 12050)).toEqual({ index: 2, stop: true });
  });

  it('follows the user when they seek, and skips cut parts', () => {
    expect(follow(list, 0, 11000)).toEqual({ index: 2 });
    expect(follow(list, 0, 7000)).toEqual({ index: 2, seekMs: 10000 });
    expect(follow(list, 1, 20000)).toEqual({ index: 0, seekMs: 30000 });
    expect(follow(list, 1, 50000)).toEqual({ index: 2, stop: true });
  });

  it('formats timecodes', () => {
    expect(timecode(62345)).toBe('1:02.345');
    expect(timecode(-5)).toBe('0:00.000');
  });
});

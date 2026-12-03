// Pure editing and preview logic for the parts of a clip to keep. A list is in
// playback order; times are source milliseconds. The rules match the core:
// at least MIN_MS long, inside the clip, no overlap.

export interface Segment {
  startMs: number;
  endMs: number;
}

export const MIN_MS = 500;

/** The saved list, or one segment for the whole clip when nothing is cut. */
export function kept(segments: Segment[], durationMs: number): Segment[] {
  return segments.length ? segments.map((s) => ({ ...s })) : [{ startMs: 0, endMs: durationMs }];
}

/** True when the list keeps the whole clip in one piece. */
export function isWhole(segments: Segment[], durationMs: number): boolean {
  return (
    segments.length === 0 || (segments.length === 1 && segments[0].startMs === 0 && segments[0].endMs === durationMs)
  );
}

/** Index of the segment that contains `ms`, or -1. */
export function at(segments: Segment[], ms: number): number {
  return segments.findIndex((s) => ms >= s.startMs && ms < s.endMs);
}

/** Split the segment under `ms` in two. Null if both halves would be too short. */
export function split(segments: Segment[], ms: number): Segment[] | null {
  const i = at(segments, ms);
  if (i < 0) return null;
  const s = segments[i];
  const t = Math.round(ms);
  if (t - s.startMs < MIN_MS || s.endMs - t < MIN_MS) return null;
  return [
    ...segments.slice(0, i),
    { startMs: s.startMs, endMs: t },
    { startMs: t, endMs: s.endMs },
    ...segments.slice(i + 1),
  ];
}

/** Remove a segment. The last one cannot be removed. */
export function remove(segments: Segment[], i: number): Segment[] | null {
  if (segments.length <= 1 || i < 0 || i >= segments.length) return null;
  return segments.filter((_, j) => j !== i);
}

/** Move a segment earlier (-1) or later (+1) in playback order. */
export function move(segments: Segment[], i: number, dir: -1 | 1): Segment[] | null {
  const j = i + dir;
  if (i < 0 || j < 0 || i >= segments.length || j >= segments.length) return null;
  const out = [...segments];
  [out[i], out[j]] = [out[j], out[i]];
  return out;
}

/** Room an edge of segment `i` may move in, from its time neighbours. */
export function edgeBounds(segments: Segment[], i: number, durationMs: number): [number, number] {
  const s = segments[i];
  let lo = 0;
  let hi = durationMs;
  segments.forEach((o, j) => {
    if (j === i) return;
    if (o.endMs <= s.startMs) lo = Math.max(lo, o.endMs);
    if (o.startMs >= s.endMs) hi = Math.min(hi, o.startMs);
  });
  return [lo, hi];
}

/** Drag the start or end of segment `i` to `ms`, clamped to the rules. */
export function setEdge(
  segments: Segment[],
  i: number,
  edge: 'start' | 'end',
  ms: number,
  durationMs: number,
): Segment[] {
  const [lo, hi] = edgeBounds(segments, i, durationMs);
  const s = segments[i];
  const t = Math.round(ms);
  const next =
    edge === 'start'
      ? { startMs: Math.min(Math.max(t, lo), s.endMs - MIN_MS), endMs: s.endMs }
      : { startMs: s.startMs, endMs: Math.max(Math.min(t, hi), s.startMs + MIN_MS) };
  return segments.map((o, j) => (j === i ? next : o));
}

/** Total kept length. */
export function keptMs(segments: Segment[]): number {
  return segments.reduce((n, s) => n + (s.endMs - s.startMs), 0);
}

export interface Step {
  /** Segment now playing, in playback order. */
  index: number;
  /** Jump the playhead here (ms), if set. */
  seekMs?: number;
  /** The last segment finished: pause. */
  stop?: boolean;
}

/**
 * Preview: decide what to do with the playhead at `ms`, given the segment we
 * believe is playing. Plays segments in list order and skips cut parts.
 */
export function follow(segments: Segment[], index: number, ms: number): Step {
  const cur = segments[index];
  if (cur && ms >= cur.startMs && ms < cur.endMs) return { index };
  // Reached the end of the current segment: go to the next one in order.
  if (cur && ms >= cur.endMs && ms < cur.endMs + 1000) {
    const next = segments[index + 1];
    return next ? { index: index + 1, seekMs: next.startMs } : { index, stop: true };
  }
  // The user moved the playhead somewhere else.
  const inside = at(segments, ms);
  if (inside >= 0) return { index: inside };
  // In a cut part: continue with the first segment that starts later in time.
  let best = -1;
  segments.forEach((s, j) => {
    if (s.startMs > ms && (best < 0 || s.startMs < segments[best].startMs)) best = j;
  });
  if (best >= 0) return { index: best, seekMs: segments[best].startMs };
  return { index: segments.length - 1, stop: true };
}

/** "1:02.345" for the transport. */
export function timecode(ms: number): string {
  const v = Math.max(0, Math.round(ms));
  const m = Math.floor(v / 60000);
  const s = Math.floor((v % 60000) / 1000);
  const r = v % 1000;
  return `${m}:${String(s).padStart(2, '0')}.${String(r).padStart(3, '0')}`;
}

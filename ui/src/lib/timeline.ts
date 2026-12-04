// The visible window of the editor timeline, for zooming in on long clips.

export interface View {
  startMs: number;
  spanMs: number;
}

export const MIN_SPAN_MS = 2000;

/** Zoom by `factor` (above 1 zooms in) keeping `anchorMs` in place. */
export function zoom(view: View, factor: number, anchorMs: number, durationMs: number): View {
  const span = Math.min(durationMs, Math.max(Math.min(MIN_SPAN_MS, durationMs), view.spanMs / factor));
  const frac = view.spanMs > 0 ? (anchorMs - view.startMs) / view.spanMs : 0;
  return clamp({ startMs: anchorMs - frac * span, spanMs: span }, durationMs);
}

/** Keep the window inside the clip. */
export function clamp(view: View, durationMs: number): View {
  const span = Math.min(view.spanMs, durationMs);
  const start = Math.min(Math.max(0, view.startMs), Math.max(0, durationMs - span));
  return { startMs: start, spanMs: span };
}

/** Scroll so `ms` is visible, moving as little as possible. */
export function follow(view: View, ms: number, durationMs: number): View {
  if (ms >= view.startMs && ms <= view.startMs + view.spanMs) return view;
  return clamp({ startMs: ms - view.spanMs * 0.1, spanMs: view.spanMs }, durationMs);
}

/** Tick positions for a ruler: a round step giving about `target` ticks. */
export function ticks(view: View, target = 8): { ms: number; major: boolean }[] {
  if (view.spanMs <= 0) return [];
  const steps = [100, 250, 500, 1000, 2000, 5000, 10_000, 15_000, 30_000, 60_000, 120_000, 300_000, 600_000];
  const step = steps.find((s) => view.spanMs / s <= target) ?? steps[steps.length - 1];
  const out: { ms: number; major: boolean }[] = [];
  for (let ms = Math.ceil(view.startMs / step) * step; ms <= view.startMs + view.spanMs; ms += step) {
    out.push({ ms, major: true });
  }
  return out;
}

/** "1:05" or "0:12.5" for a ruler label. */
export function label(ms: number, stepMs: number): string {
  const s = ms / 1000;
  const m = Math.floor(s / 60);
  const rest = s - m * 60;
  const sec = stepMs < 1000 ? rest.toFixed(1).padStart(4, '0') : String(Math.floor(rest)).padStart(2, '0');
  return `${m}:${sec}`;
}

// A track that starts on a fast-loading handle (a media element) and moves to
// a better one (a decoded AudioBuffer) once that is ready. The move happens
// in place with a short crossfade, so playback never waits for decoding.

import type { TrackHandle } from './MultiTrackPlayer';

export interface HybridOptions {
  /** Crossfade length when switching while playing. */
  fadeMs?: number;
  later?: (fn: () => void, ms: number) => void;
}

export class HybridTrack implements TrackHandle {
  private active: TrackHandle;
  private fading: TrackHandle | null = null;
  private gain = 1;
  private rate: number | null = null;
  private disposed = false;
  upgraded = false;

  private readonly fadeMs: number;
  private readonly later: (fn: () => void, ms: number) => void;

  constructor(
    first: TrackHandle,
    upgrade: Promise<TrackHandle | null>,
    options: HybridOptions = {},
  ) {
    this.active = first;
    this.fadeMs = options.fadeMs ?? 40;
    this.later = options.later ?? ((fn, ms) => setTimeout(fn, ms));
    upgrade.then(
      (next) => next && this.switchTo(next),
      () => {
        // Decoding failed; keep playing from the first handle.
      },
    );
  }

  private switchTo(next: TrackHandle): void {
    if (this.disposed) {
      next.dispose();
      return;
    }
    const old = this.active;
    const pos = this.rate === null ? null : old.position();
    next.setGain(0);
    if (pos !== null && this.rate !== null) {
      next.start(pos, this.rate);
      next.setGain(this.gain);
      old.setGain(0);
      this.fading = old;
      this.later(() => {
        if (this.fading === old) this.fading = null;
        old.dispose();
      }, this.fadeMs);
    } else {
      next.setGain(this.gain);
      old.dispose();
    }
    this.active = next;
    this.upgraded = true;
  }

  start(offset: number, rate: number): void {
    this.dropFading();
    this.rate = rate;
    this.active.start(offset, rate);
  }

  stop(): void {
    this.dropFading();
    this.rate = null;
    this.active.stop();
  }

  position(): number | null {
    return this.active.position();
  }

  setGain(gain: number): void {
    this.gain = gain;
    this.active.setGain(gain);
  }

  level(): number {
    return this.active.level();
  }

  dispose(): void {
    this.disposed = true;
    this.dropFading();
    this.active.dispose();
  }

  private dropFading(): void {
    this.fading?.stop();
    this.fading = null;
  }
}

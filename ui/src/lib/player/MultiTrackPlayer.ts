// Plays a muted proxy video as the master clock and keeps any number of
// separate audio tracks locked to it. No UI code lives here, so it can be
// tested with a fake video and a fake audio backend.

/** The parts of HTMLVideoElement the player uses. */
export interface VideoClock {
  currentTime: number;
  readonly paused: boolean;
  readonly seeking: boolean;
  playbackRate: number;
  play(): Promise<void>;
  pause(): void;
  addEventListener(type: string, listener: () => void): void;
  removeEventListener(type: string, listener: () => void): void;
}

/** One audio track as the backend plays it. */
export interface TrackHandle {
  /** Play from `offset` seconds into the track at `rate`, starting now. */
  start(offset: number, rate: number): void;
  stop(): void;
  /** Current position in track seconds, or null when not playing. */
  position(): number | null;
  setGain(gain: number): void;
  /** Peak level of the last few milliseconds, 0 to 1. */
  level(): number;
  dispose(): void;
}

export interface AudioBackend {
  readonly name: string;
  load(urls: string[]): Promise<TrackHandle[]>;
  /** Unlock audio output; call from a user gesture. */
  resume(): Promise<void>;
  /** Seconds between scheduling audio and hearing it, if known. */
  outputLatency(): number;
  dispose(): void;
}

export interface PlayerOptions {
  /** Restart a track when it drifts further than this from the video. */
  driftThresholdMs?: number;
  /** Resync only after this many checks in a row over the threshold, so one
   *  noisy reading does not cause an audible restart. */
  resyncAfter?: number;
  checkIntervalMs?: number;
  /** Ignore drift this long after a track (re)starts, while it settles. */
  settleMs?: number;
  /** Shift audio against video; positive plays audio later. */
  avOffsetMs?: number;
  now?: () => number;
  every?: (fn: () => void, ms: number) => () => void;
}

export interface TrackState {
  gain: number;
  muted: boolean;
  solo: boolean;
}

export interface DriftStats {
  samples: number;
  resyncs: number;
  maxMs: number;
  meanAbsMs: number;
  p95Ms: number;
  /** Latest drift per track (audio minus video), null if not measured. */
  lastMs: (number | null)[];
  perTrackMaxMs: number[];
  /** Time from a seek finishing to all tracks playing again. */
  lastSeekRestartMs: number | null;
}

const VIDEO_EVENTS = ['playing', 'pause', 'seeking', 'seeked', 'waiting', 'ratechange', 'ended'] as const;
const MAX_SAMPLES = 5000;

export function effectiveGain(track: TrackState, anySolo: boolean): number {
  if (track.muted) return 0;
  if (anySolo && !track.solo) return 0;
  return Math.min(2, Math.max(0, track.gain));
}

export class MultiTrackPlayer {
  readonly tracks: TrackState[] = [];
  private handles: TrackHandle[] = [];
  private startedAt: number[] = [];
  private over: number[] = [];
  private running = false;
  private seekEndedAt: number | null = null;
  private stopTicker: (() => void) | null = null;
  private listeners: [string, () => void][] = [];

  private samples: number[] = [];
  private resyncs = 0;
  private lastMs: (number | null)[] = [];
  private perTrackMaxMs: number[] = [];
  private lastSeekRestartMs: number | null = null;

  readonly driftThresholdMs: number;
  readonly resyncAfter: number;
  readonly checkIntervalMs: number;
  readonly settleMs: number;
  avOffsetMs: number;
  private volume = 1;
  private readonly now: () => number;
  private readonly every: (fn: () => void, ms: number) => () => void;

  constructor(
    private readonly video: VideoClock,
    private readonly backend: AudioBackend,
    options: PlayerOptions = {},
  ) {
    this.driftThresholdMs = options.driftThresholdMs ?? 40;
    this.resyncAfter = Math.max(1, options.resyncAfter ?? 2);
    this.checkIntervalMs = options.checkIntervalMs ?? 100;
    this.settleMs = options.settleMs ?? 250;
    this.avOffsetMs = options.avOffsetMs ?? 0;
    this.now = options.now ?? (() => performance.now());
    this.every =
      options.every ??
      ((fn, ms) => {
        const id = setInterval(fn, ms);
        return () => clearInterval(id);
      });
  }

  /** Load the audio tracks and attach to the video. Returns load time in ms. */
  async load(urls: string[]): Promise<number> {
    const t0 = this.now();
    this.handles = await this.backend.load(urls);
    this.tracks.length = 0;
    for (let i = 0; i < this.handles.length; i++) this.tracks.push({ gain: 1, muted: false, solo: false });
    this.startedAt = this.handles.map(() => 0);
    this.over = this.handles.map(() => 0);
    this.resetStats();
    this.applyGains();

    const handlers: Record<(typeof VIDEO_EVENTS)[number], () => void> = {
      playing: () => this.startAll(),
      pause: () => this.stopAll(),
      seeking: () => this.stopAll(),
      seeked: () => {
        this.seekEndedAt = this.now();
        if (!this.video.paused) this.startAll();
      },
      waiting: () => this.stopAll(),
      ratechange: () => {
        if (this.running) {
          this.stopAll();
          this.startAll();
        }
      },
      ended: () => this.stopAll(),
    };
    for (const type of VIDEO_EVENTS) {
      this.video.addEventListener(type, handlers[type]);
      this.listeners.push([type, handlers[type]]);
    }
    this.stopTicker = this.every(() => this.check(), this.checkIntervalMs);
    return this.now() - t0;
  }

  async play(): Promise<void> {
    await this.backend.resume();
    await this.video.play();
  }

  pause(): void {
    this.video.pause();
  }

  seek(seconds: number): void {
    this.video.currentTime = Math.max(0, seconds);
  }

  setRate(rate: number): void {
    this.video.playbackRate = rate;
  }

  setGain(i: number, gain: number): void {
    this.tracks[i].gain = gain;
    this.applyGains();
  }

  setMuted(i: number, muted: boolean): void {
    this.tracks[i].muted = muted;
    this.applyGains();
  }

  setSolo(i: number, solo: boolean): void {
    this.tracks[i].solo = solo;
    this.applyGains();
  }

  /** Listening volume over the whole mix, 0 to 1. Never part of the saved mix. */
  setVolume(volume: number): void {
    this.volume = Math.min(1, Math.max(0, volume));
    this.applyGains();
  }

  levels(): number[] {
    return this.handles.map((h) => h.level());
  }

  get isRunning(): boolean {
    return this.running;
  }

  outputLatency(): number {
    return this.backend.outputLatency();
  }

  stats(): DriftStats {
    const n = this.samples.length;
    const sorted = [...this.samples].sort((a, b) => a - b);
    return {
      samples: n,
      resyncs: this.resyncs,
      maxMs: n ? sorted[n - 1] : 0,
      meanAbsMs: n ? this.samples.reduce((a, b) => a + b, 0) / n : 0,
      p95Ms: n ? sorted[Math.min(n - 1, Math.floor(n * 0.95))] : 0,
      lastMs: [...this.lastMs],
      perTrackMaxMs: [...this.perTrackMaxMs],
      lastSeekRestartMs: this.lastSeekRestartMs,
    };
  }

  resetStats(): void {
    this.samples = [];
    this.resyncs = 0;
    this.lastMs = this.handles.map(() => null);
    this.perTrackMaxMs = this.handles.map(() => 0);
    this.lastSeekRestartMs = null;
  }

  destroy(): void {
    this.stopAll();
    this.stopTicker?.();
    for (const [type, fn] of this.listeners) this.video.removeEventListener(type, fn);
    this.listeners = [];
    for (const h of this.handles) h.dispose();
    this.handles = [];
    this.backend.dispose();
  }

  /** Where the audio should be, in track seconds. */
  private target(): number {
    return this.video.currentTime - this.avOffsetMs / 1000;
  }

  private startAll(): void {
    if (this.running || this.video.seeking) return;
    this.running = true;
    const at = this.target();
    const now = this.now();
    for (let i = 0; i < this.handles.length; i++) {
      this.handles[i].start(Math.max(0, at), this.video.playbackRate);
      this.startedAt[i] = now;
      this.over[i] = 0;
    }
    if (this.seekEndedAt !== null) {
      this.lastSeekRestartMs = now - this.seekEndedAt;
      this.seekEndedAt = null;
    }
  }

  private stopAll(): void {
    this.running = false;
    for (const h of this.handles) h.stop();
  }

  private applyGains(): void {
    const anySolo = this.tracks.some((t) => t.solo);
    this.tracks.forEach((t, i) => this.handles[i]?.setGain(effectiveGain(t, anySolo) * this.volume));
  }

  /** Measure each track against the video and restart any that drifted. */
  check(): void {
    if (!this.running || this.video.seeking) return;
    const now = this.now();
    const at = this.target();
    for (let i = 0; i < this.handles.length; i++) {
      if (now - this.startedAt[i] < this.settleMs) continue;
      const pos = this.handles[i].position();
      if (pos === null) continue;
      const drift = (pos - at) * 1000;
      const abs = Math.abs(drift);
      this.lastMs[i] = drift;
      this.perTrackMaxMs[i] = Math.max(this.perTrackMaxMs[i], abs);
      this.samples.push(abs);
      if (this.samples.length > MAX_SAMPLES) this.samples.shift();
      this.over[i] = abs > this.driftThresholdMs ? this.over[i] + 1 : 0;
      if (this.over[i] >= this.resyncAfter) {
        this.over[i] = 0;
        this.handles[i].stop();
        this.handles[i].start(Math.max(0, at), this.video.playbackRate);
        this.startedAt[i] = now;
        this.resyncs++;
      }
    }
  }
}

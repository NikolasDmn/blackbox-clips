// WebAudio backends for MultiTrackPlayer. Each track goes source -> GainNode
// -> AnalyserNode -> destination.
//
// - BufferBackend decodes every track into an AudioBuffer. Starts and seeks
//   are sample exact, but memory grows with clip length (about 23 MB per
//   stereo minute at 48 kHz).
// - ElementBackend streams each track through an <audio> element and a
//   MediaElementAudioSourceNode. Memory stays flat, seeks are slower.
// - HybridBackend starts on media elements so playback begins at once, and
//   moves each track to a decoded AudioBuffer when that is ready.

import type { AudioBackend, TrackHandle } from './MultiTrackPlayer';
import { HybridTrack } from './hybrid';

const newContext = () => new AudioContext({ latencyHint: 'interactive' });

class Chain {
  readonly gain: GainNode;
  readonly analyser: AnalyserNode;
  private readonly buf: Float32Array<ArrayBuffer>;

  constructor(private readonly ctx: AudioContext) {
    this.gain = ctx.createGain();
    this.analyser = ctx.createAnalyser();
    this.analyser.fftSize = 1024;
    this.buf = new Float32Array(this.analyser.fftSize);
    this.gain.connect(this.analyser).connect(ctx.destination);
  }

  setGain(g: number): void {
    // Short ramp so mute and solo do not click.
    this.gain.gain.setTargetAtTime(g, this.ctx.currentTime, 0.01);
  }

  level(): number {
    this.analyser.getFloatTimeDomainData(this.buf);
    let peak = 0;
    for (const v of this.buf) peak = Math.max(peak, Math.abs(v));
    return Math.min(1, peak);
  }

  dispose(): void {
    this.gain.disconnect();
    this.analyser.disconnect();
  }
}

function latencyOf(ctx: AudioContext): number {
  return (ctx.outputLatency || 0) + (ctx.baseLatency || 0);
}

class BufferTrack implements TrackHandle {
  private src: AudioBufferSourceNode | null = null;
  private startCtx = 0;
  private offset = 0;
  private rate = 1;

  constructor(
    private readonly ctx: AudioContext,
    private readonly buffer: AudioBuffer,
    private readonly chain: Chain,
  ) {}

  start(offset: number, rate: number): void {
    this.stop();
    if (offset >= this.buffer.duration) return;
    const src = this.ctx.createBufferSource();
    src.buffer = this.buffer;
    src.playbackRate.value = rate;
    src.connect(this.chain.gain);
    src.onended = () => {
      if (this.src === src) this.src = null;
    };
    this.startCtx = this.ctx.currentTime;
    this.offset = offset;
    this.rate = rate;
    src.start(this.startCtx, offset);
    this.src = src;
  }

  stop(): void {
    if (!this.src) return;
    const src = this.src;
    this.src = null;
    src.onended = null;
    try {
      src.stop();
    } catch {
      // Already stopped.
    }
    src.disconnect();
  }

  position(): number | null {
    if (!this.src) return null;
    return this.offset + (this.ctx.currentTime - this.startCtx) * this.rate;
  }

  setGain(g: number): void {
    this.chain.setGain(g);
  }

  level(): number {
    return this.chain.level();
  }

  dispose(): void {
    this.stop();
    this.chain.dispose();
  }
}

async function loadBufferTrack(ctx: AudioContext, url: string, signal: AbortSignal): Promise<TrackHandle> {
  const res = await fetch(url, { signal });
  if (!res.ok) throw new Error(`${url}: HTTP ${res.status}`);
  const buffer = await ctx.decodeAudioData(await res.arrayBuffer());
  return new BufferTrack(ctx, buffer, new Chain(ctx));
}

export class BufferBackend implements AudioBackend {
  readonly name = 'buffer';
  private readonly abort = new AbortController();

  constructor(readonly ctx: AudioContext = newContext()) {}

  load(urls: string[]): Promise<TrackHandle[]> {
    return Promise.all(urls.map((url) => loadBufferTrack(this.ctx, url, this.abort.signal)));
  }

  resume(): Promise<void> {
    return this.ctx.resume();
  }

  outputLatency(): number {
    return latencyOf(this.ctx);
  }

  dispose(): void {
    this.abort.abort();
    void this.ctx.close();
  }
}

class ElementTrack implements TrackHandle {
  private active = false;

  constructor(
    private readonly el: HTMLAudioElement,
    private readonly node: MediaElementAudioSourceNode,
    private readonly chain: Chain,
  ) {}

  get duration(): number {
    return this.el.duration;
  }

  start(offset: number, rate: number): void {
    this.active = true;
    this.el.playbackRate = rate;
    if (offset >= this.el.duration) return;
    this.el.currentTime = offset;
    this.el.play().catch(() => {
      this.active = false;
    });
  }

  stop(): void {
    this.active = false;
    this.el.pause();
  }

  position(): number | null {
    if (!this.active || this.el.paused || this.el.seeking) return null;
    return this.el.currentTime;
  }

  setGain(g: number): void {
    this.chain.setGain(g);
  }

  level(): number {
    return this.chain.level();
  }

  dispose(): void {
    this.stop();
    this.node.disconnect();
    this.chain.dispose();
    this.el.removeAttribute('src');
    this.el.load();
  }
}

function whenPlayable(el: HTMLAudioElement): Promise<void> {
  return new Promise((resolve, reject) => {
    if (el.readyState >= HTMLMediaElement.HAVE_FUTURE_DATA) return resolve();
    el.addEventListener('canplay', () => resolve(), { once: true });
    el.addEventListener('error', () => reject(new Error(`cannot load ${el.src}`)), { once: true });
  });
}

async function loadElementTrack(ctx: AudioContext, url: string): Promise<ElementTrack> {
  const el = new Audio();
  // Without CORS the media element source outputs silence.
  el.crossOrigin = 'anonymous';
  el.preload = 'auto';
  el.src = url;
  await whenPlayable(el);
  const chain = new Chain(ctx);
  const node = ctx.createMediaElementSource(el);
  node.connect(chain.gain);
  return new ElementTrack(el, node, chain);
}

export class ElementBackend implements AudioBackend {
  readonly name = 'element';

  constructor(readonly ctx: AudioContext = newContext()) {}

  load(urls: string[]): Promise<TrackHandle[]> {
    return Promise.all(urls.map((url) => loadElementTrack(this.ctx, url)));
  }

  resume(): Promise<void> {
    return this.ctx.resume();
  }

  outputLatency(): number {
    return latencyOf(this.ctx);
  }

  dispose(): void {
    void this.ctx.close();
  }
}

/** Tracks longer than this stay on media elements to cap memory use. */
const MAX_BUFFER_SECONDS = 20 * 60;
const DECODE_DELAY_MS = 300;

export class HybridBackend implements AudioBackend {
  readonly name = 'hybrid';
  private tracks: HybridTrack[] = [];
  // Unfinished downloads hold browser connections (six per host), which
  // would stall the next clip's media elements.
  private readonly abort = new AbortController();

  constructor(readonly ctx: AudioContext = newContext()) {}

  async load(urls: string[]): Promise<TrackHandle[]> {
    const first = await Promise.all(urls.map((url) => loadElementTrack(this.ctx, url)));
    // Decode one track at a time, after playback has had a moment to start.
    // Decoding competes with video decoding for CPU, and a decode cannot be
    // cancelled once it runs, so queued ones are skipped after dispose.
    const signal = this.abort.signal;
    let queue: Promise<unknown> = new Promise((r) => setTimeout(r, DECODE_DELAY_MS));
    this.tracks = first.map((el, i) => {
      let upgrade: Promise<TrackHandle | null> = Promise.resolve(null);
      if (el.duration <= MAX_BUFFER_SECONDS) {
        upgrade = queue.then(() => (signal.aborted ? null : loadBufferTrack(this.ctx, urls[i], signal)));
        queue = upgrade.catch(() => null);
      }
      return new HybridTrack(el, upgrade);
    });
    return this.tracks;
  }

  /** How many tracks have moved to decoded buffers. */
  upgradedCount(): number {
    return this.tracks.filter((t) => t.upgraded).length;
  }

  resume(): Promise<void> {
    return this.ctx.resume();
  }

  outputLatency(): number {
    return latencyOf(this.ctx);
  }

  dispose(): void {
    this.abort.abort();
    void this.ctx.close();
  }
}

export type BackendName = 'hybrid' | 'buffer' | 'element';

export function createBackend(name: BackendName): AudioBackend {
  if (name === 'buffer') return new BufferBackend();
  if (name === 'element') return new ElementBackend();
  return new HybridBackend();
}

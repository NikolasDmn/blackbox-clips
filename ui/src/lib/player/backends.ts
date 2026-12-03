// WebAudio backends for MultiTrackPlayer. Each track goes source -> GainNode
// -> AnalyserNode -> destination.
//
// - BufferBackend decodes every track into an AudioBuffer. Starts and seeks
//   are sample exact, but memory grows with clip length (about 23 MB per
//   stereo minute at 48 kHz).
// - ElementBackend streams each track through an <audio> element and a
//   MediaElementAudioSourceNode. Memory stays flat, seeks are slower.

import type { AudioBackend, TrackHandle } from './MultiTrackPlayer';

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

export class BufferBackend implements AudioBackend {
  readonly name = 'buffer';
  readonly ctx = new AudioContext({ latencyHint: 'interactive' });

  async load(urls: string[]): Promise<TrackHandle[]> {
    const buffers = await Promise.all(
      urls.map(async (url) => {
        const res = await fetch(url);
        if (!res.ok) throw new Error(`${url}: HTTP ${res.status}`);
        return this.ctx.decodeAudioData(await res.arrayBuffer());
      }),
    );
    return buffers.map((b) => new BufferTrack(this.ctx, b, new Chain(this.ctx)));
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

class ElementTrack implements TrackHandle {
  private active = false;

  constructor(
    private readonly el: HTMLAudioElement,
    private readonly node: MediaElementAudioSourceNode,
    private readonly chain: Chain,
  ) {}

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

export class ElementBackend implements AudioBackend {
  readonly name = 'element';
  readonly ctx = new AudioContext({ latencyHint: 'interactive' });

  async load(urls: string[]): Promise<TrackHandle[]> {
    const els = urls.map((url) => {
      const el = new Audio();
      // Without CORS the media element source outputs silence.
      el.crossOrigin = 'anonymous';
      el.preload = 'auto';
      el.src = url;
      return el;
    });
    await Promise.all(els.map(whenPlayable));
    return els.map((el) => {
      const chain = new Chain(this.ctx);
      const node = this.ctx.createMediaElementSource(el);
      node.connect(chain.gain);
      return new ElementTrack(el, node, chain);
    });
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

export type BackendName = 'buffer' | 'element';

export function createBackend(name: BackendName): AudioBackend {
  return name === 'buffer' ? new BufferBackend() : new ElementBackend();
}

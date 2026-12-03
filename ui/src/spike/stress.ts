// Seek-and-pause stress test for the M0 sync spike.

import type { MultiTrackPlayer } from '../lib/player/MultiTrackPlayer';

export interface StressStep {
  at: number;
  action: string;
}

const sleep = (ms: number, signal: AbortSignal) =>
  new Promise<void>((resolve) => {
    const id = setTimeout(resolve, ms);
    signal.addEventListener('abort', () => {
      clearTimeout(id);
      resolve();
    });
  });

/** Run random seeks, pauses and rate changes for `seconds`. */
export async function runStress(
  player: MultiTrackPlayer,
  video: HTMLVideoElement,
  seconds: number,
  log: (step: StressStep) => void,
  signal: AbortSignal,
): Promise<void> {
  const t0 = performance.now();
  const say = (action: string) => log({ at: (performance.now() - t0) / 1000, action });
  await player.play();
  player.resetStats();
  say('play, stats reset');

  while (!signal.aborted && performance.now() - t0 < seconds * 1000) {
    await sleep(1500 + Math.random() * 1000, signal);
    if (signal.aborted) break;
    const dur = video.duration || 60;
    const r = Math.random();
    if (r < 0.55) {
      const to = Math.random() * Math.max(0, dur - 3);
      player.seek(to);
      say(`seek to ${to.toFixed(2)} s`);
    } else if (r < 0.7) {
      const to = Math.max(0, video.currentTime + (Math.random() * 4 - 2));
      player.seek(to);
      say(`nudge to ${to.toFixed(2)} s`);
    } else if (r < 0.85) {
      player.pause();
      say('pause');
      await sleep(400 + Math.random() * 600, signal);
      await player.play();
      say('resume');
    } else {
      const rate = [0.5, 1.5, 2][Math.floor(Math.random() * 3)];
      player.setRate(rate);
      say(`rate ${rate}x`);
      await sleep(1500, signal);
      player.setRate(1);
      say('rate 1x');
    }
    if (video.ended) {
      player.seek(0);
      await player.play();
      say('ended, restart');
    }
  }
  say(signal.aborted ? 'stopped' : 'done');
}

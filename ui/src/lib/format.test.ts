import { describe, expect, it } from 'vitest';
import { bytes, channels, codec, date, duration, explainError } from './format';

describe('format', () => {
  it('durations', () => {
    expect(duration(0)).toBe('0:00');
    expect(duration(28_000)).toBe('0:28');
    expect(duration(61_499)).toBe('1:01');
    expect(duration(3_725_000)).toBe('1:02:05');
    expect(duration(null)).toBe('–');
  });

  it('sizes', () => {
    expect(bytes(512)).toBe('512 B');
    expect(bytes(84_000_000)).toBe('84.0 MB');
    expect(bytes(41_200_000_000)).toBe('41.2 GB');
    expect(bytes(350_000_000)).toBe('350 MB');
  });

  it('dates', () => {
    const now = new Date(2026, 11, 3);
    expect(date(new Date(2026, 10, 18, 21, 42).toISOString(), now)).toBe('Nov 18, 21:42');
    expect(date(new Date(2025, 0, 2, 9, 5).getTime(), now)).toBe('Jan 2 2025, 09:05');
    expect(date('garbage', now)).toBe('–');
  });

  it('codecs and channels', () => {
    expect(codec('h264')).toBe('H.264');
    expect(codec('prores')).toBe('PRORES');
    expect(channels(2)).toBe('Stereo');
    expect(channels(1)).toBe('Mono');
    expect(channels(4)).toBe('4 ch');
  });
});

describe('explainError', () => {
  it('turns common failures into plain sentences', () => {
    expect(explainError('not a playable video: ffprobe failed: [mov @ 0x1] moov atom not found')).toMatch(
      /isn't a complete video/,
    );
    expect(explainError('Permission denied (os error 13)')).toMatch(/isn't allowed/);
    expect(explainError('ffmpeg failed: Error opening input files: No such file or directory')).toMatch(/gone/);
    expect(explainError('cancelled')).toBe('Cancelled.');
  });
  it('keeps unknown messages readable', () => {
    expect(explainError('the clip was removed')).toBe('The clip was removed.');
    expect(explainError('')).toBe('');
  });
});

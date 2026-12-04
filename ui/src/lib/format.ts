// Display formatting for durations, sizes and dates.

export function duration(ms: number | null | undefined): string {
  if (ms === null || ms === undefined || !Number.isFinite(ms) || ms < 0) return '–';
  const total = Math.round(ms / 1000);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const ss = String(s).padStart(2, '0');
  return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`;
}

export function bytes(n: number | null | undefined): string {
  if (n === null || n === undefined || !Number.isFinite(n)) return '–';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let v = n;
  let i = 0;
  while (v >= 1000 && i < units.length - 1) {
    v /= 1000;
    i++;
  }
  const digits = i === 0 || v >= 100 ? 0 : 1;
  return `${v.toFixed(digits)} ${units[i]}`;
}

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

/** "Nov 18, 21:42", with the year when it is not the current one. */
export function date(value: string | number | null | undefined, now = new Date()): string {
  if (value === null || value === undefined || value === '') return '–';
  const d = new Date(value);
  if (Number.isNaN(d.getTime())) return '–';
  const time = `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
  const year = d.getFullYear() === now.getFullYear() ? '' : ` ${d.getFullYear()}`;
  return `${MONTHS[d.getMonth()]} ${d.getDate()}${year}, ${time}`;
}

const CODECS: Record<string, string> = { h264: 'H.264', hevc: 'HEVC', av1: 'AV1', vp9: 'VP9', vp8: 'VP8' };

export function codec(name: string | null | undefined): string {
  if (!name) return '–';
  return CODECS[name] ?? name.toUpperCase();
}

export function channels(n: number | null | undefined): string {
  if (n === 1) return 'Mono';
  if (n === 2) return 'Stereo';
  if (n === 6) return '5.1';
  if (n === 8) return '7.1';
  return n ? `${n} ch` : '';
}

/**
 * A plain sentence for an error from the core or ffmpeg. The raw text stays
 * available as a tooltip for anyone who wants the details.
 */
export function explainError(raw: string | null | undefined): string {
  if (!raw) return '';
  const e = raw.toLowerCase();
  if (e === 'cancelled') return 'Cancelled.';
  if (e.includes('moov atom not found') || e.includes('invalid data found') || e.includes('not a playable video'))
    return "This file isn't a complete video. It may still be recording, or it is damaged.";
  if (e.includes('being used by another process') || e.includes('os error 32') || e.includes('os error 33'))
    return 'Another program has this file open. Trying again shortly.';
  if (e.includes('permission denied') || e.includes('os error 13') || e.includes('access is denied'))
    return "Blackbox Clips isn't allowed to read this file.";
  if (e.includes('no space left') || e.includes('os error 28') || e.includes('os error 112'))
    return 'The disk is full.';
  if (e.includes('no such file') || e.includes('os error 2') || e.includes('cannot find the file'))
    return 'The file is gone. It was moved or deleted.';
  if (e.includes('does not match the original') || e.includes('changed size while copying'))
    return 'The file changed while it was being copied. Try again once the recorder is done with it.';
  if (e.includes('ffmpeg') || e.includes('ffprobe')) return "ffmpeg couldn't process this file.";
  return raw.charAt(0).toUpperCase() + raw.slice(1) + (/[.!?]$/.test(raw) ? '' : '.');
}

/** What removing clips from the library does, the same wherever it is offered. */
export function removeNote(count: number): string {
  const what = count === 1 ? 'Its file moves' : 'Their files move';
  return `${what} to Trash, and Restore there brings ${count === 1 ? 'it' : 'each'} back with people, tags, cuts and mix. Exports already made are not touched. The original in your watched folder stays hidden from the inbox, so it is not imported again by mistake.`;
}

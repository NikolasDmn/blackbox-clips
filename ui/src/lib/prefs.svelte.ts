// Per-device view preferences: panel visibility and interface size. They
// live in localStorage because they are about this screen, not the library.
// Storage can be missing or throw; then the defaults apply.

const KEY = 'blackbox.prefs';

export interface Prefs {
  /** null follows the window width. */
  sidebar: boolean | null;
  details: boolean | null;
  playerDetails: boolean | null;
  /** Interface size in percent. */
  scale: number;
  /** Listening volume in the players, 0 to 1. Not part of any clip's mix. */
  volume: number;
}

export const SCALES = [80, 90, 100, 110, 125, 150] as const;

function load(): Prefs {
  const base: Prefs = { sidebar: null, details: null, playerDetails: null, scale: 100, volume: 1 };
  try {
    const raw = localStorage.getItem(KEY);
    if (!raw) return base;
    const p = JSON.parse(raw) as Partial<Prefs>;
    return {
      ...base,
      ...p,
      scale: SCALES.includes(p.scale as (typeof SCALES)[number]) ? (p.scale as number) : 100,
      volume: typeof p.volume === 'number' && p.volume >= 0 && p.volume <= 1 ? p.volume : 1,
    };
  } catch {
    return base;
  }
}

class PrefStore {
  value = $state<Prefs>(load());
  width = $state(typeof window === 'undefined' ? 1440 : window.innerWidth);

  constructor() {
    if (typeof window === 'undefined') return;
    window.addEventListener('resize', () => (this.width = window.innerWidth));
  }

  set(patch: Partial<Prefs>): void {
    this.value = { ...this.value, ...patch };
    try {
      localStorage.setItem(KEY, JSON.stringify(this.value));
    } catch {
      // Not saved; it still applies until the app closes.
    }
  }

  /** Width in CSS pixels at the current interface size. */
  get cssWidth(): number {
    return (this.width * 100) / this.value.scale;
  }

  get sidebar(): boolean {
    return this.value.sidebar ?? this.cssWidth >= 1000;
  }
  get details(): boolean {
    return this.value.details ?? this.cssWidth >= 1180;
  }
  get playerDetails(): boolean {
    return this.value.playerDetails ?? this.cssWidth >= 1180;
  }
}

export const prefs = new PrefStore();

/** Apply the interface size to the whole page. */
export function applyScale(scale: number): void {
  const root = document.documentElement;
  root.style.zoom = scale === 100 ? '' : `${scale}%`;
  // vh units ignore the zoom; --vh is one percent of the visible height.
  root.style.setProperty('--vh', `${window.innerHeight / scale}px`);
}

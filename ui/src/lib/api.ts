// The only module that knows how the UI reaches the core. Components import
// from here and never call shell-specific APIs, so the same build runs in the
// Tauri webview and in a normal browser.

export interface CoreEndpoint {
  /** Base URL of the core, without a trailing slash. Empty means same origin. */
  base: string;
  token: string;
  /** Set by the desktop shell: when the process started, for launch timing. */
  launchedAtMs?: number;
}

declare global {
  interface Window {
    /** Set by the desktop shell before the page loads. */
    __BLACKBOX__?: CoreEndpoint;
  }
}

const TOKEN_KEY = 'blackbox.token';

function resolve(): CoreEndpoint {
  if (window.__BLACKBOX__) return window.__BLACKBOX__;
  // Browser mode: the server prints a URL with `?t=<token>`. Keep the token
  // for reloads, then drop it from the address bar.
  const url = new URL(window.location.href);
  const fromUrl = url.searchParams.get('t');
  let token = fromUrl ?? '';
  try {
    if (fromUrl) sessionStorage.setItem(TOKEN_KEY, fromUrl);
    else token = sessionStorage.getItem(TOKEN_KEY) ?? '';
  } catch {
    // Storage can be blocked; the token from the URL still works.
  }
  if (fromUrl) {
    url.searchParams.delete('t');
    history.replaceState(null, '', url);
  }
  return { base: '', token };
}

let cached: CoreEndpoint | undefined;
export function endpoint(): CoreEndpoint {
  return (cached ??= resolve());
}

function withToken(path: string): string {
  const { base, token } = endpoint();
  return `${base}${path}${path.includes('?') ? '&' : '?'}t=${token}`;
}

const encodePath = (path: string) => path.split('/').map(encodeURIComponent).join('/');

/** Spike test clips. */
export function fixtureUrl(path: string): string {
  return withToken(`/media/fixtures/${encodePath(path)}`);
}

/** A file in a clip's cache bundle: proxy.mp4, a0.m4a, thumb.jpg. */
export function cacheUrl(clipId: number, file: string): string {
  return withToken(`/media/cache/${clipId}/${encodeURIComponent(file)}`);
}

export class ApiError extends Error {}

async function request<T>(method: string, path: string, body?: unknown): Promise<T> {
  const { base, token } = endpoint();
  const headers: Record<string, string> = { 'x-blackbox-token': token };
  if (body !== undefined) headers['content-type'] = 'application/json';
  const res = await fetch(`${base}${path}`, {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (!res.ok) {
    let msg = `HTTP ${res.status}`;
    try {
      msg = ((await res.json()) as { error?: string }).error ?? msg;
    } catch {
      // Not JSON.
    }
    throw new ApiError(msg);
  }
  return (await res.json()) as T;
}

export const getJson = <T>(path: string) => request<T>('GET', path);

export interface Fixture {
  name: string;
  tracks: number;
}

export interface LibraryInfo {
  root: string;
  clipCount: number;
  sizeBytes: number;
  canPickFolders: boolean;
}

export interface Game {
  id: number;
  name: string;
  count: number;
}

export interface ClipSummary {
  id: number;
  name: string;
  gameId: number;
  game: string;
  durationMs: number | null;
  width: number | null;
  height: number | null;
  fps: number | null;
  videoCodec: string | null;
  recordedAt: string | null;
  addedAt: string;
  favourite: boolean;
  sizeBytes: number | null;
  cacheReady: boolean;
}

export interface Track {
  idx: number;
  label: string;
  codec: string | null;
  channels: number | null;
  gain: number;
  muted: boolean;
}

export interface ClipDetail extends ClipSummary {
  notes: string;
  container: string | null;
  filePath: string;
  tracks: Track[];
}

export interface Source {
  id: number;
  path: string;
  exists: boolean;
}

export type InboxStatus = 'recording' | 'checking' | 'new' | 'importing' | 'imported' | 'error';

export interface InboxEntry {
  path: string;
  name: string;
  game: string;
  size: number;
  mtimeMs: number;
  status: InboxStatus;
  error: string | null;
}

export interface Job {
  id: number;
  kind: 'import' | 'build_cache' | 'unknown';
  label: string;
  state: 'queued' | 'running' | 'done' | 'failed' | 'cancelled';
  progress: number;
  error: string | null;
  updatedAt: string;
}

export type ClipSort = 'added' | 'recorded' | 'name';

export const api = {
  fixtures: () => getJson<Fixture[]>('/api/fixtures'),
  library: () => getJson<LibraryInfo>('/api/library'),
  games: () => getJson<Game[]>('/api/games'),
  clips: (game: number | null, sort: ClipSort) =>
    getJson<ClipSummary[]>(`/api/clips?sort=${sort}${game === null ? '' : `&game=${game}`}`),
  clip: (id: number) => getJson<ClipDetail>(`/api/clips/${id}`),
  sources: () => getJson<Source[]>('/api/sources'),
  addSource: (path: string) => request<unknown>('POST', '/api/sources', { path }),
  pickSource: () => request<{ added: boolean }>('POST', '/api/sources/pick', {}),
  removeSource: (id: number) => request<unknown>('DELETE', `/api/sources/${id}`),
  inbox: () => getJson<InboxEntry[]>('/api/inbox'),
  rescan: () => request<unknown>('POST', '/api/inbox/rescan', {}),
  importPaths: (paths: string[]) => request<{ queued: number }>('POST', '/api/import', { paths }),
  jobs: () => getJson<Job[]>('/api/jobs'),
  cancelJob: (id: number) => request<unknown>('POST', `/api/jobs/${id}/cancel`, {}),
  timing: (name: string, ms: number) => request<unknown>('POST', '/api/timing', { name, ms }),
};

export const listFixtures = api.fixtures;

export type CoreEvent = 'jobs' | 'inbox' | 'library' | 'all';

/** Subscribe to change notifications from the core. Returns unsubscribe. */
export function subscribe(onEvent: (e: CoreEvent) => void): () => void {
  const source = new EventSource(withToken('/api/events'));
  for (const name of ['jobs', 'inbox', 'library', 'all'] as const) {
    source.addEventListener(name, () => onEvent(name));
  }
  // After a dropped connection we may have missed events.
  source.addEventListener('open', () => onEvent('all'));
  return () => source.close();
}

/** Milliseconds since the app started: process start in the desktop shell,
 *  page load in a browser. */
export function sinceLaunch(): number {
  const launched = endpoint().launchedAtMs;
  return launched ? Date.now() - launched : performance.now();
}

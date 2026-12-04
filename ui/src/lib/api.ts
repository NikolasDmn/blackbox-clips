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

/** An inbox file, played as is for a preview. */
export function inboxUrl(path: string): string {
  return withToken(`/media/inbox?path=${encodeURIComponent(path)}`);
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
  favouriteCount: number;
  sizeBytes: number;
  canPickFolders: boolean;
  /** Only the desktop app can start at sign-in. */
  canStartAtLogin: boolean;
  /** False when the location is fixed by --library or BLACKBOX_LIBRARY. */
  canChangeLocation: boolean;
  canRestart: boolean;
  /** Where the library will be after a restart, once it was changed. */
  pendingLocation: string | null;
  /** Show in folder and Copy file work here (desktop app only). */
  canReveal: boolean;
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
  /** Why the playback files could not be built, until a retry works. */
  prepError: string | null;
  /** The library file is gone; import the original again to put it back. */
  fileMissing: boolean;
  people: string[];
  tags: string[];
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
  /** Parts to keep, in playback order. Empty means the whole clip. */
  segments: Segment[];
}

export interface Segment {
  startMs: number;
  endMs: number;
}

export interface TrackMix {
  idx: number;
  gain: number;
  muted: boolean;
}

export interface Preset {
  id: number;
  name: string;
  height: number | null;
  fps: number | null;
  videoKbps: number | null;
  audioKbps: number | null;
  sizeLimitMb: number | null;
  /** Shipped with the app: can be duplicated but not changed. */
  builtin: boolean;
}

export interface ExportSettings {
  output: 'separate' | 'joined';
  mode: 'fast' | 'accurate';
  mixdown: boolean;
  keepMuted: boolean;
  height: number | null;
  fps: number | null;
  sizeLimitMb: number | null;
  videoKbps: number | null;
  audioKbps: number;
  /** The player's current mix, used instead of the saved one. */
  mix?: TrackMix[];
  /** File name without extension; empty uses the clip name. */
  name?: string;
}

export interface QualityWarning {
  floorKbps: number;
  maxDurationS: number;
  stepDownHeight: number | null;
  neededMb: number;
}

export interface ExportEstimate {
  files: number;
  durationMs: number;
  video: 'copy' | 'h264';
  videoKbps: number | null;
  audioKbps: number;
  audioTracks: number;
  height: number | null;
  fps: number | null;
  estimatedBytes: number | null;
  snapsToKeyframe: boolean;
  warning: QualityWarning | null;
}

/** A file or folder to show or copy, named by what it is. */
export type FileTarget =
  | { target: 'clip'; id: number }
  | { target: 'export'; id: number }
  | { target: 'exports' }
  | { target: 'library' }
  | { target: 'data' }
  | { target: 'logs' };

export interface About {
  version: string;
  /** First line of `ffmpeg -version`, or why it could not run. */
  ffmpeg: string;
  ffmpegPath: string;
  dataDir: string;
  logsDir: string;
}

export interface UpdateInfo {
  /** False where the app can't update itself (browser, Linux for now). */
  supported: boolean;
  current: string;
  status: 'idle' | 'checking' | 'upToDate' | 'available' | 'downloading' | 'error';
  version: string | null;
  notes: string | null;
  /** 0..1 while downloading, when the size is known. */
  progress: number | null;
  error: string | null;
}

export interface ExportRow {
  id: number;
  filePath: string;
  createdAt: string;
  exists: boolean;
}

export interface Waveforms {
  peaksPerSecond: number;
  /** One list per track, each peak 0 to 255. */
  tracks: number[][];
}

export interface Source {
  id: number;
  path: string;
  exists: boolean;
  /** Import new files from this folder without asking. */
  autoImport: boolean;
}

export type InboxStatus = 'recording' | 'checking' | 'new' | 'importing' | 'imported' | 'ignored' | 'missing' | 'error';

export interface InboxEntry {
  path: string;
  name: string;
  game: string;
  size: number;
  mtimeMs: number;
  durationMs: number | null;
  status: InboxStatus;
  error: string | null;
}

export interface Job {
  id: number;
  kind: 'import' | 'build_cache' | 'waveforms' | 'export' | 'bake' | 'move_library' | 'unknown';
  label: string;
  clipId: number | null;
  state: 'queued' | 'running' | 'done' | 'failed' | 'cancelled';
  progress: number;
  error: string | null;
  updatedAt: string;
  /** The file a finished export made. */
  exportId: number | null;
}

export type ClipSort = 'added' | 'recorded' | 'oldest' | 'name' | 'length' | 'size';

export type StorageMode = 'keep' | 'save';

export interface AppSettings {
  storageMode: StorageMode;
  /** Default for the inbox's "delete originals after import" choice. */
  deleteOriginals: boolean;
  /** Days a baked clip's previous version stays in the library trash. */
  keepPreviousDays: number;
  /** Folder with ffmpeg and ffprobe instead of the bundled ones. */
  ffmpegDir: string | null;
  sizeWarnings: boolean;
  /** Positive plays audio later than the video. */
  avOffsetMs: number;
  /** Desktop only: open in the background at sign-in. */
  startAtLogin: boolean;
  /** Desktop only: look for a newer version at start. Only tells, never installs. */
  checkUpdates: boolean;
}

export interface BakePreview {
  currentBytes: number | null;
  expectedBytes: number | null;
  keptMs: number;
  durationMs: number;
  tracksBefore: number;
  tracksAfter: number;
  keepPreviousDays: number;
  changes: boolean;
}

export interface ClipFilter {
  game: number | null;
  people: number[];
  tags: number[];
  favourite: boolean;
  q: string;
}

export const noFilter = (): ClipFilter => ({ game: null, people: [], tags: [], favourite: false, q: '' });

export function clipQuery(f: ClipFilter, sort: ClipSort): string {
  const p = new URLSearchParams({ sort });
  if (f.game !== null) p.set('game', String(f.game));
  if (f.people.length) p.set('people', f.people.join(','));
  if (f.tags.length) p.set('tags', f.tags.join(','));
  if (f.favourite) p.set('favourite', 'true');
  if (f.q.trim()) p.set('q', f.q.trim());
  return p.toString();
}

export interface ClipPatch {
  name?: string;
  notes?: string;
  favourite?: boolean;
  game?: string;
}

export interface Person {
  id: number;
  name: string;
  aliases: string[];
  count: number;
}

export interface TrashItem {
  id: number | null;
  name: string;
  game: string;
  file: string | null;
  sizeBytes: number | null;
  removedAt: string | null;
  restorable: boolean;
  /** True when no original is left in a watched folder; null if unknown. */
  onlyCopy: boolean | null;
}

export interface Tag {
  id: number;
  name: string;
  count: number;
}

export const api = {
  fixtures: () => getJson<Fixture[]>('/api/fixtures'),
  library: () => getJson<LibraryInfo>('/api/library'),
  games: () => getJson<Game[]>('/api/games'),
  clips: (filter: ClipFilter, sort: ClipSort) => getJson<ClipSummary[]>(`/api/clips?${clipQuery(filter, sort)}`),
  clip: (id: number) => getJson<ClipDetail>(`/api/clips/${id}`),
  updateClip: (id: number, patch: ClipPatch) => request<unknown>('PATCH', `/api/clips/${id}`, patch),
  setClipPeople: (id: number, names: string[]) => request<unknown>('PUT', `/api/clips/${id}/people`, { names }),
  setClipTags: (id: number, names: string[]) => request<unknown>('PUT', `/api/clips/${id}/tags`, { names }),
  setSegments: (id: number, segments: Segment[]) => request<unknown>('PUT', `/api/clips/${id}/segments`, { segments }),
  setMix: (id: number, tracks: TrackMix[]) => request<unknown>('PUT', `/api/clips/${id}/mix`, { tracks }),
  renameTrack: (id: number, idx: number, label: string, wholeGame: boolean) =>
    request<{ changed: number }>('PUT', `/api/clips/${id}/tracks/${idx}`, { label, wholeGame }),
  /** Peak data for the lanes, or null while it is still being built. */
  waveforms: async (id: number): Promise<Waveforms | null> => {
    const res = await fetch(cacheUrl(id, 'waveforms.json'), { cache: 'no-store' });
    return res.ok ? ((await res.json()) as Waveforms) : null;
  },
  presets: () => getJson<Preset[]>('/api/presets'),
  createPreset: (p: Omit<Preset, 'id' | 'builtin'>) => request<Preset>('POST', '/api/presets', p),
  updatePreset: (id: number, p: Omit<Preset, 'id' | 'builtin'>) => request<Preset>('PATCH', `/api/presets/${id}`, p),
  deletePreset: (id: number) => request<unknown>('DELETE', `/api/presets/${id}`),
  estimateExport: (id: number, s: ExportSettings) =>
    request<ExportEstimate>('POST', `/api/clips/${id}/export/estimate`, s),
  startExport: (id: number, s: ExportSettings) => request<{ queued: number }>('POST', `/api/clips/${id}/export`, s),
  exports: (id: number) => getJson<ExportRow[]>(`/api/clips/${id}/exports`),
  people: () => getJson<Person[]>('/api/people'),
  createPerson: (name: string, aliases: string[] = []) => request<Person>('POST', '/api/people', { name, aliases }),
  updatePerson: (id: number, patch: { name?: string; aliases?: string[] }) =>
    request<Person>('PATCH', `/api/people/${id}`, patch),
  deletePerson: (id: number) => request<unknown>('DELETE', `/api/people/${id}`),
  mergePerson: (id: number, into: number) => request<Person>('POST', `/api/people/${id}/merge`, { into }),
  tags: () => getJson<Tag[]>('/api/tags'),
  createTag: (name: string) => request<Tag>('POST', '/api/tags', { name }),
  renameTag: (id: number, name: string) => request<Tag>('PATCH', `/api/tags/${id}`, { name }),
  deleteTag: (id: number) => request<unknown>('DELETE', `/api/tags/${id}`),
  mergeTag: (id: number, into: number) => request<Tag>('POST', `/api/tags/${id}/merge`, { into }),
  sources: () => getJson<Source[]>('/api/sources'),
  addSource: (path: string) => request<unknown>('POST', '/api/sources', { path }),
  pickSource: () => request<{ added: boolean }>('POST', '/api/sources/pick', {}),
  setAutoImport: (id: number, autoImport: boolean) => request<unknown>('PATCH', `/api/sources/${id}`, { autoImport }),
  removeSource: (id: number) => request<unknown>('DELETE', `/api/sources/${id}`),
  inbox: () => getJson<InboxEntry[]>('/api/inbox'),
  rescan: () => request<unknown>('POST', '/api/inbox/rescan', {}),
  setIgnored: (paths: string[], ignored: boolean) =>
    request<{ changed: number }>('POST', '/api/inbox/ignore', { paths, ignored }),
  /** Desktop app: import files on this computer by path, with no upload. */
  importLocal: (paths: string[], game: string) =>
    request<{ queued: number }>('POST', '/api/import/local', { paths, game }),
  importPaths: (paths: string[], deleteOriginals = false, game?: string) =>
    request<{ queued: number }>('POST', '/api/import', { paths, deleteOriginals, game }),
  renameGame: (id: number, name: string) =>
    request<{ clips: number; filesKept: number }>('PATCH', `/api/games/${id}`, { name }),
  mergeGame: (id: number, into: number) =>
    request<{ clips: number; filesKept: number }>('POST', `/api/games/${id}/merge`, { into }),
  pickFolder: (title: string) => request<{ path: string | null }>('POST', '/api/pick-folder', { title }),
  changeLocation: (path: string, mode: 'move' | 'switch') =>
    request<unknown>('POST', '/api/library/location', { path, mode }),
  restart: () => request<unknown>('POST', '/api/restart', {}),
  settings: () => getJson<AppSettings>('/api/settings'),
  saveSettings: (s: AppSettings) => request<AppSettings>('PUT', '/api/settings', s),
  bakePreview: (id: number, mode: 'fast' | 'accurate') =>
    request<BakePreview>('POST', `/api/clips/${id}/bake/preview`, { mode }),
  bake: (id: number, mode: 'fast' | 'accurate') => request<unknown>('POST', `/api/clips/${id}/bake`, { mode }),
  bulkUpdate: (
    ids: number[],
    change: {
      addTags?: string[];
      addPeople?: string[];
      removeTags?: string[];
      removePeople?: string[];
      favourite?: boolean;
      game?: string;
    },
  ) => request<{ ok: true; filesKept: number }>('POST', '/api/clips/bulk', { ids, ...change }),
  trash: () => getJson<TrashItem[]>('/api/trash'),
  restoreTrash: (id: number) => request<{ id: number }>('POST', `/api/trash/${id}/restore`, {}),
  emptyTrash: (ids?: number[]) =>
    request<{ files: number; bytes: number }>('POST', '/api/trash/empty', ids ? { ids } : {}),
  bulkRemove: (ids: number[]) =>
    request<{ removed: number; kept: { id: number; error: string }[] }>('POST', '/api/clips/bulk/remove', { ids }),
  deleteClip: (id: number) => request<{ movedTo: string | null }>('DELETE', `/api/clips/${id}`),
  jobs: () => getJson<Job[]>('/api/jobs'),
  cancelJob: (id: number) => request<unknown>('POST', `/api/jobs/${id}/cancel`, {}),
  cancelAllJobs: () => request<{ cancelled: number }>('POST', '/api/jobs/cancel-all', {}),
  clearJobs: () => request<{ cleared: number }>('POST', '/api/jobs/clear', {}),
  about: () => getJson<About>('/api/about'),
  update: () => getJson<UpdateInfo>('/api/update'),
  checkUpdate: () => request<unknown>('POST', '/api/update/check', {}),
  installUpdate: () => request<unknown>('POST', '/api/update/install', {}),
  reveal: (t: FileTarget) => request<unknown>('POST', '/api/files/reveal', t),
  copyFile: (t: FileTarget) => request<unknown>('POST', '/api/files/copy', t),
  retryJob: (id: number) => request<unknown>('POST', `/api/jobs/${id}/retry`, {}),
  retryPrep: (id: number) => request<unknown>('POST', `/api/clips/${id}/prepare`, {}),
  timing: (name: string, ms: number) => request<unknown>('POST', '/api/timing', { name, ms }),
};

export const listFixtures = api.fixtures;

/** Video file types the core imports. Matches the core's list. */
export const VIDEO_EXTS = ['mp4', 'mkv', 'mov', 'webm', 'avi', 'm4v', 'flv', 'ts'];

export const isVideoFile = (name: string) => VIDEO_EXTS.includes(name.split('.').pop()?.toLowerCase() ?? '');

/** Send one video file to the core for import. `onProgress` gets 0..1. */
export function importFile(file: File, game: string, onProgress: (f: number) => void): Promise<void> {
  const { base, token } = endpoint();
  const q = new URLSearchParams({ name: file.name, game, modifiedMs: String(file.lastModified) });
  return new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest();
    xhr.open('POST', `${base}/api/import/file?${q}`);
    xhr.setRequestHeader('x-blackbox-token', token);
    xhr.upload.onprogress = (e) => e.lengthComputable && onProgress(e.loaded / e.total);
    xhr.onload = () => {
      if (xhr.status >= 200 && xhr.status < 300) return resolve();
      let msg = `HTTP ${xhr.status}`;
      try {
        msg = (JSON.parse(xhr.responseText) as { error?: string }).error ?? msg;
      } catch {
        // Not JSON.
      }
      reject(new ApiError(msg));
    };
    xhr.onerror = () => reject(new ApiError('the upload failed'));
    xhr.send(file);
  });
}

export type CoreEvent = 'jobs' | 'inbox' | 'library' | 'settings' | 'update' | 'all';

/** Subscribe to change notifications from the core. Returns unsubscribe. */
export function subscribe(onEvent: (e: CoreEvent) => void): () => void {
  const source = new EventSource(withToken('/api/events'));
  for (const name of ['jobs', 'inbox', 'library', 'settings', 'update', 'all'] as const) {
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

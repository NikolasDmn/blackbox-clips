// The only module that knows how the UI reaches the core. Components import
// from here and never call shell-specific APIs, so the same build runs in the
// Tauri webview and in a normal browser.

export interface CoreEndpoint {
  /** Base URL of the core, without a trailing slash. Empty means same origin. */
  base: string;
  token: string;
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

/** URL for a media file, with the token as a query parameter because media
 *  elements cannot send headers. */
export function mediaUrl(path: string): string {
  const { base, token } = endpoint();
  return `${base}/media/${path.split('/').map(encodeURIComponent).join('/')}?t=${token}`;
}

export async function getJson<T>(path: string): Promise<T> {
  const { base, token } = endpoint();
  const res = await fetch(`${base}${path}`, { headers: { 'x-blackbox-token': token } });
  if (!res.ok) throw new Error(`${path}: HTTP ${res.status}`);
  return (await res.json()) as T;
}

export interface Fixture {
  name: string;
  tracks: number;
}

export const listFixtures = () => getJson<Fixture[]>('/api/fixtures');

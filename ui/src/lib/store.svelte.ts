// App state shared by the views. Data is refetched when the core reports a
// change over server-sent events.

import {
  api,
  subscribe,
  type ClipSort,
  type ClipSummary,
  type Game,
  type InboxEntry,
  type Job,
  type LibraryInfo,
  type Source,
} from './api';

class Store {
  library = $state<LibraryInfo | null>(null);
  games = $state<Game[]>([]);
  clips = $state<ClipSummary[]>([]);
  clipsLoaded = $state(false);
  sources = $state<Source[]>([]);
  inbox = $state<InboxEntry[]>([]);
  jobs = $state<Job[]>([]);
  error = $state('');

  gameFilter = $state<number | null>(null);
  sort = $state<ClipSort>('added');
  selected = $state<number | null>(null);

  readonly newCount = $derived(this.inbox.filter((e) => e.status === 'new').length);
  readonly activeJobs = $derived(this.jobs.filter((j) => j.state === 'queued' || j.state === 'running').length);

  private stop: (() => void) | null = null;
  private pending = new Set<string>();
  private timer: ReturnType<typeof setTimeout> | null = null;

  start(): void {
    if (this.stop) return;
    void this.refreshAll();
    this.stop = subscribe((e) => {
      if (e === 'all') {
        for (const k of ['jobs', 'inbox', 'library']) this.pending.add(k);
      } else {
        this.pending.add(e);
      }
      // Progress events can come several times a second; batch them.
      this.timer ??= setTimeout(() => this.flush(), 150);
    });
  }

  private flush(): void {
    this.timer = null;
    const p = this.pending;
    this.pending = new Set();
    if (p.has('library')) void this.refreshLibrary();
    if (p.has('inbox')) void this.refreshInbox();
    if (p.has('jobs')) void this.refreshJobs();
  }

  async refreshAll(): Promise<void> {
    await Promise.all([this.refreshLibrary(), this.refreshInbox(), this.refreshJobs()]);
  }

  private async guard(f: () => Promise<void>): Promise<void> {
    try {
      await f();
      this.error = '';
    } catch (e) {
      this.error = e instanceof Error ? e.message : String(e);
    }
  }

  refreshLibrary(): Promise<void> {
    return this.guard(async () => {
      const [library, games, clips] = await Promise.all([
        api.library(),
        api.games(),
        api.clips(this.gameFilter, this.sort),
      ]);
      this.library = library;
      this.games = games;
      this.clips = clips;
      this.clipsLoaded = true;
    });
  }

  refreshInbox(): Promise<void> {
    return this.guard(async () => {
      const [sources, inbox] = await Promise.all([api.sources(), api.inbox()]);
      this.sources = sources;
      this.inbox = inbox;
    });
  }

  refreshJobs(): Promise<void> {
    return this.guard(async () => {
      this.jobs = await api.jobs();
    });
  }

  setGame(id: number | null): void {
    this.gameFilter = id;
    void this.refreshLibrary();
  }

  setSort(sort: ClipSort): void {
    this.sort = sort;
    void this.refreshLibrary();
  }
}

export const store = new Store();

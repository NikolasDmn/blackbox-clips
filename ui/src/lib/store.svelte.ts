// App state shared by the views. Data is refetched when the core reports a
// change over server-sent events.

import {
  api,
  subscribe,
  noFilter,
  type ClipFilter,
  type ClipSort,
  type ClipSummary,
  type Game,
  type InboxEntry,
  type AppSettings,
  type Job,
  type LibraryInfo,
  type Person,
  type Source,
  type Tag,
} from './api';

class Store {
  library = $state<LibraryInfo | null>(null);
  games = $state<Game[]>([]);
  clips = $state<ClipSummary[]>([]);
  clipsLoaded = $state(false);
  sources = $state<Source[]>([]);
  inbox = $state<InboxEntry[]>([]);
  jobs = $state<Job[]>([]);
  people = $state<Person[]>([]);
  tags = $state<Tag[]>([]);
  settings = $state<AppSettings | null>(null);
  error = $state('');

  filter = $state<ClipFilter>(noFilter());
  sort = $state<ClipSort>('added');
  selected = $state<number | null>(null);
  /** When the user asked to open a clip, for the click-to-playing time. */
  openRequestedAt: number | null = null;

  /** Files dropped on the window or picked, waiting for the import dialog. */
  dropped = $state<File[]>([]);

  openClip(id: number): void {
    this.openRequestedAt = performance.now();
    window.location.hash = `#/clip/${id}`;
  }

  readonly newCount = $derived(this.inbox.filter((e) => e.status === 'new').length);
  /** Highest failed job id the user has seen in the jobs panel. */
  private seenFailed = $state(0);
  readonly newFailures = $derived(this.jobs.filter((j) => j.state === 'failed' && j.id > this.seenFailed).length);

  seeFailures(): void {
    this.seenFailed = Math.max(this.seenFailed, ...this.jobs.filter((j) => j.state === 'failed').map((j) => j.id));
  }

  readonly activeJobs = $derived(this.jobs.filter((j) => j.state === 'queued' || j.state === 'running').length);

  private stop: (() => void) | null = null;
  private pending = new Set<string>();
  private timer: ReturnType<typeof setTimeout> | null = null;

  start(): void {
    if (this.stop) return;
    void this.refreshAll();
    this.stop = subscribe((e) => {
      if (e === 'all') {
        for (const k of ['jobs', 'inbox', 'library', 'settings']) this.pending.add(k);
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
    if (p.has('settings')) void this.refreshSettings();
  }

  async refreshAll(): Promise<void> {
    await Promise.all([this.refreshLibrary(), this.refreshInbox(), this.refreshJobs(), this.refreshSettings()]);
  }

  refreshSettings(): Promise<void> {
    return this.guard(async () => {
      this.settings = await api.settings();
    });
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
      const [library, games, people, tags, clips] = await Promise.all([
        api.library(),
        api.games(),
        api.people(),
        api.tags(),
        api.clips(this.filter, this.sort),
      ]);
      this.library = library;
      this.games = games;
      this.people = people;
      this.tags = tags;
      // Drop filters on people, tags or games that no longer exist.
      const f = this.filter;
      const people_ = f.people.filter((id) => people.some((p) => p.id === id));
      const tags_ = f.tags.filter((id) => tags.some((t) => t.id === id));
      const game = f.game !== null && games.some((g) => g.id === f.game) ? f.game : null;
      if (people_.length !== f.people.length || tags_.length !== f.tags.length || game !== f.game) {
        this.filter = { ...f, people: people_, tags: tags_, game };
        this.clips = await api.clips(this.filter, this.sort);
      } else {
        this.clips = clips;
      }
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
      const first = this.jobs.length === 0;
      this.jobs = await api.jobs();
      // Failures from before this launch are not news.
      if (first) this.seeFailures();
    });
  }

  private clipsSeq = 0;

  /** Refetch only the grid, dropping answers to older queries. */
  async refreshClips(): Promise<void> {
    const seq = ++this.clipsSeq;
    await this.guard(async () => {
      const clips = await api.clips(this.filter, this.sort);
      if (seq === this.clipsSeq) this.clips = clips;
    });
  }

  setFilter(patch: Partial<ClipFilter>): void {
    this.filter = { ...this.filter, ...patch };
    void this.refreshClips();
  }

  /** Show everything, or one game. Clears the other filters. */
  setGame(id: number | null): void {
    this.filter = { ...noFilter(), game: id };
    void this.refreshClips();
  }

  toggle(kind: 'people' | 'tags', id: number): void {
    const list = this.filter[kind];
    this.setFilter({ [kind]: list.includes(id) ? list.filter((x) => x !== id) : [...list, id] });
  }

  setSort(sort: ClipSort): void {
    this.sort = sort;
    void this.refreshClips();
  }
}

export const store = new Store();

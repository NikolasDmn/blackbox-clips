<script lang="ts">
  import { onMount } from 'svelte';
  import { api, type About, type AppSettings } from '../lib/api';
  import Confirm from '../lib/Confirm.svelte';
  import { bytes } from '../lib/format';
  import Header from '../lib/Header.svelte';
  import PresetTable from '../lib/PresetTable.svelte';
  import { prefs, SCALES } from '../lib/prefs.svelte';
  import { store } from '../lib/store.svelte';

  const SECTIONS = [
    ['library', 'Library'],
    ['storage', 'Storage'],
    ['interface', 'Interface'],
    ['playback', 'Playback'],
    ['encoding', 'Encoding'],
    ['tools', 'ffmpeg'],
    ['startup', 'Startup'],
    ['updates', 'Updates'],
    ['about', 'About'],
  ] as const;

  let draft = $state<AppSettings | null>(null);
  let saved = $state<AppSettings | null>(null);
  let message = $state('');
  let error = $state('');
  let busy = $state(false);
  let ffmpegText = $state('');

  // Library location: acts right away, after its own confirmation.
  let newRoot = $state('');
  let confirmLocation = $state<'move' | 'switch' | null>(null);
  let locationMsg = $state('');
  const moving = $derived(
    store.jobs.some((j) => j.kind === 'move_library' && (j.state === 'queued' || j.state === 'running')),
  );

  async function browse() {
    try {
      const { path } = await api.pickFolder('Choose a folder for the library');
      if (path) newRoot = path;
    } catch (e) {
      locationMsg = e instanceof Error ? e.message : String(e);
    }
  }

  async function applyLocation() {
    const mode = confirmLocation;
    confirmLocation = null;
    if (!mode) return;
    locationMsg = '';
    try {
      await api.changeLocation(newRoot.trim(), mode);
      locationMsg =
        mode === 'move' ? 'Copying the library. Progress is in the jobs list.' : 'Restart to use that library.';
      await store.refreshLibrary();
    } catch (e) {
      locationMsg = e instanceof Error ? e.message : String(e);
    }
  }

  async function restartNow() {
    try {
      await api.restart();
    } catch (e) {
      locationMsg = e instanceof Error ? e.message : String(e);
    }
  }

  let about = $state<About | null>(null);
  async function browseFfmpeg() {
    try {
      const { path } = await api.pickFolder('Choose the folder with ffmpeg and ffprobe');
      if (path) ffmpegText = path;
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    }
  }
  const reveal = (target: 'data' | 'logs') =>
    api.reveal({ target }).catch((e) => (error = e instanceof Error ? e.message : String(e)));

  // Leaving with unsaved changes asks first. Links are caught before they
  // change the page; the choice then follows the link or stays.
  let leaving = $state<string | null>(null);
  function guardLinks(e: MouseEvent) {
    if (!dirty) return;
    const a = (e.target as HTMLElement).closest('a[href^="#"]');
    const href = a?.getAttribute('href');
    if (!href || href === '#/settings') return;
    e.preventDefault();
    e.stopPropagation();
    leaving = href;
  }
  async function leave(saveFirst: boolean) {
    const to = leaving;
    leaving = null;
    if (saveFirst) {
      await save();
      if (error) return;
    } else revert();
    if (to) window.location.hash = to;
  }

  // The section in view is marked in the list on the left.
  let shown = $state<string>('library');
  let content = $state<HTMLElement>();
  function onScroll() {
    if (!content) return;
    const top = content.getBoundingClientRect().top;
    let current = SECTIONS[0][0] as string;
    for (const [id] of SECTIONS) {
      const el = document.getElementById(id);
      if (el && el.getBoundingClientRect().top - top < 80) current = id;
    }
    // At the very bottom the last sections can't reach the top, so mark the last one.
    if (content.scrollTop + content.clientHeight >= content.scrollHeight - 4) {
      current = SECTIONS[SECTIONS.length - 1][0];
    }
    shown = current;
  }

  onMount(async () => {
    api.about().then(
      (a) => (about = a),
      () => {},
    );
    try {
      const s = await api.settings();
      saved = s;
      draft = { ...s };
      ffmpegText = s.ffmpegDir ?? '';
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    }
  });

  const dirty = $derived(
    !!draft && !!saved && JSON.stringify({ ...draft, ffmpegDir: ffmpegText.trim() || null }) !== JSON.stringify(saved),
  );

  async function save() {
    if (!draft) return;
    busy = true;
    error = '';
    message = '';
    try {
      const next = await api.saveSettings({ ...draft, ffmpegDir: ffmpegText.trim() || null });
      const toolsChanged = next.ffmpegDir !== saved?.ffmpegDir;
      saved = next;
      draft = { ...next };
      store.settings = next;
      message = toolsChanged ? 'Saved. The ffmpeg folder is used from the next start.' : 'Saved.';
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    } finally {
      busy = false;
    }
  }

  function revert() {
    if (!saved) return;
    draft = { ...saved };
    ffmpegText = saved.ffmpegDir ?? '';
    error = '';
  }
</script>

<div class="app">
  <Header back />

  <div class="body">
    <nav aria-label="Settings sections">
      <h1>Settings</h1>
      {#each SECTIONS as [id, label] (id)}
        <a
          href="#/settings"
          class:on={shown === id}
          onclick={(e) => (e.preventDefault(), document.getElementById(id)?.scrollIntoView())}
        >
          {label}
        </a>
      {/each}
    </nav>

    {#if draft}
      <div class="content" bind:this={content} onscroll={onScroll}>
        <section class="panel" id="library">
          <span class="title">Library</span>
          {#if store.library}
            {@const lib = store.library}
            <p class="row">Location <span class="mono path">{lib.root}</span></p>
            {#if lib.pendingLocation}
              <p class="warn">
                From the next start the library is <span class="mono">{lib.pendingLocation}</span>. Changes you make
                before then stay in the current one.
              </p>
              {#if lib.canRestart}
                <button class="primary start" onclick={restartNow}>Restart now</button>
              {:else}
                <p class="muted small">Restart the server to use it.</p>
              {/if}
            {:else if !lib.canChangeLocation}
              <p class="muted small">
                The location is set when the app starts (--library or BLACKBOX_LIBRARY), so it cannot be changed here.
              </p>
            {:else}
              <div class="row wide">
                <input
                  type="text"
                  class="mono"
                  bind:value={newRoot}
                  placeholder="New folder"
                  aria-label="New library folder"
                />
                {#if lib.canPickFolders}<button onclick={browse}>Browse…</button>{/if}
              </div>
              <div class="row">
                <button onclick={() => (confirmLocation = 'move')} disabled={!newRoot.trim() || moving}>
                  Move library here…
                </button>
                <button onclick={() => (confirmLocation = 'switch')} disabled={!newRoot.trim() || moving}>
                  Use the library in this folder…
                </button>
              </div>
              <p class="muted small">
                Move copies everything to an empty folder and checks every file. Use switches to a library that is
                already in that folder. Both take effect after a restart.
              </p>
            {/if}
            {#if locationMsg && !lib.pendingLocation}<p class="small">{locationMsg}</p>{/if}
          {/if}
        </section>

        <section class="panel" id="storage">
          <span class="title">Storage</span>
          <fieldset>
            <label class="choice">
              <input type="radio" bind:group={draft.storageMode} value="keep" />
              <span>
                <strong>Keep everything</strong>
                <span class="muted">Edits stay as notes on the clip. Library files never change.</span>
              </span>
            </label>
            <label class="choice">
              <input type="radio" bind:group={draft.storageMode} value="save" />
              <span>
                <strong>Save storage</strong>
                <span class="muted">
                  Adds a Bake button that writes cuts and the mix into the library file to save space.
                </span>
              </span>
            </label>
          </fieldset>
          {#if draft.storageMode === 'save'}
            <p class="warn">
              A bake replaces the library file. Anything cut away, and any muted track, is gone for good unless you keep
              previous versions below. Every bake still asks first.
            </p>
            <label class="row">
              Keep previous versions for
              <input type="number" min="0" max="365" bind:value={draft.keepPreviousDays} />
              days
              <span class="muted small">(0 deletes them right away)</span>
            </label>
          {/if}
          <label class="row">
            <input type="checkbox" bind:checked={draft.deleteOriginals} />
            Delete originals after import by default
          </label>
          <p class="muted small">
            An original is only deleted once its library copy matches it in size and hash. It goes to the system trash.
          </p>
        </section>

        <section class="panel" id="interface">
          <span class="title">Interface</span>
          <label class="row">
            Interface size
            <select value={prefs.value.scale} onchange={(e) => prefs.set({ scale: Number(e.currentTarget.value) })}>
              {#each SCALES as s (s)}
                <option value={s}>{s}%</option>
              {/each}
            </select>
          </label>
          <p class="muted small">
            Makes text and controls larger or smaller on this computer. Ctrl and plus or minus do the same, and Ctrl and
            0 resets it. This applies right away and does not need saving.
          </p>
        </section>

        <section class="panel" id="playback">
          <span class="title">Playback</span>
          <label class="row">
            Audio offset
            <input type="number" min="-500" max="500" step="5" bind:value={draft.avOffsetMs} />
            ms
          </label>
          <p class="muted small">
            Plays all audio tracks later (positive) or earlier (negative) than the video, if sound and picture look out
            of step on this computer.
          </p>
        </section>

        <section class="panel" id="encoding">
          <span class="title">Encoding</span>
          <label class="row">
            <input type="checkbox" bind:checked={draft.sizeWarnings} />
            Warn when a clip is too long to fit its size limit at acceptable quality
          </label>
          <PresetTable />
        </section>

        <section class="panel" id="tools">
          <span class="title">ffmpeg</span>
          <label class="row wide">
            Folder
            <input
              type="text"
              class="mono"
              bind:value={ffmpegText}
              placeholder="Bundled copy"
              aria-label="ffmpeg folder"
            />
            {#if store.library?.canPickFolders}<button onclick={browseFfmpeg}>Browse…</button>{/if}
          </label>
          <p class="muted small">
            Leave empty to use the ffmpeg that ships with the app. A folder must hold both ffmpeg and ffprobe. Applies
            from the next start.
          </p>
        </section>

        <section class="panel" id="startup">
          <span class="title">Startup</span>
          {#if store.library?.canStartAtLogin}
            <label class="row">
              <input type="checkbox" bind:checked={draft.startAtLogin} />
              Start Blackbox Clips in the background when you sign in
            </label>
            <p class="muted small">
              It waits in the system tray and keeps the inbox up to date. While this is on, closing the window keeps
              Blackbox Clips running in the tray; use Quit in the tray menu to stop it. Takes effect from the next
              start.
            </p>
          {:else}
            <p class="muted small">Starting at sign-in is available in the desktop app.</p>
          {/if}
        </section>

        <section class="panel" id="updates">
          <span class="title">Updates</span>
          {#if store.update?.supported}
            {@const u = store.update}
            <label class="row">
              <input type="checkbox" bind:checked={draft.checkUpdates} />
              Check for a newer version when Blackbox Clips starts
            </label>
            <p class="muted small">
              The check only reads which version is newest on the project's GitHub releases page. Nothing is downloaded
              or installed until you press Update.
            </p>
            <div class="row">
              <span class="small">
                {#if u.status === 'checking'}
                  Checking…
                {:else if u.status === 'upToDate'}
                  You have the newest version, <span class="mono">{u.current}</span>.
                {:else if u.status === 'available'}
                  <span class="mono">{u.version}</span> is available. You have <span class="mono">{u.current}</span>.
                {:else if u.status === 'downloading'}
                  Downloading <span class="mono">{u.version}</span>… {Math.round((u.progress ?? 0) * 100)}%
                {:else if u.status === 'error'}
                  <span class="warn">{u.error}</span>
                {:else}
                  Version <span class="mono">{u.current}</span>.
                {/if}
              </span>
              <div class="grow"></div>
              {#if u.status === 'available'}
                <button class="primary" onclick={() => api.installUpdate().catch(() => {})}>Update and restart</button>
              {:else}
                <button
                  disabled={u.status === 'checking' || u.status === 'downloading'}
                  onclick={() => api.checkUpdate().catch(() => {})}
                >
                  Check now
                </button>
              {/if}
            </div>
          {:else}
            <p class="muted small">The Windows app can update itself. Elsewhere, install the new version by hand.</p>
          {/if}
        </section>

        <section class="panel" id="about">
          <span class="title">About</span>
          <p class="small">Blackbox Clips keeps everything on this computer. It has no accounts, ads or tracking.</p>
          {#if about}
            <p class="small">Version <span class="mono">{about.version}</span></p>
            <p class="small muted" title={about.ffmpegPath}><span class="mono">{about.ffmpeg}</span></p>
            <p class="small muted">App data: <span class="mono">{about.dataDir}</span></p>
            {#if store.library?.canReveal}
              <div class="row">
                <button onclick={() => reveal('data')}>Open data folder</button>
                <button onclick={() => reveal('logs')}>Open logs</button>
              </div>
            {:else}
              <p class="small muted">Logs: <span class="mono">{about.logsDir}</span></p>
            {/if}
          {/if}
          {#if store.library}
            <p class="small muted">Library: <span class="mono">{store.library.root}</span></p>
          {/if}
          <details class="small">
            <summary>Keyboard shortcuts</summary>
            <p class="muted">Everything also works with the mouse. These are extras.</p>
            <dl class="keys">
              <dt>Ctrl F</dt>
              <dd>Search the library</dd>
              <dt>Ctrl A</dt>
              <dd>Pick every clip in the grid</dd>
              <dt>Delete</dt>
              <dd>Remove the picked clips (library) or the selected segment (player)</dd>
              <dt>Space</dt>
              <dd>Play or pause</dd>
              <dt>← →</dt>
              <dd>Back or forward 1 s, 5 s with Shift</dd>
              <dt>, .</dt>
              <dd>One frame back or forward</dd>
              <dt>S</dt>
              <dd>Split at the playhead</dd>
              <dt>1 to 9</dt>
              <dd>Mute or unmute a track</dd>
              <dt>E</dt>
              <dd>Export</dd>
              <dt>F</dt>
              <dd>Full view</dd>
              <dt>Ctrl Z, Ctrl Y</dt>
              <dd>Undo, redo</dd>
              <dt>Ctrl + − 0</dt>
              <dd>Interface size</dd>
              <dt>Escape</dt>
              <dd>Close the top dialog or panel</dd>
            </dl>
          </details>
        </section>
      </div>
    {:else if error}
      <p class="error">{error}</p>
    {/if}
  </div>

  <div class="actions">
    {#if error && draft}<span class="error small">{error}</span>{/if}
    {#if message}<span class="muted small">{message}</span>{/if}
    <div class="grow"></div>
    <button onclick={revert} disabled={!dirty || busy}>Revert</button>
    <button class="primary" onclick={save} disabled={!dirty || busy}>Save changes</button>
  </div>
</div>

<svelte:window onclickcapture={guardLinks} />

{#if leaving}
  <Confirm
    title="Unsaved changes"
    action="Save and leave"
    onconfirm={() => leave(true)}
    oncancel={() => (leaving = null)}
  >
    <p>Some settings are changed but not saved.</p>
    <p><button class="link" onclick={() => leave(false)}>Leave without saving</button></p>
  </Confirm>
{/if}

{#if confirmLocation === 'move' && store.library}
  <Confirm
    title="Move library"
    action="Copy library"
    onconfirm={applyLocation}
    oncancel={() => (confirmLocation = null)}
  >
    <p>
      Every file in the library is copied to <span class="mono">{newRoot}</span> and checked by size and hash. It needs
      about <span class="mono">{bytes(store.library.sizeBytes)}</span> of free space there, plus the playback cache.
    </p>
    <p>
      When the copy is done, restart to use it. The current folder stays exactly as it is; delete it yourself once you
      are happy with the new one.
    </p>
  </Confirm>
{:else if confirmLocation === 'switch' && store.library}
  <Confirm
    title="Use another library"
    action="Use this library"
    onconfirm={applyLocation}
    oncancel={() => (confirmLocation = null)}
  >
    <p>From the next start the app uses the library in <span class="mono">{newRoot}</span>.</p>
    <p>
      The current library stays in <span class="mono">{store.library.root}</span>, unchanged, and you can switch back.
    </p>
  </Confirm>
{/if}

<style>
  nav a.on {
    color: var(--text);
  }
  .keys {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: 4px 14px;
    margin: 8px 0 0;
  }
  .keys dt {
    font-family: var(--mono, 'JetBrains Mono', monospace);
    color: var(--text);
  }
  .keys dd {
    margin: 0;
    color: var(--muted);
  }
  .link {
    border: 0;
    background: none;
    padding: 0;
    color: var(--muted);
    text-decoration: underline;
  }
  .app {
    height: 100%;
    display: flex;
    flex-direction: column;
  }
  .body {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 180px 1fr;
    gap: 24px;
    padding: 6px 24px 0;
  }
  nav {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  h1 {
    margin: 0 0 12px;
    font-size: 22px;
  }
  nav a {
    color: var(--muted);
    text-decoration: none;
    padding: 5px 8px;
    border-radius: var(--radius);
    font-size: 13px;
  }
  nav a:hover {
    color: var(--text);
    background: var(--raised);
  }
  .content {
    overflow: auto;
    display: flex;
    flex-direction: column;
    gap: 22px;
    padding: 12px 4px 24px 0;
    max-width: 760px;
  }
  .panel {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  fieldset {
    border: 0;
    padding: 0;
    margin: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .choice {
    display: flex;
    gap: 10px;
    align-items: flex-start;
    font-size: 13px;
  }
  .choice > span {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
  }
  .path {
    color: var(--muted);
    font-size: 12px;
    overflow-wrap: anywhere;
  }
  .start {
    align-self: flex-start;
  }
  .row input[type='number'] {
    width: 72px;
  }
  .wide input {
    flex: 1;
    background: var(--raised);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius);
    padding: 4px 8px;
    font-size: 12px;
  }
  input[type='radio'],
  input[type='checkbox'] {
    accent-color: var(--accent);
  }
  p {
    margin: 0;
  }
  .small {
    font-size: 12px;
  }
  .muted {
    color: var(--muted);
  }
  .warn {
    font-size: 12px;
    color: var(--warn);
    border: 1px solid var(--warn);
    border-radius: var(--radius);
    padding: 8px 10px;
  }
  .error {
    color: var(--bad);
  }
  .actions {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 12px 24px 16px;
    border-top: 1px solid var(--line);
  }
  .grow {
    flex: 1;
  }
</style>

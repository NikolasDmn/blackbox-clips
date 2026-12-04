<script lang="ts">
  import { store } from './store.svelte';
  import JobsPanel from './JobsPanel.svelte';

  let { back = false, tab = 'library' }: { back?: boolean; tab?: 'library' | 'showcase' | null } = $props();
  let jobsOpen = $state(false);
</script>

<header>
  {#if back}
    <a class="button" href="#/">‹ Library</a>
  {/if}
  <a class="brand" href="#/" aria-label="Blackbox Clips library">
    <span class="logo">
      <svg width="14" height="14" viewBox="0 0 14 14" aria-hidden="true">
        <path d="M3 1.5v11l9-5.5z" fill="#0b0c0d" />
      </svg>
    </span>
    <span class="name">Blackbox Clips</span>
  </a>
  {#if !back}
    <nav class="tabs" aria-label="Views">
      <a href="#/" class:on={tab === 'library'} aria-current={tab === 'library' ? 'page' : undefined}>Library</a>
      <a href="#/showcase" class:on={tab === 'showcase'} aria-current={tab === 'showcase' ? 'page' : undefined}>
        Showcase
      </a>
    </nav>
  {/if}
  <div class="grow"></div>
  <div class="jobs">
    <button
      class="link"
      onclick={() => {
        jobsOpen = !jobsOpen;
        store.seeFailures();
      }}
      aria-expanded={jobsOpen}
    >
      <span class="dot" class:idle={store.activeJobs === 0} class:failed={store.newFailures > 0}></span>
      {store.activeJobs === 0
        ? 'No jobs running'
        : `${store.activeJobs} job${store.activeJobs === 1 ? '' : 's'} running`}
      {#if store.newFailures > 0}
        <span class="failures">· {store.newFailures} failed</span>
      {/if}
    </button>
    {#if jobsOpen}
      <JobsPanel onclose={() => (jobsOpen = false)} />
    {/if}
  </div>
  <a class="link" href="#/settings">Settings</a>
  {#if !back}
    <a class="button primary" href="#/inbox">Inbox · {store.newCount}</a>
  {/if}
</header>

<style>
  header {
    height: 64px;
    flex: none;
    display: flex;
    align-items: center;
    gap: 20px;
    padding: 0 24px;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    color: inherit;
    text-decoration: none;
  }
  .logo {
    width: 30px;
    height: 30px;
    border-radius: var(--radius);
    background: var(--accent);
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .name {
    font-size: 17px;
    font-weight: 700;
  }
  .grow {
    flex: 1;
  }
  .tabs {
    display: flex;
    gap: 4px;
    margin-left: 12px;
  }
  .tabs a {
    color: var(--muted);
    text-decoration: none;
    font-size: 14px;
    padding: 5px 12px;
    border: 1px solid transparent;
    border-radius: var(--radius);
  }
  .tabs a:hover {
    color: var(--text);
  }
  .tabs a.on {
    color: var(--text);
    border-color: var(--line-strong);
    background: var(--raised);
  }
  .jobs {
    position: relative;
  }
  .link {
    text-decoration: none;
    background: none;
    border: 0;
    color: var(--muted);
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    padding: 4px 6px;
  }
  .link:hover {
    color: var(--text);
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: var(--radius);
    background: var(--accent);
  }
  .dot.idle {
    background: var(--line-strong);
  }
  .dot.failed {
    background: var(--bad);
  }
  .failures {
    color: var(--bad);
  }
</style>

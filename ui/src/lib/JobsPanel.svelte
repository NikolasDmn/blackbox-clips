<script lang="ts">
  import { api } from './api';
  import { escapeLayer } from './escape';
  import { explainError } from './format';
  import { store } from './store.svelte';

  let { onclose }: { onclose: () => void } = $props();

  $effect(() => escapeLayer(() => onclose()));

  const kindLabel = {
    import: 'Importing',
    build_cache: 'Preparing for playback',
    waveforms: 'Building audio waveforms',
    export: 'Exporting',
    bake: 'Applying edits to the file',
    move_library: 'Moving the library',
    unknown: 'Job',
  } as const;
</script>

<div class="panel jobs">
  <span class="title">Jobs</span>
  {#if store.jobs.length}
    <div class="tools">
      {#if store.activeJobs > 1}
        <button class="small" onclick={() => api.cancelAllJobs().catch(() => {})}>Cancel all</button>
      {/if}
      {#if store.jobs.some((j) => j.state !== 'queued' && j.state !== 'running')}
        <button class="small" onclick={() => api.clearJobs().catch(() => {})}>Clear finished</button>
      {/if}
    </div>
  {/if}
  <div class="scroll">
    {#each store.jobs as job (job.id)}
      <div class="job">
        <div class="row">
          <span class="kind">{kindLabel[job.kind]}</span>
          <span class="label" title={job.label}>{job.label}</span>
          <span class="mono state {job.state}">
            {job.state === 'running' ? `${Math.round(job.progress * 100)}%` : job.state}
          </span>
          {#if job.state === 'queued' || job.state === 'running'}
            <button class="small" onclick={() => api.cancelJob(job.id)}>Cancel</button>
          {:else if job.state === 'failed' || job.state === 'cancelled'}
            <button class="small" onclick={() => api.retryJob(job.id)}>Try again</button>
          {:else if job.exportId !== null && store.library?.canReveal}
            {@const target = { target: 'export' as const, id: job.exportId }}
            <button class="small" onclick={() => api.reveal(target).catch(() => {})}>Show</button>
            <button
              class="small"
              title="Copy the file to paste it elsewhere"
              onclick={() => api.copyFile(target).catch(() => {})}
            >
              Copy
            </button>
          {/if}
        </div>
        {#if job.state === 'running'}
          <div class="bar"><div style:width="{job.progress * 100}%"></div></div>
        {/if}
        {#if job.error}
          <div class="error" class:note={job.state === 'done'} title={job.error}>
            {job.state === 'done' ? job.error : explainError(job.error)}
          </div>
        {/if}
      </div>
    {:else}
      <p class="muted">Nothing has run yet.</p>
    {/each}
  </div>
</div>

<style>
  .tools {
    display: flex;
    justify-content: flex-end;
    gap: 6px;
    margin-bottom: 8px;
  }
  .tools button {
    font-size: 12px;
    padding: 1px 8px;
  }
  .jobs {
    position: absolute;
    top: calc(100% + 14px);
    right: 0;
    width: 420px;
    max-height: calc(var(--vh, 1vh) * 60);
    display: flex;
    flex-direction: column;
    z-index: 10;
    background: var(--panel);
  }
  .job {
    padding: 8px 0;
    border-bottom: 1px solid var(--line);
  }
  .job:last-child {
    border-bottom: 0;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 10px;
    font-size: 13px;
  }
  .kind {
    color: var(--muted);
    flex: none;
  }
  .label {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .state {
    font-size: 12px;
    color: var(--muted);
  }
  .state.failed {
    color: var(--bad);
  }
  .state.running {
    color: var(--accent);
  }
  .bar {
    height: 3px;
    background: var(--line-strong);
    margin-top: 6px;
  }
  .bar > div {
    height: 3px;
    background: var(--accent);
  }
  .error {
    color: var(--bad);
    font-size: 11px;
    margin-top: 4px;
    word-break: break-word;
  }
  .error.note {
    color: var(--warn);
  }
  .muted {
    color: var(--muted);
    margin: 0;
    font-size: 13px;
  }
  .small {
    padding: 1px 8px;
    font-size: 12px;
  }
</style>

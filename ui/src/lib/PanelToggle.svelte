<script lang="ts">
  // A small button that shows or hides a side panel.
  let { side, open, label, onclick }: { side: 'left' | 'right'; open: boolean; label: string; onclick: () => void } =
    $props();
</script>

<button class="toggle" class:open {onclick} aria-pressed={open} title="{open ? 'Hide' : 'Show'} {label}">
  <svg width="16" height="14" viewBox="0 0 16 14" aria-hidden="true">
    <rect x="0.5" y="0.5" width="15" height="13" rx="2" fill="none" stroke="currentColor" />
    {#if side === 'left'}
      <rect x="1" y="1" width="5" height="12" fill={open ? 'currentColor' : 'none'} opacity="0.5" />
      <line x1="6" y1="1" x2="6" y2="13" stroke="currentColor" />
    {:else}
      <rect x="10" y="1" width="5" height="12" fill={open ? 'currentColor' : 'none'} opacity="0.5" />
      <line x1="10" y1="1" x2="10" y2="13" stroke="currentColor" />
    {/if}
  </svg>
  <span class="visually-hidden">{open ? 'Hide' : 'Show'} {label}</span>
</button>

<style>
  .toggle {
    flex: none;
    display: inline-flex;
    align-items: center;
    padding: 5px 7px;
    color: var(--muted);
  }
  .toggle:hover,
  .toggle.open {
    color: var(--text);
  }
  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
  }
</style>

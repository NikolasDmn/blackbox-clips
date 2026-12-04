<script lang="ts">
  import { escapeLayer } from './escape';

  // A small right-click menu. Every item here is also reachable by a button
  // somewhere else; the menu is a shortcut.

  export interface MenuItem {
    label: string;
    onclick: () => void;
    disabled?: boolean;
    danger?: boolean;
  }

  let { x, y, items, onclose }: { x: number; y: number; items: MenuItem[]; onclose: () => void } = $props();

  let menu = $state<HTMLDivElement>();
  $effect(() => escapeLayer(() => onclose()));
  // Keep the menu on screen near the right and bottom edges.
  let left = $state(0);
  let top = $state(0);
  $effect(() => {
    if (!menu) return;
    const r = menu.getBoundingClientRect();
    const zoom = r.width / menu.offsetWidth || 1;
    const vw = window.innerWidth / zoom;
    const vh = window.innerHeight / zoom;
    left = Math.min(x, vw - menu.offsetWidth - 4);
    top = Math.min(y, vh - menu.offsetHeight - 4);
    menu.querySelector('button')?.focus();
  });

  function choose(item: MenuItem) {
    if (item.disabled) return;
    onclose();
    item.onclick();
  }
</script>

<svelte:window onblur={onclose} onresize={onclose} onwheel={onclose} />

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="catcher" onclick={onclose} oncontextmenu={(e) => (e.preventDefault(), onclose())}></div>
<div class="menu" role="menu" bind:this={menu} style:left="{left}px" style:top="{top}px">
  {#each items as item (item.label)}
    <button role="menuitem" class:danger={item.danger} disabled={item.disabled} onclick={() => choose(item)}>
      {item.label}
    </button>
  {/each}
</div>

<style>
  .catcher {
    position: fixed;
    inset: 0;
    z-index: 70;
  }
  .menu {
    position: fixed;
    z-index: 71;
    min-width: 180px;
    padding: 4px;
    display: flex;
    flex-direction: column;
    background: var(--raised);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius);
  }
  button {
    text-align: left;
    border: 0;
    background: none;
    padding: 5px 10px;
    font-size: 13px;
  }
  button:hover:not(:disabled),
  button:focus-visible {
    background: var(--line);
    outline: 0;
  }
  button:disabled {
    color: var(--muted);
  }
  .danger {
    color: var(--bad);
  }
</style>

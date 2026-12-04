<script lang="ts">
  // Confirmation for actions that remove or rewrite files. The body says
  // what is lost; the confirm button names the action.

  import type { Snippet } from 'svelte';
  import { escapeLayer } from './escape';

  let {
    title,
    action,
    danger = false,
    busy = false,
    children,
    onconfirm,
    oncancel,
  }: {
    title: string;
    action: string;
    danger?: boolean;
    busy?: boolean;
    children: Snippet;
    onconfirm: () => void;
    oncancel: () => void;
  } = $props();

  $effect(() => escapeLayer(() => oncancel()));
</script>

<div class="backdrop" role="presentation" onclick={(e) => e.target === e.currentTarget && oncancel()}>
  <div class="panel dialog" role="alertdialog" aria-label={title}>
    <span class="title">{title}</span>
    <div class="body">{@render children()}</div>
    <div class="actions">
      <button onclick={oncancel}>Cancel</button>
      <button class:primary={!danger} class:danger onclick={onconfirm} disabled={busy}>{action}</button>
    </div>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 60;
    background: rgba(8, 9, 10, 0.72);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 24px;
  }
  .dialog {
    width: min(480px, 100%);
    padding: 22px 20px 16px;
  }
  .body {
    font-size: 13px;
    line-height: 1.55;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .body :global(p) {
    margin: 0;
  }
  .body :global(.mono) {
    font-family: var(--mono);
    font-size: 12px;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 18px;
  }
  .danger {
    border-color: var(--bad);
    color: var(--bad);
  }
  .danger:hover:not(:disabled) {
    background: var(--bad);
    color: var(--accent-ink);
  }
</style>

<script lang="ts">
  // A list of names as removable chips, with a text box that suggests known
  // names. Enter or comma adds what was typed; Backspace in an empty box
  // removes the last chip.

  let {
    values,
    suggestions,
    label,
    placeholder = 'Add…',
    onchange,
  }: {
    values: string[];
    suggestions: string[];
    label: string;
    placeholder?: string;
    onchange: (values: string[]) => void;
  } = $props();

  let text = $state('');
  let open = $state(false);
  let active = $state(0);

  const lower = (s: string) => s.toLocaleLowerCase();
  const has = (name: string) => values.some((v) => lower(v) === lower(name));

  const matches = $derived.by(() => {
    const t = lower(text.trim());
    return suggestions.filter((s) => !has(s) && (t === '' || lower(s).includes(t))).slice(0, 8);
  });

  function add(name: string) {
    const n = name.trim().replace(/\s+/g, ' ');
    text = '';
    active = 0;
    if (!n || has(n)) return;
    onchange([...values, n]);
  }

  function remove(i: number) {
    onchange(values.filter((_, j) => j !== i));
  }

  function key(e: KeyboardEvent) {
    if (e.key === 'Enter' || e.key === ',') {
      e.preventDefault();
      const exact = matches.find((m) => lower(m) === lower(text.trim()));
      if (open && matches.length && text.trim() && !exact && matches[active]) add(matches[active]);
      else add(exact ?? text);
    } else if (e.key === 'Backspace' && text === '' && values.length) {
      remove(values.length - 1);
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      open = true;
      active = Math.min(active + 1, matches.length - 1);
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      active = Math.max(active - 1, 0);
    } else if (e.key === 'Escape') {
      open = false;
    }
  }
</script>

<div class="chips">
  {#each values as v, i (v)}
    <span class="chip">
      {v}
      <button type="button" class="x" onclick={() => remove(i)} aria-label="Remove {v}">×</button>
    </span>
  {/each}
  <div class="entry">
    <input
      type="text"
      bind:value={text}
      {placeholder}
      aria-label={label}
      onkeydown={key}
      oninput={() => {
        open = true;
        active = 0;
      }}
      onfocus={() => (open = true)}
      onblur={() => {
        // Let a click on a suggestion land first.
        setTimeout(() => (open = false), 120);
        if (text.trim()) add(text);
      }}
    />
    {#if open && matches.length > 0}
      <ul class="menu" role="listbox">
        {#each matches as m, i (m)}
          <li role="option" aria-selected={i === active}>
            <button
              type="button"
              class:active={i === active}
              onmousedown={(e) => e.preventDefault()}
              onclick={() => add(m)}
            >
              {m}
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
</div>

<style>
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 1px 4px 1px 8px;
    border: 1px solid var(--line-strong);
    border-radius: var(--radius);
    font-size: 13px;
    background: var(--raised);
  }
  .x {
    border: 0;
    background: none;
    color: var(--muted);
    padding: 0 3px;
    font-size: 14px;
    line-height: 1;
  }
  .x:hover {
    color: var(--text);
  }
  .entry {
    position: relative;
    flex: 1;
    min-width: 80px;
  }
  input {
    width: 100%;
    background: transparent;
    border: 0;
    outline: 0;
    padding: 3px 2px;
    font-size: 13px;
  }
  .menu {
    position: absolute;
    z-index: 10;
    left: 0;
    top: 100%;
    min-width: 160px;
    margin: 2px 0 0;
    padding: 4px;
    list-style: none;
    background: var(--panel);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius);
  }
  .menu button {
    width: 100%;
    text-align: left;
    border: 0;
    background: none;
    padding: 4px 8px;
    font-size: 13px;
    border-radius: var(--radius);
  }
  .menu button.active,
  .menu button:hover {
    background: var(--raised);
  }
</style>

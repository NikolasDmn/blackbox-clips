// Escape closes only the topmost open layer: a dialog over the jobs panel
// closes the dialog and leaves the panel open. Each layer registers while it
// is open, and the newest one gets the key.

const stack: (() => void)[] = [];
let installed = false;

function onKey(e: KeyboardEvent): void {
  if (e.key !== 'Escape' || stack.length === 0) return;
  e.preventDefault();
  e.stopImmediatePropagation();
  stack[stack.length - 1]();
}

/** Register a layer. Returns the function that removes it. */
export function escapeLayer(close: () => void): () => void {
  if (!installed && typeof window !== 'undefined') {
    window.addEventListener('keydown', onKey, true);
    installed = true;
  }
  stack.push(close);
  return () => {
    const i = stack.lastIndexOf(close);
    if (i >= 0) stack.splice(i, 1);
  };
}

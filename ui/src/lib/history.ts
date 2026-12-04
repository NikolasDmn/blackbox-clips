// Undo and redo for the editor. Changes that come in quick succession (a
// slider or edge drag) are one step.

export class History<T> {
  private past: T[] = [];
  private future: T[] = [];
  private lastAt = -Infinity;
  private lastGroup = '';

  constructor(
    private readonly limit = 100,
    private readonly groupMs = 800,
  ) {}

  /**
   * Call before a change with the state as it was. `group` names the kind of
   * change; the same kind within `groupMs` of the last one joins its step.
   */
  record(before: T, group: string, now = Date.now()): void {
    if (group !== this.lastGroup || now - this.lastAt > this.groupMs) {
      this.past.push(before);
      if (this.past.length > this.limit) this.past.shift();
    }
    this.future = [];
    this.lastAt = now;
    this.lastGroup = group;
  }

  /** The state to go back to, given the current one. */
  undo(current: T): T | null {
    const prev = this.past.pop();
    if (prev === undefined) return null;
    this.future.push(current);
    this.lastGroup = '';
    return prev;
  }

  redo(current: T): T | null {
    const next = this.future.pop();
    if (next === undefined) return null;
    this.past.push(current);
    this.lastGroup = '';
    return next;
  }

  get canUndo(): boolean {
    return this.past.length > 0;
  }
  get canRedo(): boolean {
    return this.future.length > 0;
  }
}

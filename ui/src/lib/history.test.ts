import { describe, expect, it } from 'vitest';
import { History } from './history';

describe('History', () => {
  it('undoes and redoes steps', () => {
    const h = new History<number>();
    h.record(0, 'a', 0);
    h.record(1, 'b', 10);
    expect(h.undo(2)).toBe(1);
    expect(h.undo(1)).toBe(0);
    expect(h.undo(0)).toBeNull();
    expect(h.redo(0)).toBe(1);
    expect(h.redo(1)).toBe(2);
    expect(h.canRedo).toBe(false);
  });

  it('groups quick changes of one kind', () => {
    const h = new History<number>(100, 800);
    h.record(0, 'gain', 0);
    h.record(1, 'gain', 300);
    h.record(2, 'gain', 600);
    h.record(3, 'cut', 700);
    expect(h.undo(4)).toBe(3);
    expect(h.undo(3)).toBe(0);
  });

  it('a new change clears redo', () => {
    const h = new History<number>();
    h.record(0, 'a', 0);
    h.undo(1);
    h.record(0, 'b', 5000);
    expect(h.canRedo).toBe(false);
  });
});

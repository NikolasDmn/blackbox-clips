import { describe, expect, it } from 'vitest';
import { escapeLayer } from './escape';

describe('escapeLayer', () => {
  it('closes only the newest open layer', () => {
    const closed: string[] = [];
    const listeners: ((e: KeyboardEvent) => void)[] = [];
    (globalThis as { window?: unknown }).window = {
      addEventListener: (_: string, f: (e: KeyboardEvent) => void) => listeners.push(f),
    };
    const offPanel = escapeLayer(() => closed.push('panel'));
    const offDialog = escapeLayer(() => closed.push('dialog'));
    const press = () =>
      listeners.forEach((f) =>
        f({ key: 'Escape', preventDefault() {}, stopImmediatePropagation() {} } as KeyboardEvent),
      );
    press();
    expect(closed).toEqual(['dialog']);
    offDialog();
    press();
    expect(closed).toEqual(['dialog', 'panel']);
    offPanel();
    press();
    expect(closed).toEqual(['dialog', 'panel']);
  });
});

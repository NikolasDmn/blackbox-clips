import { describe, expect, it } from 'vitest';
import { clipQuery, noFilter } from './api';

describe('clipQuery', () => {
  it('sends only the filters that are set', () => {
    expect(clipQuery(noFilter(), 'added')).toBe('sort=added');
  });

  it('joins ids and trims the search text', () => {
    const q = clipQuery({ game: 2, people: [1, 4], tags: [7], favourite: true, q: '  roof & co ' }, 'name');
    expect(Object.fromEntries(new URLSearchParams(q))).toEqual({
      sort: 'name',
      game: '2',
      people: '1,4',
      tags: '7',
      favourite: 'true',
      q: 'roof & co',
    });
  });
});

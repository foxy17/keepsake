import type { PhotoItem } from '@photofinder/shared';
import { flatten, Selection } from './selection';

describe('Selection', () => {
  it('toggles ids on and off', () => {
    const s = new Selection().toggle(1).toggle(2).toggle(1);
    expect(s.ids).toEqual([2]);
    expect(s.has(2)).toBe(true);
    expect(s.has(1)).toBe(false);
  });
  it('selects all and clears', () => {
    const s = new Selection().selectAll([1, 2, 3]);
    expect(s.count).toBe(3);
    expect(s.clear().count).toBe(0);
  });
  it('is immutable', () => {
    const a = new Selection();
    const b = a.toggle(5);
    expect(a.count).toBe(0);
    expect(b.count).toBe(1);
  });
  it('keepOnly drops ids that are gone', () => {
    expect(new Selection().selectAll([1, 2, 3]).keepOnly([3, 1, 9]).ids).toEqual([1, 3]);
  });
});

describe('flatten', () => {
  const photo = (id: number, similar?: number[]): PhotoItem => ({
    id,
    width: 600,
    height: 400,
    score: null,
    ...(similar ? { similar: similar.map((s) => photo(s)) } : {}),
  });

  it('flatten keeps order and opens only the asked bursts', () => {
    const items = [photo(5, [3, 9]), photo(1), photo(7, [2]), photo(4, [8, 6])];
    expect(flatten(items, new Set()).map((p) => p.id)).toEqual([5, 1, 7, 4]);
    expect(flatten(items, new Set([7])).map((p) => p.id)).toEqual([5, 1, 7, 2, 4]);
    expect(flatten(items, new Set([5, 4])).map((p) => p.id)).toEqual([5, 3, 9, 1, 7, 4, 8, 6]);
    // An open id without a burst, or one not in the list, changes nothing.
    expect(flatten(items, new Set([1, 99])).map((p) => p.id)).toEqual([5, 1, 7, 4]);
    // The tiles themselves are the same objects, and the input is left alone.
    expect(flatten(items, new Set([5]))[0]).toBe(items[0]);
    expect(items.map((p) => p.id)).toEqual([5, 1, 7, 4]);
  });
});

import { Selection } from './selection';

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

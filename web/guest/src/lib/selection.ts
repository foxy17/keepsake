import type { PhotoItem } from '@photofinder/shared';

/**
 * The photos as the grid and the viewer show them: the tiles in order, each followed by the other
 * frames of its burst (`similar`) when its id is in `open`. A closed burst is its shown frame only.
 */
export function flatten(items: PhotoItem[], open: ReadonlySet<number>): PhotoItem[] {
  if (open.size === 0) return items;
  const out: PhotoItem[] = [];
  for (const item of items) {
    out.push(item);
    if (item.similar && open.has(item.id)) out.push(...item.similar);
  }
  return out;
}

/** An immutable, ordered set of selected photo ids. Every change returns a new Selection. */
export class Selection {
  private readonly set: ReadonlySet<number>;

  constructor(ids: Iterable<number> = []) {
    this.set = new Set(ids);
  }

  get ids(): number[] {
    return [...this.set];
  }

  get count(): number {
    return this.set.size;
  }

  has(id: number): boolean {
    return this.set.has(id);
  }

  toggle(id: number): Selection {
    const next = new Set(this.set);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    return new Selection(next);
  }

  selectAll(ids: Iterable<number>): Selection {
    return new Selection(ids);
  }

  /** Keeps only the selected ids that are still in `ids` (e.g. after the owner stopped sharing some). */
  keepOnly(ids: Iterable<number>): Selection {
    const still = new Set(ids);
    return new Selection([...this.set].filter((id) => still.has(id)));
  }

  clear(): Selection {
    return new Selection();
  }
}

export const needsZip = (count: number) => count > 5;

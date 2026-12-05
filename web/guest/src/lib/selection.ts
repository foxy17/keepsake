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

  clear(): Selection {
    return new Selection();
  }
}

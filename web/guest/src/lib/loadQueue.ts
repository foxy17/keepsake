/**
 * Caps how many requests run at once. The free quick tunnel refuses anything past about 200
 * in-flight requests across all guests, so one phone must not fire a whole page of thumbnails
 * at the same moment.
 */
export class LoadQueue {
  private active = 0;
  private waiting: (() => void)[] = [];

  constructor(readonly max: number) {}

  /**
   * Runs `start` as soon as a slot is free (maybe right away). Returns `release`: call it when
   * the request finishes, or to drop a request that has not started yet. Calling it again is a
   * no-op.
   */
  request(start: () => void): () => void {
    let state: 'waiting' | 'running' | 'done' = 'waiting';
    const run = () => {
      state = 'running';
      this.active++;
      start();
    };
    if (this.active < this.max) run();
    else this.waiting.push(run);
    return () => {
      if (state === 'waiting') {
        this.waiting = this.waiting.filter((w) => w !== run);
      } else if (state === 'running') {
        this.active--;
        this.pump();
      }
      state = 'done';
    };
  }

  get running(): number {
    return this.active;
  }

  get queued(): number {
    return this.waiting.length;
  }

  private pump() {
    while (this.active < this.max && this.waiting.length > 0) this.waiting.shift()!();
  }
}

/** Grid thumbnails loading at once, per page. */
export const THUMB_CONCURRENCY = 6;
export const thumbQueue = new LoadQueue(THUMB_CONCURRENCY);

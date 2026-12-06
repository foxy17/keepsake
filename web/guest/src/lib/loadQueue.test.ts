import { LoadQueue } from './loadQueue';

describe('LoadQueue', () => {
  it('runs at most max at once and starts the next when one finishes', () => {
    const q = new LoadQueue(2);
    const started: number[] = [];
    const releases = [0, 1, 2, 3].map((n) => q.request(() => started.push(n)));
    expect(started).toEqual([0, 1]);
    expect([q.running, q.queued]).toEqual([2, 2]);
    releases[0]();
    expect(started).toEqual([0, 1, 2]);
    releases[0](); // twice is a no-op
    expect(started).toEqual([0, 1, 2]);
    expect([q.running, q.queued]).toEqual([2, 1]);
  });

  it('drops a waiting request that is released before it starts', () => {
    const q = new LoadQueue(1);
    const started: string[] = [];
    const a = q.request(() => started.push('a'));
    const b = q.request(() => started.push('b'));
    q.request(() => started.push('c'));
    b();
    a();
    expect(started).toEqual(['a', 'c']);
    expect([q.running, q.queued]).toEqual([1, 0]);
  });
});

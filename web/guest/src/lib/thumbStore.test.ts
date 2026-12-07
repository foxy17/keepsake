import { ApiError, type ThumbBatchFetch, type ThumbBatchOptions, type ThumbSink } from '../api';
import type { ThumbCache } from './thumbCache';
import { createThumbStore, type ThumbStore } from './thumbStore';

interface Call {
  ids: number[];
  opts?: ThumbBatchOptions;
  /** Delivers these ids (all of the batch by default); `null` bytes mark them absent. */
  deliver(ids?: number[], absent?: boolean): void;
  resolve(): void;
  reject(e: unknown): void;
}

/** Records batch requests and lets the test deliver records, resolve or reject. */
function fakeFetch() {
  const calls: Call[] = [];
  const fetchBatch = vi.fn<ThumbBatchFetch>(
    (ids: number[], onThumb: ThumbSink, opts?: ThumbBatchOptions) =>
      new Promise<void>((resolve, reject) => {
        opts?.signal?.addEventListener('abort', () => reject(new DOMException('aborted', 'AbortError')));
        calls.push({
          ids,
          opts,
          deliver: (some = ids, absent = false) => {
            for (const id of some) onThumb(id, absent ? null : new Blob([`jpeg ${id}`], { type: 'image/jpeg' }));
          },
          resolve,
          reject,
        });
      }),
  );
  return { calls, fetchBatch };
}

/** A persistent cache backed by a `Map`. */
function fakeCache() {
  const map = new Map<string, Blob>();
  const cache: ThumbCache = {
    get: vi.fn(async (key: string) => map.get(key) ?? null),
    put: vi.fn((key: string, jpeg: Blob) => {
      map.set(key, jpeg);
    }),
    delete: vi.fn((keys: string[]) => {
      for (const key of keys) map.delete(key);
    }),
  };
  return { map, cache };
}

const key = (id: number) => `/e/asha/api/photos/${id}/thumb`;
const range = (from: number, to: number) => Array.from({ length: to - from + 1 }, (_, i) => from + i);

let urls = 0;
let stores: ThumbStore[] = [];

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'performance'] });
  vi.spyOn(Math, 'random').mockReturnValue(1);
  urls = 0;
  URL.createObjectURL = vi.fn(() => `blob:${++urls}`);
  URL.revokeObjectURL = vi.fn();
});
afterEach(() => {
  for (const s of stores) s.dispose();
  stores = [];
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  delete (URL as { createObjectURL?: unknown }).createObjectURL;
  delete (URL as { revokeObjectURL?: unknown }).revokeObjectURL;
});

function setup(opts: { cache?: ThumbCache | null; onFatal?: (e: unknown) => void } = {}) {
  const f = fakeFetch();
  const c = fakeCache();
  const store = createThumbStore({
    fetchBatch: f.fetchBatch,
    cache: Promise.resolve(opts.cache === undefined ? c.cache : opts.cache),
    key,
    onFatal: opts.onFatal,
  });
  stores.push(store);
  return { ...f, ...c, store };
}

const advance = (ms: number) => vi.advanceTimersByTimeAsync(ms);

describe('createThumbStore', () => {
  it('collects wants into one batch', async () => {
    const { store, calls } = setup();
    for (const id of range(1, 24)) store.want(id, () => {});
    await advance(19);
    expect(calls).toHaveLength(0);
    await advance(1);
    expect(calls).toHaveLength(1);
    expect(calls[0].ids).toEqual(range(1, 24));
    expect(calls[0].opts?.noStore).toBe(true);
  });

  it('splits at 50 and runs two at once', async () => {
    const { store, calls } = setup();
    for (const id of range(1, 120)) store.want(id, () => {});
    await advance(20);
    expect(calls.map((c) => c.ids)).toEqual([range(1, 50), range(51, 100)]);
    calls[1].deliver();
    calls[1].resolve();
    await advance(0);
    expect(calls).toHaveLength(3);
    expect(calls[2].ids).toEqual(range(101, 120));
  });

  it('delivers an object URL to every subscriber once and stores it', async () => {
    const { store, calls, cache } = setup();
    const a = vi.fn();
    const b = vi.fn();
    store.want(1, a);
    store.want(1, b);
    await advance(20);
    expect(calls[0].ids).toEqual([1]);
    expect(store.peek(1)).toBeNull();
    calls[0].deliver();
    expect(a).toHaveBeenCalledWith('blob:1');
    expect(b).toHaveBeenCalledWith('blob:1');
    expect(store.peek(1)).toBe('blob:1');
    expect(cache.put).toHaveBeenCalledWith(key(1), expect.any(Blob));
    calls[0].resolve();
    await advance(1000);
    expect(a).toHaveBeenCalledTimes(1);
  });

  it('serves memory and the persistent cache without a request', async () => {
    const { store, calls, fetchBatch, cache } = setup();
    store.want(1, () => {});
    await advance(20);
    calls[0].deliver();
    calls[0].resolve();
    await advance(0);

    const again = vi.fn();
    store.want(1, again);
    expect(again).toHaveBeenCalledWith('blob:1');

    const f2 = fakeFetch();
    const second = createThumbStore({ fetchBatch: f2.fetchBatch, cache: Promise.resolve(cache), key });
    stores.push(second);
    const cb = vi.fn();
    second.want(1, cb);
    await advance(100);
    expect(cb).toHaveBeenCalledWith('blob:2');
    expect(second.peek(1)).toBe('blob:2');
    expect(fetchBatch).toHaveBeenCalledTimes(1);
    expect(f2.fetchBatch).not.toHaveBeenCalled();
  });

  it('works without a persistent cache', async () => {
    const { store, calls } = setup({ cache: null });
    const cb = vi.fn();
    store.want(4, cb);
    await advance(20);
    expect(calls[0].opts).not.toHaveProperty('noStore');
    calls[0].deliver();
    expect(cb).toHaveBeenCalledWith('blob:1');
  });

  it('drops a want cancelled before its batch is sent', async () => {
    const { store, calls } = setup();
    const stop = store.want(1, () => {});
    store.want(2, () => {});
    await advance(0);
    stop();
    await advance(20);
    expect(calls.map((c) => c.ids)).toEqual([[2]]);
  });

  it('aborts a batch nobody wants any more', async () => {
    const { store, calls } = setup();
    const stop1 = store.want(1, () => {});
    await advance(20);
    store.want(2, () => {});
    await advance(20);
    store.want(3, () => {});
    await advance(20);
    expect(calls.map((c) => c.ids)).toEqual([[1], [2]]);

    stop1();
    expect(calls[0].opts?.signal?.aborted).toBe(true);
    await advance(0);
    expect(calls.map((c) => c.ids)).toEqual([[1], [2], [3]]);
  });

  it('keeps a batch going while one of its ids is still wanted', async () => {
    const { store, calls } = setup();
    const stop1 = store.want(1, () => {});
    store.want(2, () => {});
    await advance(20);
    stop1();
    expect(calls[0].opts?.signal?.aborted).toBe(false);
  });

  it('keeps what arrived before a dropped connection', async () => {
    const { store, calls } = setup();
    const got = vi.fn();
    for (const id of range(1, 5)) store.want(id, () => got(id));
    await advance(20);
    calls[0].deliver([1, 2, 3]);
    calls[0].reject(new ApiError(0, 'network', 'network error'));
    await advance(0);
    expect(got.mock.calls.map(([id]) => id)).toEqual([1, 2, 3]);
    await advance(1000);
    expect(calls).toHaveLength(2);
    expect(calls[1].ids).toEqual([4, 5]);
  });

  it('backs off with jitter and honours Retry-After', async () => {
    const { store, calls } = setup();
    store.want(1, () => {});
    await advance(20);

    // busy with Retry-After 3 s, random = 1: 3000 × 1.25.
    calls[0].reject(new ApiError(429, 'busy', 'Lots of guests', 3));
    await advance(3749);
    expect(calls).toHaveLength(1);
    await advance(1);
    expect(calls).toHaveLength(2);

    // The busy answer counted as failure 1, so the tunnel's 429s are failures 2 and 3.
    calls[1].reject(new ApiError(429, 'http_429', ''));
    await advance(1999);
    expect(calls).toHaveLength(2);
    await advance(1);
    expect(calls).toHaveLength(3);
    calls[2].reject(new ApiError(429, 'http_429', ''));
    await advance(3999);
    expect(calls).toHaveLength(3);
    await advance(1);
    expect(calls).toHaveLength(4);

    // A success resets the count.
    calls[3].deliver();
    calls[3].resolve();
    store.want(2, () => {});
    await advance(20);
    calls[4].reject(new ApiError(429, 'http_429', ''));
    await advance(999);
    expect(calls).toHaveLength(5);
    await advance(1);
    expect(calls).toHaveLength(6);
    calls[5].reject(new ApiError(429, 'http_429', ''));
    await advance(1999);
    expect(calls).toHaveLength(6);
    await advance(1);
    expect(calls).toHaveLength(7);
  });

  it('halves the waits when random is 0', async () => {
    vi.mocked(Math.random).mockReturnValue(0);
    const { store, calls } = setup();
    store.want(1, () => {});
    await advance(20);
    calls[0].reject(new ApiError(429, 'http_429', ''));
    await advance(499);
    expect(calls).toHaveLength(1);
    await advance(1);
    expect(calls).toHaveLength(2);
    calls[1].reject(new ApiError(502, 'http_502', ''));
    await advance(999);
    expect(calls).toHaveLength(2);
    await advance(1);
    expect(calls).toHaveLength(3);
  });

  it('caps a Retry-After at 30 s', async () => {
    vi.mocked(Math.random).mockReturnValue(0);
    const { store, calls } = setup();
    store.want(1, () => {});
    await advance(20);
    calls[0].reject(new ApiError(429, 'busy', '', 600));
    await advance(29_999);
    expect(calls).toHaveLength(1);
    await advance(1);
    expect(calls).toHaveLength(2);
  });

  it('never waits more than 20 s and never gives up', async () => {
    const { store, calls } = setup();
    store.want(1, () => {});
    await advance(20);
    for (let n = 0; n < 9; n++) {
      calls[n].reject(new ApiError(0, 'network', ''));
      await advance(20_000);
      expect(calls).toHaveLength(n + 2);
    }
    calls[9].reject(new ApiError(0, 'network', ''));
    await advance(19_999);
    expect(calls).toHaveLength(10);
    await advance(1);
    expect(calls).toHaveLength(11);
    expect(calls[10].ids).toEqual([1]);
  });

  it('counts one failure of two batches at once only once', async () => {
    const { store, calls } = setup();
    store.want(1, () => {});
    await advance(20);
    store.want(2, () => {});
    await advance(20);
    expect(calls).toHaveLength(2);
    calls[0].reject(new ApiError(0, 'network', ''));
    calls[1].reject(new ApiError(0, 'network', ''));
    await advance(999);
    expect(calls).toHaveLength(2);
    await advance(1);
    expect(calls).toHaveLength(3);
    expect([...calls[2].ids].sort()).toEqual([1, 2]);
    // Failure 2, not 3: the wait doubles once.
    calls[2].reject(new ApiError(0, 'network', ''));
    await advance(1999);
    expect(calls).toHaveLength(3);
    await advance(1);
    expect(calls).toHaveLength(4);
  });

  it('never cuts a Retry-After short when another batch fails', async () => {
    const { store, calls } = setup();
    store.want(1, () => {});
    await advance(20);
    store.want(2, () => {});
    await advance(20);
    calls[0].reject(new ApiError(429, 'busy', '', 3));
    calls[1].reject(new ApiError(0, 'network', ''));
    await advance(3749);
    expect(calls).toHaveLength(2);
    await advance(1);
    expect(calls).toHaveLength(3);
  });

  it('lets a later, longer Retry-After extend a running backoff', async () => {
    const { store, calls } = setup();
    store.want(1, () => {});
    await advance(20);
    store.want(2, () => {});
    await advance(20);
    calls[0].reject(new ApiError(0, 'network', ''));
    await advance(500);
    calls[1].reject(new ApiError(429, 'busy', '', 3));
    await advance(3749);
    expect(calls).toHaveLength(2);
    await advance(1);
    expect(calls).toHaveLength(3);
  });

  it('starts no other batch while backing off', async () => {
    const { store, calls } = setup();
    store.want(1, () => {});
    await advance(20);
    calls[0].reject(new ApiError(0, 'network', ''));
    await advance(0);
    store.want(2, () => {});
    await advance(999);
    expect(calls).toHaveLength(1);
    await advance(1);
    expect(calls.map((c) => c.ids)).toEqual([[1], [1, 2]]);
  });

  it('retries an absent thumbnail a few times', async () => {
    const { store, calls } = setup();
    store.want(1, () => {});
    await advance(20);
    for (const wait of [1000, 3000, 8000]) {
      const n = calls.length;
      calls[n - 1].deliver([1], true);
      calls[n - 1].resolve();
      await advance(wait + 19);
      expect(calls).toHaveLength(n);
      await advance(1);
      expect(calls).toHaveLength(n + 1);
      expect(calls[n].ids).toEqual([1]);
    }
    calls[3].deliver([1], true);
    calls[3].resolve();
    await advance(60_000);
    expect(calls).toHaveLength(4);
  });

  it('tells a tile when it gave up on a thumbnail', async () => {
    const { store, calls } = setup();
    const cb = vi.fn();
    const onGiveUp = vi.fn();
    store.want(1, cb, onGiveUp);
    await advance(20);
    for (let n = 0; n < 3; n++) {
      calls[n].deliver([1], true);
      calls[n].resolve();
      await advance(10_000);
      expect(onGiveUp).not.toHaveBeenCalled();
    }
    calls[3].deliver([1], true);
    calls[3].resolve();
    expect(onGiveUp).toHaveBeenCalledTimes(1);
    expect(cb).not.toHaveBeenCalled();

    // Asking again gets the same answer at once, with no request.
    const again = vi.fn();
    store.want(1, () => {}, again);
    expect(again).toHaveBeenCalledTimes(1);
    await advance(60_000);
    expect(calls).toHaveLength(4);

    // Evicting forgets that, so the next want asks the server again.
    store.evict([1]);
    store.want(1, () => {});
    await advance(20);
    expect(calls).toHaveLength(5);
  });

  it('subscribes a tile that asks during the last retry', async () => {
    const { store, calls } = setup();
    store.want(1, () => {});
    await advance(20);
    for (const wait of [1000, 3000]) {
      calls.at(-1)!.deliver([1], true);
      calls.at(-1)!.resolve();
      await advance(wait + 20);
    }
    calls[2].deliver([1], true);
    calls[2].resolve();
    await advance(8000);
    // The last retry has fired and is queued, not yet sent.
    expect(calls).toHaveLength(3);
    const queuedCb = vi.fn();
    const queuedGiveUp = vi.fn();
    store.want(1, queuedCb, queuedGiveUp);
    await advance(20);
    expect(calls).toHaveLength(4);

    // And while it is in flight.
    const flightCb = vi.fn();
    const flightGiveUp = vi.fn();
    store.want(1, flightCb, flightGiveUp);
    expect(queuedGiveUp).not.toHaveBeenCalled();
    expect(flightGiveUp).not.toHaveBeenCalled();

    calls[3].deliver([1]);
    expect(queuedCb).toHaveBeenCalledWith('blob:1');
    expect(flightCb).toHaveBeenCalledWith('blob:1');
  });

  it('keeps going when a subscriber throws', async () => {
    const reportError = vi.fn();
    vi.stubGlobal('reportError', reportError);
    const onFatal = vi.fn();
    const { store, calls, cache } = setup({ onFatal });
    const boom = new Error('tile broke');
    const ok1 = vi.fn();
    const ok2 = vi.fn();
    store.want(1, () => {
      throw boom;
    });
    store.want(1, ok1);
    store.want(2, ok2);
    await advance(20);
    calls[0].deliver();
    calls[0].resolve();
    await advance(10_000);
    expect(ok1).toHaveBeenCalledWith('blob:1');
    expect(ok2).toHaveBeenCalledWith('blob:2');
    expect(reportError).toHaveBeenCalledWith(boom);
    expect(cache.put).toHaveBeenCalledTimes(2);
    expect(onFatal).not.toHaveBeenCalled();
    expect(calls).toHaveLength(1);
  });

  it('drops a thumbnail evicted while its batch is in flight', async () => {
    const { store, calls, map } = setup();
    const cb = vi.fn();
    store.want(1, cb);
    await advance(20);
    store.evict([1]);
    calls[0].deliver();
    calls[0].resolve();
    await advance(0);
    expect(store.peek(1)).toBeNull();
    expect(map.size).toBe(0);
    expect(cb).not.toHaveBeenCalled();

    // Its subscriber still wants it, so it is asked for again.
    await advance(20);
    expect(calls.map((c) => c.ids)).toEqual([[1], [1]]);
    calls[1].deliver();
    expect(cb).toHaveBeenCalledTimes(1);
    expect(store.peek(1)).not.toBeNull();
    expect(map.has(key(1))).toBe(true);
  });

  it('drops a thumbnail evicted while it is read from the persistent cache', async () => {
    const { store, calls, map } = setup();
    map.set(key(1), new Blob(['old']));
    const cb = vi.fn();
    store.want(1, cb);
    store.evict([1]);
    await advance(20);
    expect(URL.createObjectURL).not.toHaveBeenCalled();
    expect(cb).not.toHaveBeenCalled();
    expect(calls.map((c) => c.ids)).toEqual([[1]]);
  });

  it('does not retry an absent thumbnail nobody wants', async () => {
    const { store, calls } = setup();
    const stop = store.want(1, () => {});
    store.want(2, () => {});
    await advance(20);
    calls[0].deliver([1], true);
    stop();
    calls[0].deliver([2]);
    calls[0].resolve();
    await advance(10_000);
    expect(calls).toHaveLength(1);
  });

  it('reports a 401 as fatal and stops', async () => {
    const onFatal = vi.fn();
    const { store, calls } = setup({ onFatal });
    store.want(1, () => {});
    await advance(20);
    const e = new ApiError(401, 'unauthorized', '');
    calls[0].reject(e);
    await advance(60_000);
    expect(onFatal).toHaveBeenCalledTimes(1);
    expect(onFatal).toHaveBeenCalledWith(e);
    expect(calls).toHaveLength(1);

    // The next want starts again.
    store.want(2, () => {});
    await advance(20);
    expect(calls.map((c) => c.ids)).toEqual([[1], [1, 2]]);
  });

  it('reports a 403 as fatal too', async () => {
    const onFatal = vi.fn();
    const { store, calls } = setup({ onFatal });
    store.want(1, () => {});
    await advance(20);
    calls[0].reject(new ApiError(403, 'forbidden', ''));
    await advance(60_000);
    expect(onFatal).toHaveBeenCalledTimes(1);
    expect(calls).toHaveLength(1);
  });

  it.each([
    ['a body that is not a batch', new ApiError(200, 'bad_batch', 'not a thumbnail batch')],
    ['a JSON 500', new ApiError(500, 'internal', 'Something went wrong')],
    ['another 4xx', new ApiError(404, 'not_found', '')],
    ['an unexpected exception', new TypeError('boom')],
  ])('backs off and recovers after %s', async (_what, e) => {
    const onFatal = vi.fn();
    const { store, calls } = setup({ onFatal });
    const got: string[] = [];
    store.want(1, (url) => got.push(url));
    await advance(20);
    calls[0].reject(e);
    // First failure, random = 1: 1000 ms.
    await advance(999);
    expect(calls).toHaveLength(1);
    await advance(1);
    expect(calls).toHaveLength(2);
    expect(calls[1].ids).toEqual([1]);
    calls[1].deliver();
    calls[1].resolve();
    await advance(0);
    expect(got).toEqual(['blob:1']);
    expect(onFatal).not.toHaveBeenCalled();
  });

  it('evict and clear', async () => {
    const caches = { keys: vi.fn(async () => ['keepsake-thumbs-v1:asha:0']), delete: vi.fn(async () => true) };
    vi.stubGlobal('caches', caches);
    const { store, calls, map, cache } = setup();
    for (const id of [1, 2, 3]) store.want(id, () => {});
    await advance(20);
    calls[0].deliver();
    calls[0].resolve();
    await advance(0);
    expect(map.size).toBe(3);

    store.evict([1]);
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:1');
    expect(store.peek(1)).toBeNull();
    await advance(0);
    expect(cache.delete).toHaveBeenCalledWith([key(1)]);
    expect(map.has(key(1))).toBe(false);
    store.want(1, () => {});
    await advance(20);
    expect(calls[1].ids).toEqual([1]);

    store.want(9, () => {});
    await advance(20);
    const inFlight = calls[2];
    expect(inFlight.ids).toEqual([9]);
    store.clear();
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:2');
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:3');
    expect(store.peek(2)).toBeNull();
    expect(inFlight.opts?.signal?.aborted).toBe(true);
    await advance(0);
    expect(map.size).toBe(0);
    expect(caches.delete).toHaveBeenCalledWith('keepsake-thumbs-v1:asha:0');

    calls[1].deliver();
    expect(store.peek(1)).toBeNull();
    store.want(2, () => {});
    await advance(20);
    expect(calls.at(-1)!.ids).toEqual([2]);
  });

  it('dispose revokes URLs and keeps the persistent cache', async () => {
    const { store, calls, map } = setup();
    store.want(1, () => {});
    await advance(20);
    calls[0].deliver();
    store.dispose();
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:1');
    expect(map.size).toBe(1);
  });
});

import { clearThumbCache, openThumbCache } from './thumbCache';

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

/** A stand-in for `globalThis.caches`, one `Map` of responses per cache name. */
function fakeCaches() {
  const named = new Map<string, Map<string, Response>>();
  const handles = new Map<string, { match: ReturnType<typeof vi.fn>; put: ReturnType<typeof vi.fn>; delete: ReturnType<typeof vi.fn> }>();
  const storage = {
    open: vi.fn(async (name: string) => {
      let entries = named.get(name);
      if (!entries) {
        entries = new Map();
        named.set(name, entries);
      }
      const store = entries;
      const handle = {
        match: vi.fn(async (key: string) => store.get(key)?.clone()),
        put: vi.fn(async (key: string, res: Response) => {
          store.set(key, res);
        }),
        delete: vi.fn(async (key: string) => store.delete(key)),
      };
      handles.set(name, handle);
      return handle;
    }),
    keys: vi.fn(async () => [...named.keys()]),
    delete: vi.fn(async (name: string) => named.delete(name)),
  };
  vi.stubGlobal('caches', storage);
  return { named, handles, storage };
}

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
/**
 * A blob as the browser's own `Response` accepts it. jsdom's `Blob` has no `stream()`, so
 * Node's `Response` (what the tests run with) refuses it; real browsers have no such split.
 */
const jpeg = (...bytes: number[]) => new Response(new Uint8Array(bytes)).blob();

describe('openThumbCache', () => {
  it('is null without the Cache API', async () => {
    vi.stubGlobal('caches', undefined);
    expect(await openThumbCache('asha', 0)).toBeNull();
  });

  it('is null when the browser refuses to open the cache', async () => {
    const { storage } = fakeCaches();
    storage.open.mockRejectedValueOnce(new DOMException('denied', 'SecurityError'));
    expect(await openThumbCache('asha', 0)).toBeNull();
  });

  it('round-trips a thumbnail', async () => {
    fakeCaches();
    const cache = (await openThumbCache('asha', 0))!;
    expect(await cache.get('/e/asha/api/photos/1/thumb')).toBeNull();
    cache.put('/e/asha/api/photos/1/thumb', await jpeg(1, 2, 3));
    await tick();
    const blob = await cache.get('/e/asha/api/photos/1/thumb');
    expect([...new Uint8Array(await blob!.arrayBuffer())]).toEqual([1, 2, 3]);
  });

  it('swallows a failed put and attempts no more', async () => {
    const { handles } = fakeCaches();
    const cache = (await openThumbCache('asha', 0))!;
    const put = handles.get('keepsake-thumbs-v1:asha:0')!.put;
    put.mockRejectedValue(new DOMException('full', 'QuotaExceededError'));
    cache.put('a', await jpeg(1));
    await tick();
    cache.put('b', await jpeg(2));
    await tick();
    expect(put).toHaveBeenCalledTimes(1);
  });

  it('reads a broken entry as missing', async () => {
    const { handles } = fakeCaches();
    const cache = (await openThumbCache('asha', 0))!;
    handles.get('keepsake-thumbs-v1:asha:0')!.match.mockRejectedValue(new Error('broken'));
    expect(await cache.get('a')).toBeNull();
  });

  it('deletes entries', async () => {
    const { named } = fakeCaches();
    const cache = (await openThumbCache('asha', 0))!;
    cache.put('a', await jpeg(1));
    cache.put('b', await jpeg(2));
    await tick();
    cache.delete(['a']);
    await tick();
    expect([...named.get('keepsake-thumbs-v1:asha:0')!.keys()]).toEqual(['b']);
  });

  it('a new revision opens a new cache and deletes the old one', async () => {
    const { named } = fakeCaches();
    await openThumbCache('ravi', 0);
    await openThumbCache('asha', 0);
    await openThumbCache('asha', 1);
    expect([...named.keys()].sort()).toEqual(['keepsake-thumbs-v1:asha:1', 'keepsake-thumbs-v1:ravi:0']);
  });
});

describe('clearThumbCache', () => {
  it('removes every thumbnail cache and nothing else', async () => {
    const { named } = fakeCaches();
    await openThumbCache('asha', 1);
    await openThumbCache('ravi', 0);
    named.set('something-else', new Map());
    await clearThumbCache();
    expect([...named.keys()]).toEqual(['something-else']);
  });

  it('never rejects', async () => {
    vi.stubGlobal('caches', undefined);
    await expect(clearThumbCache()).resolves.toBeUndefined();
    const { storage } = fakeCaches();
    storage.keys.mockRejectedValue(new Error('gone'));
    await expect(clearThumbCache()).resolves.toBeUndefined();
  });
});

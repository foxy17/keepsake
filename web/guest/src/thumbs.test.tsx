import type { EventPublic, PhotoPage } from '@photofinder/shared';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/preact';
import { App, HEARTBEAT_MS, HOST_SIGNED_OUT } from './app';
import { ApiError, type GuestApi, type ThumbBatchFetch, type ThumbBatchOptions, type ThumbSink } from './api';
import { THUMB_CACHE_PREFIX } from './lib/thumbCache';
import { mockGuestApi } from './mock';

const SLUG = 'asha-rohan';

const baseEvent: EventPublic = {
  slug: SLUG,
  name: 'Asha & Rohan',
  has_cover: false,
  status: 'open',
  entry_fields: { phone: 'hidden', email: 'hidden' },
  theme: 'ledger',
  allow_all_photos: true,
  download_mode: 'originals',
  session: null,
};

const signedIn = { session: { name: 'Mia', has_selfie: true } };

function page(ids: number[], total = ids.length, next: number | null = null): PhotoPage {
  return { items: ids.map((id) => ({ id, width: 600, height: 400, score: 0.5 })), total, next_offset: next };
}

function range(from: number, n: number): number[] {
  return Array.from({ length: n }, (_, i) => from + i);
}

/** The persistent-cache key of a photo: its single-thumbnail URL. */
const thumbUrl = (id: number) => `/e/${SLUG}/api/photos/${id}/thumb`;
const cacheName = (rev: number) => `${THUMB_CACHE_PREFIX}:${SLUG}:${rev}`;

let observers: FakeIO[] = [];
class FakeIO {
  constructor(public cb: IntersectionObserverCallback) {
    observers.push(this);
  }
  observe() {}
  unobserve() {}
  disconnect() {}
  fire() {
    this.cb([{ isIntersecting: true } as IntersectionObserverEntry], this as unknown as IntersectionObserver);
  }
}

/** Brings every tile near the screen, once each has started observing. */
async function scrollIntoView() {
  const tiles = (await screen.findAllByTestId('photo-tile')).length;
  await waitFor(() => expect(observers.length).toBeGreaterThanOrEqual(tiles));
  act(() => {
    for (const io of observers) io.fire();
  });
}

/**
 * A stand-in for `globalThis.caches`, one `Map` of responses per cache name. Shared by the
 * renders of one test, like the browser's own storage across reloads.
 */
function fakeCaches() {
  const named = new Map<string, Map<string, Response>>();
  vi.stubGlobal('caches', {
    open: async (name: string) => {
      let entries = named.get(name);
      if (!entries) {
        entries = new Map();
        named.set(name, entries);
      }
      const store = entries;
      return {
        match: async (key: string) => store.get(key)?.clone(),
        put: async (key: string, res: Response) => {
          store.set(key, res);
        },
        delete: async (key: string) => store.delete(key),
      };
    },
    keys: async () => [...named.keys()],
    delete: async (name: string) => named.delete(name),
  });
  return named;
}

/** Every key stored in any thumbnail cache. */
function storedKeys(named: Map<string, Map<string, Response>>): string[] {
  return [...named.values()].flatMap((entries) => [...entries.keys()]);
}

/**
 * A JPEG as the browser's own `Response` accepts it. jsdom's `Blob` has no `stream()`, so Node's
 * `Response` (what the tests run with) refuses it; real browsers have no such split.
 */
let jpeg: Blob;

/** A batch fetch that records its calls and answers every id at once, unless told to fail. */
function fakeThumbs(fail?: unknown) {
  const calls: number[][] = [];
  const thumbs = vi.fn<ThumbBatchFetch>(async (ids: number[], onThumb: ThumbSink, _opts?: ThumbBatchOptions) => {
    calls.push(ids);
    if (fail) throw fail;
    for (const id of ids) onThumb(id, jpeg);
  });
  return { calls, thumbs };
}

function api(overrides: Partial<GuestApi> & { event?: GuestApi['event'] }): GuestApi {
  return mockGuestApi({ thumbUrl, event: async () => ({ ...baseEvent, ...signedIn }), ...overrides });
}

const tileImgs = () => Array.from(document.querySelectorAll<HTMLImageElement>('[data-testid="photo-tile"] img'));

let urls = 0;
beforeEach(async () => {
  observers = [];
  urls = 0;
  vi.stubGlobal('IntersectionObserver', FakeIO);
  URL.createObjectURL = vi.fn(() => `blob:thumb-${++urls}`);
  URL.revokeObjectURL = vi.fn();
  localStorage.clear();
  jpeg = await new Response(new Uint8Array([0xff, 0xd8, 0xff, 0xd9])).blob();
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  delete (URL as { createObjectURL?: unknown }).createObjectURL;
  delete (URL as { revokeObjectURL?: unknown }).revokeObjectURL;
});

describe('guest gallery thumbnails', () => {
  it('loads the first screen in one batch', async () => {
    fakeCaches();
    const { calls, thumbs } = fakeThumbs();
    render(<App api={api({ thumbs, photos: async () => page(range(1, 24)) })} />);
    expect(await screen.findAllByTestId('photo-tile')).toHaveLength(24);
    await scrollIntoView();

    await waitFor(() => expect(tileImgs().every((img) => img.getAttribute('src')?.startsWith('blob:'))).toBe(true));
    expect(calls).toEqual([range(1, 24)]);
  });

  it('a reload asks for nothing it already holds', async () => {
    const named = fakeCaches();
    const { calls, thumbs } = fakeThumbs();
    const first = render(<App api={api({ thumbs, photos: async () => page(range(1, 24)) })} />);
    await screen.findAllByTestId('photo-tile');
    await scrollIntoView();
    await waitFor(() => expect(named.get(cacheName(0))?.size).toBe(24));
    first.unmount();
    expect(calls).toHaveLength(1);

    observers = [];
    render(<App api={api({ thumbs, photos: async () => page(range(1, 24)) })} />);
    await screen.findAllByTestId('photo-tile');
    await scrollIntoView();
    await waitFor(() => expect(tileImgs().every((img) => img.getAttribute('src')?.startsWith('blob:'))).toBe(true));
    expect(calls).toHaveLength(1);
  });

  it('a rebuild makes the page fetch again', async () => {
    const named = fakeCaches();
    named.set(cacheName(0), new Map(range(1, 3).map((id) => [thumbUrl(id), new Response(jpeg)])));
    const { calls, thumbs } = fakeThumbs();
    render(
      <App
        api={api({ thumbs, event: async () => ({ ...baseEvent, ...signedIn, derivative_rev: 1 }), photos: async () => page(range(1, 3)) })}
      />,
    );
    await screen.findAllByTestId('photo-tile');
    await scrollIntoView();

    await waitFor(() => expect(calls).toEqual([range(1, 3)]));
    expect(named.has(cacheName(0))).toBe(false);
    expect(named.has(cacheName(1))).toBe(true);
  });

  it('drops the stored thumbnail of a withdrawn photo', async () => {
    const named = fakeCaches();
    const { thumbs } = fakeThumbs();
    let beats = 0;
    const heartbeat = vi.fn(async () => (++beats === 1 ? 1 : 2));
    // Fake only the timers, so promises and Preact's render queue still flush on their own.
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval'] });
    const advance = (ms: number) =>
      act(async () => {
        await vi.advanceTimersByTimeAsync(ms);
      });
    render(
      <App
        api={api({
          thumbs,
          heartbeat,
          photos: async () => page([1, 2, 3, 4, 5]),
          photoIds: async () => ({ ids: [1, 2, 4, 5] }),
        })}
      />,
    );
    await advance(0);
    await advance(0);
    expect(screen.getAllByTestId('photo-tile')).toHaveLength(5);
    act(() => {
      for (const io of observers) io.fire();
    });
    await advance(100);
    expect(named.get(cacheName(0))?.has(thumbUrl(3))).toBe(true);

    await advance(HEARTBEAT_MS);
    await advance(0);
    expect(document.querySelector('[data-photo-id="3"]')).toBeNull();
    expect(named.get(cacheName(0))?.has(thumbUrl(3))).toBe(false);
    expect(named.get(cacheName(0))?.has(thumbUrl(4))).toBe(true);
  });

  it('a 401 from a batch signs the guest out and clears the cache', async () => {
    const named = fakeCaches();
    named.set(cacheName(0), new Map([[thumbUrl(99), new Response(jpeg)]]));
    named.set(`${THUMB_CACHE_PREFIX}:other-event:0`, new Map([[thumbUrl(98), new Response(jpeg)]]));
    const { thumbs } = fakeThumbs(new ApiError(401, 'signed_out', ''));
    render(<App api={api({ thumbs, photos: async () => page(range(1, 4)) })} />);
    await screen.findAllByTestId('photo-tile');
    await scrollIntoView();

    expect((await screen.findByTestId('signed-out')).textContent).toBe(HOST_SIGNED_OUT);
    expect(screen.queryByTestId('photo-tile')).toBeNull();
    await waitFor(() => expect(storedKeys(named)).toEqual([]));
    expect(named.has(`${THUMB_CACHE_PREFIX}:other-event:0`)).toBe(false);
  });

  it('a batch that is not a batch does not sign the guest out', async () => {
    fakeCaches();
    const { calls, thumbs } = fakeThumbs(new ApiError(200, 'bad_batch', 'not a thumbnail batch'));
    render(<App api={api({ thumbs, photos: async () => page(range(1, 4)) })} />);
    await screen.findAllByTestId('photo-tile');
    await scrollIntoView();

    await waitFor(() => expect(calls).toHaveLength(1));
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    expect(screen.getAllByTestId('photo-tile')).toHaveLength(4);
    expect(screen.queryByTestId('signed-out')).toBeNull();
  });

  it('entering clears thumbnails kept from an earlier guest', async () => {
    const named = fakeCaches();
    named.set(cacheName(0), new Map(range(1, 3).map((id) => [thumbUrl(id), new Response(jpeg)])));
    const { calls, thumbs } = fakeThumbs();
    const enter = vi.fn(async () => ({ name: 'Mia', has_selfie: true }));
    render(<App api={api({ thumbs, enter, event: async () => baseEvent, photos: async () => page(range(1, 3)) })} />);
    fireEvent.input(await screen.findByTestId('enter-name'), { target: { value: 'Mia' } });
    fireEvent.input(screen.getByTestId('enter-password'), { target: { value: 'rose' } });
    fireEvent.click(screen.getByTestId('enter-submit'));
    await screen.findAllByTestId('photo-tile');
    await scrollIntoView();

    // Nothing the earlier guest left behind is shown: the page asks for every tile.
    await waitFor(() => expect(calls).toEqual([range(1, 3)]));
    await waitFor(() => expect(tileImgs().every((img) => img.getAttribute('src')?.startsWith('blob:'))).toBe(true));
  });

  it("the viewer placeholder reuses the tile's thumbnail", async () => {
    fakeCaches();
    const { calls, thumbs } = fakeThumbs();
    render(<App api={api({ thumbs, photos: async () => page(range(1, 4)) })} />);
    await screen.findAllByTestId('photo-tile');
    await scrollIntoView();
    await waitFor(() => expect(tileImgs().every((img) => img.getAttribute('src')?.startsWith('blob:'))).toBe(true));
    const tileSrc = tileImgs()[1].getAttribute('src');

    fireEvent.click(screen.getAllByTestId('photo-tile')[1]);
    const placeholder = (await screen.findByTestId('viewer')).querySelector('.viewer-thumb');
    expect(placeholder?.getAttribute('src')).toBe(tileSrc);
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 50));
    });
    expect(calls).toHaveLength(1);
  });

  it('tiles fall back to single requests without a batch API', async () => {
    fakeCaches();
    const plain = mockGuestApi({ event: async () => ({ ...baseEvent, ...signedIn }), photos: async () => page(range(1, 3)) });
    expect(plain.thumbs).toBeUndefined();
    render(<App api={plain} />);
    await screen.findAllByTestId('photo-tile');
    await scrollIntoView();

    await waitFor(() => expect(tileImgs().map((img) => img.getAttribute('src'))).toEqual(range(1, 3).map(plain.thumbUrl)));
  });
});

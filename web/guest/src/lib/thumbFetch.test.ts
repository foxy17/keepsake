import { ApiError } from '../api';
import { BATCH_STALL_MS, httpThumbBatch } from './thumbFetch';

/** A batch body: `KST1`, count (u16 BE), then id (u64 BE), length (u32 BE) and bytes per record. */
function batchBody(records: [number, number[] | null][]): Uint8Array {
  const size = 6 + records.reduce((n, [, bytes]) => n + 12 + (bytes?.length ?? 0), 0);
  const out = new Uint8Array(size);
  const view = new DataView(out.buffer);
  out.set([75, 83, 84, 49]);
  view.setUint16(4, records.length);
  let at = 6;
  for (const [id, bytes] of records) {
    view.setUint32(at, Math.floor(id / 2 ** 32));
    view.setUint32(at + 4, id % 2 ** 32);
    view.setUint32(at + 8, bytes?.length ?? 0);
    at += 12;
    if (bytes) {
      out.set(bytes, at);
      at += bytes.length;
    }
  }
  return out;
}

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function stubFetch(res: () => Response | Promise<Response>) {
  const fetch = vi.fn(async (_url: string, _init?: RequestInit) => res());
  vi.stubGlobal('fetch', fetch);
  return fetch;
}

const ok = (body: Uint8Array) => () => new Response(body as BodyInit, { status: 200 });

async function bytes(blob: Blob): Promise<number[]> {
  return [...new Uint8Array(await blob.arrayBuffer())];
}

describe('httpThumbBatch', () => {
  it('asks for the ids, adding the revision only when it is above 0', async () => {
    const fetch = stubFetch(ok(batchBody([])));
    let rev = 0;
    const batch = httpThumbBatch('/e/asha/api', () => rev);
    await batch([1, 2], () => {});
    expect(fetch.mock.calls[0][0]).toBe('/e/asha/api/thumbs?ids=1,2');
    rev = 3;
    await batch([1, 2], () => {});
    expect(fetch.mock.calls[1][0]).toBe('/e/asha/api/thumbs?ids=1,2&v=3');
  });

  it("keeps the browser's HTTP cache out only with noStore", async () => {
    const fetch = stubFetch(ok(batchBody([])));
    const batch = httpThumbBatch('/b', () => 0);
    const ctrl = new AbortController();
    await batch([1], () => {}, { noStore: true, signal: ctrl.signal });
    await batch([1], () => {});
    expect(fetch.mock.calls[0][1]).toMatchObject({ credentials: 'same-origin', cache: 'no-store' });
    expect(fetch.mock.calls[1][1]).toMatchObject({ credentials: 'same-origin', cache: 'default' });
  });

  it("passes the caller's abort on to the request", async () => {
    const fetch = stubFetch(() => new Promise<Response>(() => {}));
    const ctrl = new AbortController();
    void httpThumbBatch('/b', () => 0)([1], () => {}, { signal: ctrl.signal }).catch(() => {});
    const seen = fetch.mock.calls[0][1]?.signal;
    expect(seen?.aborted).toBe(false);
    ctrl.abort();
    expect(seen?.aborted).toBe(true);
  });

  describe('a stalled batch', () => {
    beforeEach(() => {
      vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    });
    afterEach(() => {
      vi.useRealTimers();
    });

    it('is dropped as network when no answer comes for 30 s', async () => {
      const fetch = stubFetch(() => new Promise<Response>(() => {}));
      let result: unknown = 'pending';
      void httpThumbBatch('/b', () => 0)([1], () => {}).catch((e: unknown) => (result = e));
      await vi.advanceTimersByTimeAsync(BATCH_STALL_MS - 1);
      expect(result).toBe('pending');
      await vi.advanceTimersByTimeAsync(1);
      expect(result).toBeInstanceOf(ApiError);
      expect(result).toMatchObject({ status: 0, code: 'network' });
      expect(fetch.mock.calls[0][1]?.signal?.aborted).toBe(true);
    });

    it('is dropped as network after 30 s without bytes, keeping what arrived', async () => {
      const body = batchBody([
        [1, [1]],
        [2, [2]],
      ]);
      let stream!: ReadableStreamDefaultController<Uint8Array>;
      const cancel = vi.fn();
      stubFetch(
        () =>
          new Response(
            new ReadableStream<Uint8Array>({
              start(c) {
                stream = c;
              },
              cancel,
            }),
            { status: 200 },
          ),
      );
      const got: number[] = [];
      let result: unknown = 'pending';
      void httpThumbBatch('/b', () => 0)([1, 2], (id) => got.push(id)).catch((e: unknown) => (result = e));
      // Bytes keep the batch alive: 20 s, then the first record, then almost 30 s more.
      await vi.advanceTimersByTimeAsync(20_000);
      stream.enqueue(body.slice(0, 19));
      await vi.advanceTimersByTimeAsync(BATCH_STALL_MS - 1);
      expect(got).toEqual([1]);
      expect(result).toBe('pending');
      await vi.advanceTimersByTimeAsync(1);
      expect(result).toMatchObject({ status: 0, code: 'network' });
      expect(cancel).toHaveBeenCalled();
    });

    it('leaves no timer behind once the batch is done', async () => {
      stubFetch(ok(batchBody([[1, [1]]])));
      await httpThumbBatch('/b', () => 0)([1], () => {});
      expect(vi.getTimerCount()).toBe(0);
    });
  });

  it('delivers each record as a JPEG blob, streamed across chunks', async () => {
    const body = batchBody([
      [1, [10, 11, 12]],
      [2, null],
      [3, [13]],
    ]);
    stubFetch(
      () =>
        new Response(
          new ReadableStream<Uint8Array>({
            start(c) {
              c.enqueue(body.slice(0, 9));
              c.enqueue(body.slice(9, 23));
              c.enqueue(body.slice(23));
              c.close();
            },
          }),
          { status: 200 },
        ),
    );
    const got: [number, Blob | null][] = [];
    await httpThumbBatch('/b', () => 0)([1, 2, 3], (id, jpeg) => got.push([id, jpeg]));
    expect(got.map(([id, jpeg]) => [id, jpeg === null])).toEqual([
      [1, false],
      [2, true],
      [3, false],
    ]);
    expect(got[0][1]!.type).toBe('image/jpeg');
    expect(await bytes(got[0][1]!)).toEqual([10, 11, 12]);
    expect(await bytes(got[2][1]!)).toEqual([13]);
  });

  it('reads the whole body when the response has no stream', async () => {
    const body = batchBody([[5, [1, 2]]]);
    stubFetch(
      () =>
        ({
          ok: true,
          status: 200,
          body: null,
          arrayBuffer: async () => body.buffer.slice(0),
        }) as unknown as Response,
    );
    const got: number[] = [];
    await httpThumbBatch('/b', () => 0)([5], (id) => got.push(id));
    expect(got).toEqual([5]);
  });

  it("maps the tunnel's 429 page to http_429 and the gallery's busy answer to busy", async () => {
    stubFetch(() => new Response('<html>slow down</html>', { status: 429, headers: { 'Content-Type': 'text/html' } }));
    const batch = httpThumbBatch('/b', () => 0);
    await expect(batch([1], () => {})).rejects.toMatchObject({ status: 429, code: 'http_429' });

    stubFetch(
      () =>
        new Response(JSON.stringify({ error: 'busy', message: 'Lots of guests', retry_after_secs: 2 }), {
          status: 429,
          headers: { 'Content-Type': 'application/json', 'Retry-After': '2' },
        }),
    );
    await expect(batch([1], () => {})).rejects.toMatchObject({ code: 'busy', retryAfterSecs: 2 });
  });

  it('rejects with network when fetch throws', async () => {
    stubFetch(() => Promise.reject(new TypeError('Failed to fetch')));
    const e = await httpThumbBatch('/b', () => 0)([1], () => {}).catch((e: unknown) => e);
    expect(e).toBeInstanceOf(ApiError);
    expect(e).toMatchObject({ status: 0, code: 'network' });
  });

  it('rethrows an abort as it is', async () => {
    const ctrl = new AbortController();
    const abort = new DOMException('aborted', 'AbortError');
    stubFetch(() => {
      ctrl.abort();
      return Promise.reject(abort);
    });
    await expect(httpThumbBatch('/b', () => 0)([1], () => {}, { signal: ctrl.signal })).rejects.toBe(abort);
  });

  it('rejects a short body with network, after delivering what arrived', async () => {
    const body = batchBody([
      [1, [1]],
      [2, [2, 2]],
    ]);
    stubFetch(ok(body.subarray(0, body.length - 1)));
    const got: number[] = [];
    await expect(httpThumbBatch('/b', () => 0)([1, 2], (id) => got.push(id))).rejects.toMatchObject({ code: 'network' });
    expect(got).toEqual([1]);
  });

  it('rejects a body that is not a batch with an ApiError and releases the connection', async () => {
    const cancel = vi.fn();
    stubFetch(
      () =>
        new Response(
          new ReadableStream<Uint8Array>({
            start(c) {
              c.enqueue(new TextEncoder().encode('<html>Sign in to the Wi-Fi</html>'));
            },
            cancel,
          }),
          { status: 200 },
        ),
    );
    const e = await httpThumbBatch('/b', () => 0)([1], () => {}).catch((e: unknown) => e);
    expect(e).toBeInstanceOf(ApiError);
    expect(e).toMatchObject({ status: 200, code: 'bad_batch' });
    expect(cancel).toHaveBeenCalled();
  });

  it('passes on an error thrown by onThumb and releases the connection', async () => {
    const cancel = vi.fn();
    const body = batchBody([
      [1, [1]],
      [2, [2]],
    ]);
    stubFetch(
      () =>
        new Response(
          new ReadableStream<Uint8Array>({
            start(c) {
              c.enqueue(body.slice(0, 19));
            },
            cancel,
          }),
          { status: 200 },
        ),
    );
    const boom = new Error('tile broke');
    await expect(
      httpThumbBatch('/b', () => 0)([1, 2], () => {
        throw boom;
      }),
    ).rejects.toBe(boom);
    expect(cancel).toHaveBeenCalled();
  });

  it('rejects with network when reading the body fails', async () => {
    const body = batchBody([[1, [1]]]);
    stubFetch(
      () =>
        new Response(
          new ReadableStream<Uint8Array>({
            start(c) {
              c.enqueue(body.slice(0, 8));
              c.error(new TypeError('connection reset'));
            },
          }),
          { status: 200 },
        ),
    );
    await expect(httpThumbBatch('/b', () => 0)([1], () => {})).rejects.toMatchObject({ code: 'network' });
  });
});

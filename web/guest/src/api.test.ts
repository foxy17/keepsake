import {
  ApiError,
  errorMessage,
  httpGuestApi,
  isOverloaded,
  isTransient,
  networkTooManyTries,
  retryDelay,
  retryWait,
} from './api';

describe('errorMessage', () => {
  it('has specific text for the codes guests can hit mid-session', () => {
    expect(errorMessage(new ApiError(403, 'downloads_disabled', ''))).toBe('Downloads have been turned off for this event.');
    expect(errorMessage(new ApiError(404, 'file_missing', ''))).toBe("This photo isn't available to download right now.");
    expect(errorMessage(new ApiError(403, 'all_photos_disabled', ''))).toBe(
      'All photos is no longer available. Showing your photos.',
    );
    expect(errorMessage(new ApiError(422, 'invalid', 'That name is too long.'))).toBe('That name is too long.');
  });

  it('says the gallery is busy when the tunnel refuses a request', () => {
    expect(errorMessage(new ApiError(429, 'http_429', ''))).toBe(
      'Lots of guests are here right now. Please try again in a moment.',
    );
  });

  it("says the gallery is busy when the gallery itself answers busy", () => {
    expect(errorMessage(new ApiError(429, 'busy', '', 2))).toBe(
      'Lots of guests are here right now. Please try again in a moment.',
    );
  });
});

describe('networkTooManyTries', () => {
  it('rounds the wait up to whole minutes', () => {
    expect(networkTooManyTries(600)).toBe('Too many tries from this network — please wait 10 minutes.');
    expect(networkTooManyTries(61)).toBe('Too many tries from this network — please wait 2 minutes.');
    expect(networkTooManyTries(5)).toBe('Too many tries from this network — please wait 1 minute.');
    expect(networkTooManyTries(undefined)).toBe('Too many tries from this network — please wait a few minutes.');
  });
});

describe('isTransient', () => {
  it('treats dropped connections and proxy error pages as transient', () => {
    expect(isTransient(new ApiError(0, 'network', ''))).toBe(true);
    expect(isTransient(new ApiError(502, 'http_502', ''))).toBe(true);
    expect(isTransient(new ApiError(503, 'queue_full', ''))).toBe(false);
    expect(isTransient(new ApiError(404, 'not_found', ''))).toBe(false);
    expect(isTransient(new Error('x'))).toBe(false);
  });

  it("treats the tunnel's 429 as transient but not the gallery's own rate limit", () => {
    expect(isTransient(new ApiError(429, 'http_429', ''))).toBe(true);
    expect(isOverloaded(new ApiError(429, 'http_429', ''))).toBe(true);
    expect(isOverloaded(new ApiError(503, 'http_503', ''))).toBe(true);
    expect(isTransient(new ApiError(429, 'rate_limited', 'Too many tries', 60))).toBe(false);
    expect(isOverloaded(new ApiError(502, 'http_502', ''))).toBe(false);
    expect(isOverloaded(new ApiError(0, 'network', ''))).toBe(false);
  });

  it("treats the gallery's busy answer like the tunnel's 429", () => {
    expect(isOverloaded(new ApiError(429, 'busy', '', 2))).toBe(true);
    expect(isTransient(new ApiError(429, 'busy', '', 2))).toBe(true);
  });

  it('backs off, and a Retry-After header wins up to 10 s', () => {
    expect(retryDelay(new ApiError(429, 'http_429', ''), 0)).toBe(500);
    expect(retryDelay(new ApiError(429, 'http_429', ''), 1)).toBe(1500);
    expect(retryDelay(new ApiError(429, 'http_429', '', 3), 0)).toBe(3000);
    expect(retryDelay(new ApiError(429, 'http_429', '', 120), 0)).toBe(10_000);
  });
});

describe('retryWait', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('spreads retries of API reads', () => {
    const random = vi.spyOn(Math, 'random');
    random.mockReturnValue(0);
    expect(retryWait(new ApiError(429, 'http_429', ''), 0)).toBe(250);
    expect(retryWait(new ApiError(429, 'busy', '', 3), 0)).toBe(3000);
    random.mockReturnValue(1);
    expect(retryWait(new ApiError(429, 'http_429', ''), 0)).toBe(500);
    expect(retryWait(new ApiError(429, 'busy', '', 3), 0)).toBe(3750);
  });
});

describe('httpGuestApi retries', () => {
  type Reply = number | 'network';
  function stubFetch(replies: Reply[]) {
    const fetchMock = vi.fn(async () => {
      const r = replies.shift() ?? 200;
      if (r === 'network') throw new TypeError('Failed to fetch');
      const body = r === 200 ? '{"id": 1}' : '<html>busy</html>';
      return new Response(body, { status: r, headers: { 'Content-Type': r === 200 ? 'application/json' : 'text/html' } });
    });
    vi.stubGlobal('fetch', fetchMock);
    return fetchMock;
  }

  beforeEach(() => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it('retries reads through 429, 503 and dropped connections', async () => {
    const fetchMock = stubFetch([429, 503, 'network', 200]);
    const result = httpGuestApi('e').photoIds('mine', 0);
    await vi.advanceTimersByTimeAsync(500 + 1500 + 4000);
    await expect(result).resolves.toEqual({ id: 1 });
    expect(fetchMock).toHaveBeenCalledTimes(4);
  });

  it('gives up on a read after three retries', async () => {
    const fetchMock = stubFetch([429, 429, 429, 429, 200]);
    const result = httpGuestApi('e').event();
    const settled = expect(result).rejects.toMatchObject({ code: 'http_429' });
    await vi.advanceTimersByTimeAsync(10_000);
    await settled;
    expect(fetchMock).toHaveBeenCalledTimes(4);
  });

  it('retries entering only when the tunnel refused the request', async () => {
    let fetchMock = stubFetch([429, 200]);
    const ok = httpGuestApi('e').enter({ name: 'Mia', contact: null, password: 'x' });
    await vi.advanceTimersByTimeAsync(500);
    await expect(ok).resolves.toEqual({ id: 1 });
    expect(fetchMock).toHaveBeenCalledTimes(2);

    // A dropped connection may have reached the gallery: do not enter twice.
    fetchMock = stubFetch(['network', 200]);
    await expect(httpGuestApi('e').enter({ name: 'Mia', contact: null, password: 'x' })).rejects.toMatchObject({
      code: 'network',
    });
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });

  it("does not retry the gallery's own errors", async () => {
    const fetchMock = vi.fn(
      async () =>
        new Response('{"error":"rate_limited","message":"Too many tries","retry_after_secs":60}', {
          status: 429,
          headers: { 'Content-Type': 'application/json' },
        }),
    );
    vi.stubGlobal('fetch', fetchMock);
    await expect(httpGuestApi('e').enter({ name: 'Mia', contact: null, password: 'x' })).rejects.toMatchObject({
      code: 'rate_limited',
      retryAfterSecs: 60,
    });
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });
});

describe('httpGuestApi heartbeat', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('detects missing selfie memory only when a gallery expected it', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => new Response(null, {
      status: 204, headers: { 'X-Exclusion-Rev': '7', 'X-Has-Selfie': 'false' },
    })));
    const api = httpGuestApi('e');
    await expect(api.heartbeat('viewer', true)).resolves.toBe('selfie_expired');
    await expect(api.heartbeat('viewer', false)).resolves.toBe(7);
  });

  it('heartbeat returns X-Exclusion-Rev as a number', async () => {
    const reply = (headers: Record<string, string>) => vi.fn(async () => new Response(null, { status: 204, headers }));
    vi.stubGlobal('fetch', reply({ 'X-Exclusion-Rev': '7' }));
    await expect(httpGuestApi('e').heartbeat('mine')).resolves.toBe(7);

    vi.stubGlobal('fetch', reply({}));
    await expect(httpGuestApi('e').heartbeat('mine')).resolves.toBeNull();

    vi.stubGlobal('fetch', reply({ 'X-Exclusion-Rev': 'soon' }));
    await expect(httpGuestApi('e').heartbeat('mine')).resolves.toBeNull();
  });
});

describe('httpGuestApi image addresses', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  function stubEvent(extra: Record<string, unknown>) {
    const body = {
      slug: 'e',
      name: 'E',
      has_cover: false,
      theme: 'ledger',
      status: 'open',
      require_contact: false,
      allow_all_photos: true,
      download_mode: 'originals',
      session: null,
      ...extra,
    };
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => new Response(JSON.stringify(body), { status: 200, headers: { 'Content-Type': 'application/json' } })),
    );
  }

  it('image addresses carry the revision after a rebuild', async () => {
    stubEvent({ derivative_rev: 4 });
    const api = httpGuestApi('e');
    await api.event();
    expect(api.thumbUrl(7)).toBe('/e/e/api/photos/7/thumb?v=4');
    expect(api.previewUrl(7)).toBe('/e/e/api/photos/7/preview?v=4');
    expect(api.downloadUrl(7)).toBe('/e/e/api/photos/7/download');
    expect(api.zipUrl()).toBe('/e/e/api/zip');
    expect(api.coverUrl()).toBe('/e/e/api/cover');
  });

  it('image addresses have no query for an event never rebuilt', async () => {
    for (const extra of [{ derivative_rev: 0 }, {}]) {
      stubEvent(extra);
      const api = httpGuestApi('e');
      await api.event();
      expect(api.thumbUrl(7)).toBe('/e/e/api/photos/7/thumb');
      expect(api.previewUrl(7)).toBe('/e/e/api/photos/7/preview');
    }
  });
});

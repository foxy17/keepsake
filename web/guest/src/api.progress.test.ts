import { ApiError, postFormWithProgress } from './api';

/** A stand-in for XMLHttpRequest that the test drives by hand. */
class FakeXhr {
  static last: FakeXhr | null = null;
  method = '';
  url = '';
  withCredentials = false;
  responseType = '';
  status = 0;
  responseText = '';
  sent: unknown = null;
  aborted = false;
  headers: Record<string, string> = {};
  upload: { onprogress: ((e: { loaded: number; total: number; lengthComputable: boolean }) => void) | null } = {
    onprogress: null,
  };
  onload: (() => void) | null = null;
  onerror: (() => void) | null = null;
  onabort: (() => void) | null = null;

  constructor() {
    FakeXhr.last = this;
  }
  open(method: string, url: string) {
    this.method = method;
    this.url = url;
  }
  send(body: unknown) {
    this.sent = body;
  }
  abort() {
    this.aborted = true;
    this.onabort?.();
  }
  getResponseHeader(name: string): string | null {
    return this.headers[name.toLowerCase()] ?? null;
  }
  answer(status: number, body: string, headers: Record<string, string> = {}) {
    this.status = status;
    this.responseText = body;
    this.headers = Object.fromEntries(Object.entries(headers).map(([k, v]) => [k.toLowerCase(), v]));
    this.onload?.();
  }
}

const xhr = () => {
  if (!FakeXhr.last) throw new Error('no request');
  return FakeXhr.last;
};

beforeEach(() => {
  FakeXhr.last = null;
  vi.stubGlobal('XMLHttpRequest', FakeXhr);
});
afterEach(() => vi.unstubAllGlobals());

describe('postFormWithProgress', () => {
  it('posts the form with credentials and resolves with the JSON of a 2xx answer', async () => {
    const form = new FormData();
    const p = postFormWithProgress<{ id: number }>('/e/x/api/uploads', form);
    expect([xhr().method, xhr().url, xhr().withCredentials, xhr().sent]).toEqual(['POST', '/e/x/api/uploads', true, form]);
    xhr().answer(201, '{"id":7,"used":1,"limit":50}');
    await expect(p).resolves.toEqual({ id: 7, used: 1, limit: 50 });
  });

  it('reports progress, with the loaded bytes as the total when the length is unknown', () => {
    const seen: [number, number][] = [];
    void postFormWithProgress('/u', new FormData(), { onProgress: (s, t) => seen.push([s, t]) });
    xhr().upload.onprogress?.({ loaded: 10, total: 100, lengthComputable: true });
    xhr().upload.onprogress?.({ loaded: 60, total: 0, lengthComputable: false });
    expect(seen).toEqual([
      [10, 100],
      [60, 60],
    ]);
  });

  it('rejects with aborted when the signal fires, before or during the request', async () => {
    const before = new AbortController();
    before.abort();
    await expect(postFormWithProgress('/u', new FormData(), { signal: before.signal })).rejects.toMatchObject({
      code: 'aborted',
    });
    expect(FakeXhr.last).toBeNull();

    const during = new AbortController();
    const p = postFormWithProgress('/u', new FormData(), { signal: during.signal });
    during.abort();
    expect(xhr().aborted).toBe(true);
    await expect(p).rejects.toMatchObject({ status: 0, code: 'aborted' });
  });

  it('maps a dropped connection to network', async () => {
    const p = postFormWithProgress('/u', new FormData());
    xhr().onerror?.();
    const e = await p.catch((err: unknown) => err);
    expect(e).toBeInstanceOf(ApiError);
    expect(e).toMatchObject({ status: 0, code: 'network' });
  });

  it("maps an error answer to the server's code and message", async () => {
    const p = postFormWithProgress('/u', new FormData());
    xhr().answer(415, '{"error":"unsupported_type","message":"Only JPEG and PNG photos can be added."}');
    await expect(p).rejects.toMatchObject({
      status: 415,
      code: 'unsupported_type',
      message: 'Only JPEG and PNG photos can be added.',
    });
  });

  it('passes Retry-After through, from the header or the body', async () => {
    const header = postFormWithProgress('/u', new FormData());
    xhr().answer(429, '{"error":"busy","message":"One photo at a time, please."}', { 'Retry-After': '2' });
    await expect(header).rejects.toMatchObject({ status: 429, code: 'busy', retryAfterSecs: 2 });

    const body = postFormWithProgress('/u', new FormData());
    xhr().answer(429, '{"error":"busy","message":"x","retry_after_secs":5}');
    await expect(body).rejects.toMatchObject({ retryAfterSecs: 5 });

    // A proxy's own page: no JSON, so the status is the code.
    const proxy = postFormWithProgress('/u', new FormData());
    xhr().answer(429, '<html>Too many</html>', { 'Retry-After': '9' });
    await expect(proxy).rejects.toMatchObject({ code: 'http_429', message: '', retryAfterSecs: 9 });
  });

  it('rejects a 2xx answer that is not JSON', async () => {
    const p = postFormWithProgress('/u', new FormData());
    xhr().answer(200, 'not json');
    await expect(p).rejects.toMatchObject({ status: 200, code: 'http_200' });
  });
});

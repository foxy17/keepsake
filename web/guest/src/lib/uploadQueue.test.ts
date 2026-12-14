import type { UploadReceipt } from '@photofinder/shared';
import { ApiError, type UploadOptions } from '../api';
import { createUploadQueue, uploadErrorMessage, type UploadQueue } from './uploadQueue';

interface Call {
  name: string;
  opts?: UploadOptions;
  resolve(r: UploadReceipt): void;
  reject(e: unknown): void;
}

/** An `uploadPhoto` whose every call waits until the test answers it. */
function fakeApi() {
  const calls: Call[] = [];
  let used = 0;
  const uploadPhoto = vi.fn(
    (_file: Blob, name: string, opts?: UploadOptions) =>
      new Promise<UploadReceipt>((resolve, reject) => {
        calls.push({ name, opts, resolve, reject });
      }),
  );
  return {
    api: { uploadPhoto },
    calls,
    /** Answers the oldest open call with success. */
    ok(i: number) {
      used += 1;
      calls[i].resolve({ id: i + 1, used, limit: 50 });
    },
  };
}

const JPEG_HEAD = [0xff, 0xd8, 0xff, 0xe0];
const PNG_HEAD = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
// What an iPhone HEIC starts with: a box size, then `ftypheic`.
const HEIC_HEAD = [0, 0, 0, 0x18, 0x66, 0x74, 0x79, 0x70, 0x68, 0x65, 0x69, 0x63];
function bytes(head: number[], size: number): Uint8Array<ArrayBuffer> {
  const b = new Uint8Array(Math.max(size, head.length));
  b.set(head);
  return b;
}
const jpeg = (name: string, size = 10, type = 'image/jpeg') => new File([bytes(JPEG_HEAD, size)], name, { type });
const png = (name: string) => new File([bytes(PNG_HEAD, 10)], name, { type: 'image/png' });
const heic = (name: string, type: string) => new File([bytes(HEIC_HEAD, 20)], name, { type });
const LIMITS = { maxBytes: 1000, remaining: 10, limit: 50 };
/** Lets every settled promise run its callbacks. */
const flush = () => new Promise<void>((r) => setTimeout(r, 0));
const states = (q: UploadQueue) => q.items.map((i) => `${i.name}:${i.state}`);

describe('createUploadQueue', () => {
  it('sends one file at a time in order', async () => {
    const f = fakeApi();
    const q = createUploadQueue(f.api, LIMITS);
    const seen = vi.fn();
    q.subscribe(seen);
    q.add([jpeg('a.jpg'), png('b.png')]);
    q.add([jpeg('c.jpg')]);
    await flush();
    expect(f.calls.map((c) => c.name)).toEqual(['a.jpg']);
    expect(states(q)).toEqual(['a.jpg:sending', 'b.png:waiting', 'c.jpg:waiting']);

    f.calls[0].opts?.onProgress?.(4, 10);
    expect(q.items[0]).toMatchObject({ sent: 4, total: 10 });
    expect(seen).toHaveBeenCalled();

    f.ok(0);
    await flush();
    expect(f.calls.map((c) => c.name)).toEqual(['a.jpg', 'b.png']);
    expect(q.items[0]).toMatchObject({ state: 'done', sent: 10, total: 10 });
    f.ok(1);
    await flush();
    f.ok(2);
    await flush();
    expect(f.calls.map((c) => c.name)).toEqual(['a.jpg', 'b.png', 'c.jpg']);
    expect(states(q)).toEqual(['a.jpg:done', 'b.png:done', 'c.jpg:done']);
  });

  it('a wrong type or an oversized file fails without a request', async () => {
    const f = fakeApi();
    const q = createUploadQueue(f.api, { ...LIMITS, maxBytes: 40 * 1024 * 1024 });
    q.add([
      heic('IMG_1.HEIC', 'image/heic'),
      new File(['some notes'], 'notes.txt', { type: 'text/plain' }),
      jpeg('huge.jpg', 40 * 1024 * 1024 + 1),
    ]);
    await flush();
    expect(f.api.uploadPhoto).not.toHaveBeenCalled();
    expect(q.items.map((i) => [i.state, i.error])).toEqual([
      ['failed', 'Only JPEG and PNG photos can be added.'],
      ['failed', 'Only JPEG and PNG photos can be added.'],
      ['failed', 'That photo is larger than 40 MB.'],
    ]);
  });

  it('goes by the first bytes, not the type the browser gives', async () => {
    const f = fakeApi();
    const q = createUploadQueue(f.api, LIMITS);
    q.add([jpeg('a.jpg', 10, ''), jpeg('b.jpg', 10, 'image/jpg'), heic('c.jpg', 'image/jpeg'), new File([new Uint8Array([0xff, 0xd8])], 'd.jpg', { type: 'image/jpeg' })]);
    await flush();
    expect(q.items.map((i) => [i.name, i.state, i.error])).toEqual([
      ['a.jpg', 'sending', undefined],
      ['b.jpg', 'waiting', undefined],
      ['c.jpg', 'failed', 'Only JPEG and PNG photos can be added.'],
      ['d.jpg', 'failed', 'Only JPEG and PNG photos can be added.'],
    ]);
    f.ok(0);
    await flush();
    f.ok(1);
    await flush();
    expect(f.calls.map((c) => c.name)).toEqual(['a.jpg', 'b.jpg']);
  });

  it('a busy answer starts the file over and says it is waiting for a turn', async () => {
    const f = fakeApi();
    let wake = () => {};
    const q = createUploadQueue(f.api, LIMITS, () => new Promise<void>((r) => (wake = r)));
    q.add([jpeg('a.jpg')]);
    await flush();
    f.calls[0].opts?.onProgress?.(6, 10);
    f.calls[0].reject(new ApiError(429, 'busy', 'One photo at a time, please.', 2));
    await flush();
    expect(q.items[0]).toMatchObject({ state: 'sending', sent: 0, retrying: true });
    wake();
    await flush();
    expect(f.calls).toHaveLength(2);
    expect(q.items[0]).toMatchObject({ state: 'sending', sent: 0, retrying: false });
  });

  it('waits for Retry-After and sends the same file again', async () => {
    const f = fakeApi();
    const waits: number[] = [];
    const q = createUploadQueue(f.api, LIMITS, async (ms) => {
      waits.push(ms);
    });
    q.add([jpeg('a.jpg'), jpeg('b.jpg')]);
    await flush();
    f.calls[0].reject(new ApiError(429, 'busy', 'One photo at a time, please.', 2));
    await flush();
    // No Retry-After: 3 s. A long one is cut to 30 s.
    f.calls[1].reject(new ApiError(429, 'http_429', ''));
    await flush();
    f.calls[2].reject(new ApiError(429, 'busy', 'Lots of guests are adding photos right now.', 120));
    await flush();
    expect(waits).toEqual([2000, 3000, 30_000]);
    expect(f.calls.map((c) => c.name)).toEqual(['a.jpg', 'a.jpg', 'a.jpg', 'a.jpg']);
    expect(q.items[0].state).toBe('sending');
    f.ok(3);
    await flush();
    expect(f.calls[4].name).toBe('b.jpg');
    // Five more tries at most, then the file fails with the last answer and the next one goes.
    for (let i = 4; i < 10; i++) {
      f.calls[i].reject(new ApiError(429, 'busy', 'One photo at a time, please.', 1));
      await flush();
    }
    expect(f.calls.slice(4).map((c) => c.name)).toEqual(Array(6).fill('b.jpg'));
    expect(q.items[1]).toMatchObject({ state: 'failed', error: 'One photo at a time, please.' });
    expect(f.calls).toHaveLength(10);
  });

  it('stops everything when the album stops taking photos', async () => {
    for (const [status, code, message] of [
      [403, 'uploads_closed', 'Adding photos has closed for this album.'],
      [403, 'uploads_off', 'Adding photos is not turned on for this album.'],
      [409, 'upload_limit', 'You have added the most photos this album allows (50).'],
      [409, 'upload_limit', 'This album has as many photos waiting as it can take. Please try again later.'],
      [503, 'storage_full', 'There is no room for more photos right now.'],
      [503, 'storage_full', ''],
      [401, 'unauthorized', ''],
    ] as const) {
      const f = fakeApi();
      const q = createUploadQueue(f.api, LIMITS);
      q.add([jpeg('a.jpg'), jpeg('b.jpg'), jpeg('c.jpg')]);
      await flush();
      f.ok(0);
      await flush();
      const err = new ApiError(status, code, message);
      f.calls[1].reject(err);
      await flush();
      expect(f.calls).toHaveLength(2);
      const expected = message || uploadErrorMessage(err);
      expect(q.items.map((i) => [i.state, i.error])).toEqual([
        ['done', undefined],
        ['failed', expected],
        ['failed', expected],
      ]);
      expect(q.stopped).toBe(err);
    }
  });

  it('any other refusal fails that file and moves on', async () => {
    const f = fakeApi();
    const q = createUploadQueue(f.api, LIMITS);
    q.add([jpeg('a.jpg'), jpeg('b.jpg')]);
    await flush();
    f.calls[0].reject(new ApiError(422, 'bad_image', 'That photo could not be read.'));
    await flush();
    expect(q.items[0]).toMatchObject({ state: 'failed', error: 'That photo could not be read.' });
    expect(f.calls[1].name).toBe('b.jpg');
    expect(q.stopped).toBeNull();
  });

  it('files past the allowance fail at once', async () => {
    const f = fakeApi();
    const q = createUploadQueue(f.api, { ...LIMITS, remaining: 2, limit: 5 });
    q.add([jpeg('a.jpg'), jpeg('b.jpg'), jpeg('c.jpg')]);
    q.add([jpeg('d.jpg')]);
    await flush();
    expect(q.items.map((i) => [i.name, i.state, i.error])).toEqual([
      ['a.jpg', 'sending', undefined],
      ['b.jpg', 'waiting', undefined],
      ['c.jpg', 'failed', 'This album allows 5 photos per guest.'],
      ['d.jpg', 'failed', 'This album allows 5 photos per guest.'],
    ]);
    // A photo the server turned down gives its place back.
    f.calls[0].reject(new ApiError(422, 'bad_image', 'That photo could not be read.'));
    await flush();
    q.add([jpeg('e.jpg')]);
    await flush();
    expect(q.items[4]).toMatchObject({ name: 'e.jpg', state: 'waiting' });
  });

  it('cancel lets the current file finish and drops the rest', async () => {
    const f = fakeApi();
    const q = createUploadQueue(f.api, LIMITS);
    q.add([jpeg('a.jpg'), jpeg('b.jpg'), jpeg('c.jpg')]);
    await flush();
    q.cancel();
    expect(states(q)).toEqual(['a.jpg:sending']);
    expect(f.calls[0].opts?.signal?.aborted ?? false).toBe(false);
    f.ok(0);
    await flush();
    expect(f.calls).toHaveLength(1);
    expect(states(q)).toEqual(['a.jpg:done']);
    // The queue still takes new files afterwards.
    q.add([jpeg('d.jpg')]);
    await flush();
    expect(f.calls.map((c) => c.name)).toEqual(['a.jpg', 'd.jpg']);
  });

  it('cancel also drops files still being looked at', async () => {
    const f = fakeApi();
    const q = createUploadQueue(f.api, LIMITS);
    q.add([jpeg('a.jpg')]);
    q.cancel();
    await flush();
    expect(q.items).toEqual([]);
    expect(f.calls).toHaveLength(0);
  });
});

describe('setLimits', () => {
  it('a fresh allowance lifts a limit stop once the queue is idle', async () => {
    const f = fakeApi();
    const q = createUploadQueue(f.api, { ...LIMITS, remaining: 5, limit: 5 });
    q.add([jpeg('a.jpg'), jpeg('b.jpg')]);
    await flush();
    // Not while a file is on its way.
    expect(q.setLimits({ ...LIMITS, remaining: 3, limit: 5 })).toBe(false);
    f.calls[0].reject(new ApiError(409, 'upload_limit', 'You have added the most photos this album allows (5).'));
    await flush();
    q.add([jpeg('c.jpg')]);
    await flush();
    expect(q.items[2]).toMatchObject({ state: 'failed', error: 'This album allows 5 photos per guest.' });
    const seen = vi.fn();
    q.subscribe(seen);

    // The host rejected two of this guest's photos meanwhile.
    expect(q.setLimits({ ...LIMITS, remaining: 2, limit: 5 })).toBe(true);
    expect(q.stopped).toBeNull();
    expect(seen).toHaveBeenCalled();
    q.add([jpeg('d.jpg'), jpeg('e.jpg'), jpeg('f.jpg')]);
    await flush();
    expect(q.items.slice(3).map((i) => [i.name, i.state])).toEqual([
      ['d.jpg', 'sending'],
      ['e.jpg', 'waiting'],
      ['f.jpg', 'failed'],
    ]);
    expect(f.calls.map((c) => c.name)).toEqual(['a.jpg', 'd.jpg']);
  });

  it('keeps a session or closed stop', async () => {
    for (const [status, code] of [
      [403, 'uploads_closed'],
      [403, 'uploads_off'],
      [401, 'unauthorized'],
      [410, 'event_expired'],
    ] as const) {
      const f = fakeApi();
      const q = createUploadQueue(f.api, LIMITS);
      q.add([jpeg('a.jpg')]);
      await flush();
      const err = new ApiError(status, code, 'stopped');
      f.calls[0].reject(err);
      await flush();
      q.setLimits({ ...LIMITS, remaining: 4 });
      expect(q.stopped).toBe(err);
      // The allowance itself is fresh: the next file is tried again.
      q.add([jpeg('b.jpg')]);
      await flush();
      expect(f.calls.map((c) => c.name)).toEqual(['a.jpg', 'b.jpg']);
    }
  });
});

describe('uploadErrorMessage', () => {
  it('prefers the server message and falls back to plain text', () => {
    expect(uploadErrorMessage(new ApiError(413, 'too_large', 'That photo is larger than 40 MB.'))).toBe(
      'That photo is larger than 40 MB.',
    );
    expect(uploadErrorMessage(new ApiError(413, 'http_413', ''))).toBe('That photo is too large to add.');
    expect(uploadErrorMessage(new ApiError(415, 'unsupported_type', ''))).toBe('Only JPEG and PNG photos can be added.');
    expect(uploadErrorMessage(new ApiError(0, 'network', 'network error'))).toBe(
      "We can't reach the gallery. Check your connection and try again.",
    );
    expect(uploadErrorMessage(new ApiError(503, 'storage_full', ''))).toBe('There is no room for more photos right now.');
    for (const code of ['uploads_off', 'uploads_closed', 'upload_limit', 'bad_image', 'busy', 'storage_full']) {
      const text = uploadErrorMessage(new ApiError(400, code, ''));
      expect(text).not.toBe('Something went wrong. Please try again.');
      expect(text).not.toContain('—');
    }
  });
});

it('retries only missing receipts in a batch of 50, even after the last slot is used', async () => {
  const attempts: string[] = [];
  const saved = new Map<string, number>();
  const q = createUploadQueue({
    async uploadPhoto(_file, _name, opts) {
      const key = opts!.requestId!;
      attempts.push(key);
      if (!saved.has(key)) {
        saved.set(key, saved.size + 1);
        if ([11, 50].includes(saved.size)) throw new ApiError(0, 'network', '');
      }
      return { id: saved.get(key)!, used: saved.size, limit: 50 };
    },
  }, { ...LIMITS, remaining: 50 });
  q.add(Array.from({ length: 50 }, () => jpeg('same.jpg')));
  await vi.waitFor(() => expect(q.items.filter((i) => i.retryable)).toHaveLength(2));
  expect(q.setLimits({ ...LIMITS, remaining: 0 })).toBe(true);
  q.retryFailed();
  await vi.waitFor(() => expect(q.items.every((i) => i.state === 'done')).toBe(true));
  expect(attempts.slice(50)).toEqual([attempts[10], attempts[49]]);
  expect(saved.size).toBe(50);
  expect(new Set(q.items.map((i) => i.receiptId)).size).toBe(50);
});

it('retains a timed out file for retry but does not resend a rejected image', async () => {
  const f = fakeApi();
  const queue = createUploadQueue(f.api, LIMITS);
  queue.add([jpeg('slow.jpg'), jpeg('broken.jpg')]);
  await flush();
  f.calls[0].reject(new ApiError(408, 'upload_timeout', ''));
  await flush();
  f.calls[1].reject(new ApiError(422, 'bad_image', ''));
  await flush();
  queue.retryFailed();
  expect(f.calls.map((call) => call.name)).toEqual(['slow.jpg', 'broken.jpg', 'slow.jpg']);
  expect(f.calls[2].opts?.requestId).toBe(f.calls[0].opts?.requestId);
  f.ok(2);
  await flush();
  expect(states(queue)).toEqual(['slow.jpg:done', 'broken.jpg:failed']);
});

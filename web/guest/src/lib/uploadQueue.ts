// The guest's photos on their way to the album: one request at a time, in the order chosen.
import { ApiError, errorMessage, type GuestApi } from '../api';

export type UploadItem = {
  name: string;
  state: 'waiting' | 'sending' | 'done' | 'failed';
  sent: number;
  total: number;
  error?: string;
  /** Unique within the queue, for list keys (names can repeat). */
  id: number;
};

export interface UploadQueue {
  /** Adds files; ones that are not image/jpeg or image/png, or larger than maxBytes, fail at once with a message. */
  add(files: File[]): void;
  readonly items: UploadItem[];
  /**
   * The refusal that stopped the queue: the album stopped taking photos, this guest reached the
   * limit, or the session ended. Null until then; cleared when a later file is accepted.
   */
  readonly stopped: unknown;
  subscribe(listener: () => void): () => void;
  /** Stops after the file being sent. */
  cancel(): void;
}

/** Tries of one file after the server said it was busy. */
export const BUSY_RETRIES = 5;
const RETRY_DEFAULT_SECS = 3;
const RETRY_MAX_SECS = 30;

export const WRONG_TYPE = 'Only JPEG and PNG photos can be added.';
const TOO_LARGE = 'That photo is too large to add.';

/** Plain text for codes the upload route answers with, used when the server sent no message. */
const UPLOAD_TEXT: Record<string, string> = {
  uploads_off: 'Adding photos is not turned on for this album.',
  uploads_closed: 'Adding photos has closed for this album.',
  upload_limit: 'You have added the most photos this album allows.',
  too_large: TOO_LARGE,
  http_413: TOO_LARGE,
  unsupported_type: WRONG_TYPE,
  http_415: WRONG_TYPE,
  bad_image: 'That photo could not be read.',
  busy: 'Lots of guests are adding photos right now. Please try again in a moment.',
  http_429: 'Lots of guests are adding photos right now. Please try again in a moment.',
  storage: 'The photo could not be saved. Please tell the host.',
  unauthorized: 'Your visit has ended. Please sign in again.',
};

/** Guest text for a failed upload: the server's own message for upload refusals, else plain text. */
export function uploadErrorMessage(e: unknown): string {
  if (e instanceof ApiError) {
    const text = UPLOAD_TEXT[e.code];
    if (text) return e.message || text;
    if (e.status === 401) return UPLOAD_TEXT.unauthorized;
  }
  return errorMessage(e);
}

/** Refusals after which no other file can go either: the album, the allowance or the session. */
function stopsEverything(e: unknown): boolean {
  if (!(e instanceof ApiError)) return false;
  return (
    e.status === 401 ||
    ['uploads_off', 'uploads_closed', 'upload_limit', 'event_closed', 'event_expired', 'unauthorized'].includes(e.code)
  );
}

const realSleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

export function createUploadQueue(
  api: Pick<GuestApi, 'uploadPhoto'>,
  limits: { maxBytes: number; remaining: number; limit: number },
  sleep: (ms: number) => Promise<void> = realSleep,
): UploadQueue {
  let items: UploadItem[] = [];
  const files = new Map<number, File>();
  const listeners = new Set<() => void>();
  let nextId = 1;
  // Places left in this guest's allowance; a waiting, sending or added file holds one.
  let free = Math.max(0, limits.remaining);
  let running = false;
  let stopped: unknown = null;

  const notify = () => {
    for (const l of [...listeners]) l();
  };
  const update = (id: number, patch: Partial<UploadItem>) => {
    items = items.map((i) => (i.id === id ? { ...i, ...patch } : i));
    notify();
  };
  const mb = Math.round(limits.maxBytes / (1024 * 1024));

  async function send(item: UploadItem, file: File): Promise<void> {
    update(item.id, { state: 'sending', sent: 0, total: file.size });
    for (let attempt = 0; ; attempt++) {
      try {
        await api.uploadPhoto(file, file.name, { onProgress: (sent, total) => update(item.id, { sent, total }) });
        const total = items.find((i) => i.id === item.id)?.total ?? file.size;
        update(item.id, { state: 'done', sent: total, total });
        return;
      } catch (e) {
        if (e instanceof ApiError && e.status === 429 && attempt < BUSY_RETRIES) {
          const secs = Math.min(RETRY_MAX_SECS, e.retryAfterSecs ?? RETRY_DEFAULT_SECS);
          await sleep(secs * 1000);
          continue;
        }
        const error = uploadErrorMessage(e);
        if (stopsEverything(e)) {
          stopped = e;
          const ended = items.filter((i) => i.id === item.id || i.state === 'waiting');
          for (const i of ended) files.delete(i.id);
          // The server says the allowance is used up; otherwise the places come back.
          free = e instanceof ApiError && e.code === 'upload_limit' ? 0 : free + ended.length;
          items = items.map((i) => (ended.includes(i) ? { ...i, state: 'failed', error } : i));
          notify();
        } else {
          free += 1;
          update(item.id, { state: 'failed', error });
        }
        return;
      }
    }
  }

  async function run() {
    if (running) return;
    running = true;
    try {
      for (;;) {
        const next = items.find((i) => i.state === 'waiting');
        const file = next && files.get(next.id);
        if (!next || !file) return;
        await send(next, file);
        files.delete(next.id);
      }
    } finally {
      running = false;
    }
  }

  return {
    get items() {
      return items;
    },
    get stopped() {
      return stopped;
    },
    add(list) {
      const added: UploadItem[] = [];
      for (const file of list) {
        const item: UploadItem = { id: nextId++, name: file.name, state: 'waiting', sent: 0, total: file.size };
        if (file.type !== 'image/jpeg' && file.type !== 'image/png') {
          item.state = 'failed';
          item.error = WRONG_TYPE;
        } else if (file.size > limits.maxBytes) {
          item.state = 'failed';
          item.error = `That photo is larger than ${mb} MB.`;
        } else if (free <= 0) {
          item.state = 'failed';
          item.error = `This album allows ${limits.limit} photos per guest.`;
        } else {
          free -= 1;
          files.set(item.id, file);
        }
        added.push(item);
      }
      if (added.some((i) => i.state === 'waiting')) stopped = null;
      items = [...items, ...added];
      notify();
      void run();
    },
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    cancel() {
      const dropped = items.filter((i) => i.state === 'waiting');
      if (dropped.length === 0) return;
      for (const i of dropped) files.delete(i.id);
      free += dropped.length;
      items = items.filter((i) => i.state !== 'waiting');
      notify();
    },
  };
}

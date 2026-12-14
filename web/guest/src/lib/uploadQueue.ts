// The guest's photos on their way to the album: one request at a time, in the order chosen.
import type { GuestUpload } from '@photofinder/shared';
import { ApiError, errorMessage, type GuestApi } from '../api';

export type UploadItem = {
  name: string;
  state: 'waiting' | 'sending' | 'done' | 'failed';
  sent: number;
  total: number;
  error?: string;
  /** Unique within the queue, for list keys (names can repeat). */
  id: number;
  /** Sending, but the server was busy: waiting out its Retry-After before starting the file again. */
  retrying?: boolean;
  retryable?: boolean;
  receiptId?: number;
};

export interface UploadQueue {
  /**
   * Adds files; ones that are not JPEG or PNG (by their first bytes, not the type the browser
   * reports), or larger than maxBytes, fail without a request. They join the list once their
   * first bytes are read, in the order added.
   */
  add(files: File[]): void;
  retryFailed(): void;
  readonly items: UploadItem[];
  readonly used: number;
  /**
   * The refusal that stopped the queue: the album stopped taking photos, this guest reached the
   * limit, or the session ended. Null until then; cleared when a later file is accepted.
   */
  readonly stopped: unknown;
  subscribe(listener: () => void): () => void;
  /** Stops after the file being sent; files still waiting, or still being looked at, are dropped. */
  cancel(): void;
  /**
   * The server's allowance read again (`GET /uploads`). Taken only while nothing is being sent,
   * waiting or looked at, so no file already counted is counted twice; then a stop for
   * `upload_limit` is lifted (the host may have rejected some photos). A stop because the album
   * closed or the session ended stays. Returns whether it was taken.
   */
  setLimits(limits: UploadLimits, receipts?: GuestUpload[]): boolean;
}

export interface UploadLimits {
  maxBytes: number;
  remaining: number;
  limit: number;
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
  upload_timeout: 'The upload timed out. Please try again.',
  storage: 'The photo could not be saved. Please tell the host.',
  storage_full: 'There is no room for more photos right now.',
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

/**
 * Refusals after which no other file can go either: the album, the allowance (the guest's or the
 * album's), the server's disk or the session.
 */
function stopsEverything(e: unknown): boolean {
  if (!(e instanceof ApiError)) return false;
  return (
    e.status === 401 ||
    ['uploads_off', 'uploads_closed', 'upload_limit', 'storage_full', 'event_closed', 'event_expired', 'unauthorized'].includes(
      e.code,
    )
  );
}

const JPEG_MAGIC = [0xff, 0xd8, 0xff];
const PNG_MAGIC = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];

/**
 * True when the file starts like a JPEG or a PNG. The browser's `type` comes from the name, so a
 * JPEG may arrive as "" or "image/jpg", and a HEIC renamed .jpg as "image/jpeg".
 */
export async function isJpegOrPng(file: Blob): Promise<boolean> {
  let head: Uint8Array;
  try {
    head = new Uint8Array(await file.slice(0, 12).arrayBuffer());
  } catch {
    return false;
  }
  const starts = (magic: number[]) => magic.every((b, i) => head[i] === b);
  return starts(JPEG_MAGIC) || starts(PNG_MAGIC);
}

const realSleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

export function createUploadQueue(
  api: Pick<GuestApi, 'uploadPhoto'>,
  initial: UploadLimits,
  sleep: (ms: number) => Promise<void> = realSleep,
): UploadQueue {
  let limits = { ...initial };
  let items: UploadItem[] = [];
  const files = new Map<number, File>();
  const batchId = Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, '0')).join('');
  const listeners = new Set<() => void>();
  let nextId = 1;
  // Places left in this guest's allowance; a waiting, sending or added file holds one.
  let used = initial.limit - initial.remaining;
  let free = Math.max(0, limits.remaining);
  let running = false;
  let stopped: unknown = null;
  // Files are looked at before they join the list; `epoch` moves on a cancel so those are dropped.
  let checking: Promise<void> = Promise.resolve();
  let epoch = 0;
  let looking = 0;

  const notify = () => {
    for (const l of [...listeners]) l();
  };
  const update = (id: number, patch: Partial<UploadItem>) => {
    items = items.map((i) => (i.id === id ? { ...i, ...patch } : i));
    notify();
  };
  const mb = () => Math.round(limits.maxBytes / (1024 * 1024));

  async function send(item: UploadItem, file: File): Promise<void> {
    update(item.id, { state: 'sending', sent: 0, total: file.size });
    for (let attempt = 0; ; attempt++) {
      try {
        const receipt = await api.uploadPhoto(file, file.name, { requestId: batchId + '-' + item.id, onProgress: (sent, total) => update(item.id, { sent, total }) });
        const total = items.find((i) => i.id === item.id)?.total ?? file.size;
        used = receipt.used;
        update(item.id, { state: 'done', receiptId: receipt.id, sent: total, total });
        return;
      } catch (e) {
        if (e instanceof ApiError && e.status === 429 && attempt < BUSY_RETRIES) {
          const secs = Math.min(RETRY_MAX_SECS, e.retryAfterSecs ?? RETRY_DEFAULT_SECS);
          // The file is sent again from the start.
          update(item.id, { sent: 0, retrying: true });
          await sleep(secs * 1000);
          update(item.id, { retrying: false });
          continue;
        }
        const error = uploadErrorMessage(e);
        if (stopsEverything(e)) {
          stopped = e;
          const ended = items.filter((i) => i.id === item.id || i.state === 'waiting');
          for (const i of ended) files.delete(i.id);
          // The server says the allowance is used up; otherwise the places come back.
          free = e instanceof ApiError && e.code === 'upload_limit' ? 0 : free + ended.length;
          items = items.map((i) => (ended.includes(i) ? { ...i, state: 'failed', error, retrying: false } : i));
          notify();
        } else {
          free += 1;
          const retryable = e instanceof ApiError && (e.status === 0 || e.status === 429 || e.status >= 500 || e.status === 408 || e.status === 201);
          update(item.id, { state: 'failed', error, retrying: false, retryable });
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
        if (!items.find((i) => i.id === next.id)?.retryable) files.delete(next.id);
      }
    } finally {
      running = false;
    }
  }

  return {
    get used() { return used; },
    get items() {
      return items;
    },
    get stopped() {
      return stopped;
    },
    add(list) {
      const asked = epoch;
      const looks = list.map((file) => isJpegOrPng(file));
      looking += 1;
      // Chained, so files join in the order they were added even if one batch reads faster.
      checking = checking.then(async () => {
        const kinds = await Promise.all(looks).finally(() => (looking -= 1));
        if (asked !== epoch) return;
        const added: UploadItem[] = [];
        list.forEach((file, n) => {
          const item: UploadItem = { id: nextId++, name: file.name, state: 'waiting', sent: 0, total: file.size };
          if (!kinds[n]) {
            item.state = 'failed';
            item.error = WRONG_TYPE;
          } else if (file.size > limits.maxBytes) {
            item.state = 'failed';
            item.error = `That photo is larger than ${mb()} MB.`;
          } else if (free <= 0) {
            item.state = 'failed';
            item.error = `This album allows ${limits.limit} photos per guest.`;
          } else {
            free -= 1;
            files.set(item.id, file);
          }
          added.push(item);
        });
        if (added.length === 0) return;
        if (added.some((i) => i.state === 'waiting')) stopped = null;
        items = [...items, ...added];
        notify();
        void run();
      });
    },
    retryFailed() {
      if (running || stopped) return;
      items = items.map((item) => {
        if (!item.retryable || !files.has(item.id)) return item;
        // An unacknowledged upload may already occupy the last slot on the server.
        free = Math.max(0, free - 1);
        return { ...item, state: 'waiting', sent: 0, retryable: false, error: undefined };
      });
      notify();
      void run();
    },
    setLimits(next, receipts = []) {
      if (running || looking > 0 || items.some((i) => i.state === 'waiting' || i.state === 'sending')) return false;
      used = next.limit - next.remaining;
      const confirmed = new Map(receipts.map((r) => [r.request_id, r.id]));
      items = items.map((item) => {
        if (!item.retryable) return item;
        const receiptId = confirmed.get(batchId + '-' + item.id);
        if (!receiptId) return item;
        files.delete(item.id);
        return { ...item, state: 'done', retryable: false, error: undefined, receiptId, sent: item.total };
      });
      limits = { ...next };
      free = Math.max(0, next.remaining);
      if (stopped instanceof ApiError && stopped.code === 'upload_limit') stopped = null;
      notify();
      return true;
    },
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    cancel() {
      epoch += 1;
      files.clear();
      const dropped = items.filter((i) => i.state === 'waiting');
      if (dropped.length === 0) return;
      for (const i of dropped) files.delete(i.id);
      free += dropped.length;
      items = items.filter((i) => i.state !== 'waiting');
      notify();
    },
  };
}

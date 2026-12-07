import { THUMB_BATCH_MAX } from '@photofinder/shared';
import { ApiError, type ThumbBatchFetch } from '../api';
import { clearThumbCache, type ThumbCache } from './thumbCache';

/** Batch requests in flight at once, per page. */
export const THUMB_BATCH_CONCURRENCY = 2;
/** How long wants are collected before a batch is sent. */
export const FLUSH_DELAY_MS = 20;
/** Waits before asking again for a thumbnail the server did not have; then it is left alone. */
export const ABSENT_RETRY_MS = [1000, 3000, 8000];
/** First wait after a failed batch; it doubles with each failure in a row. */
export const BACKOFF_BASE_MS = 1000;
export const BACKOFF_MAX_MS = 20_000;
/** Longest wait a server's Retry-After can ask for. */
export const RETRY_AFTER_MAX_MS = 30_000;

export interface ThumbStore {
  /** The object URL of a thumbnail already in memory, else null. */
  peek(id: number): string | null;
  /**
   * Asks for a thumbnail; `cb` gets its object URL once. Call the returned function when the tile
   * stops wanting it. `onGiveUp` is called instead, once, when the server still reports the photo
   * absent after every retry in {@link ABSENT_RETRY_MS} (straight away if that already happened);
   * the tile can then show a placeholder or fall back to the single-thumbnail URL. The store tries
   * that photo again only after `evict` or `clear`.
   */
  want(id: number, cb: (url: string) => void, onGiveUp?: () => void): () => void;
  /** Forgets these thumbnails, in memory and in the persistent cache. */
  evict(ids: Iterable<number>): void;
  /** Forgets everything, in memory and in the persistent cache, and drops pending work. */
  clear(): void;
  /** Revokes object URLs and stops timers; the persistent cache is kept. */
  dispose(): void;
}

interface Batch {
  /** Requested ids not delivered yet, in the order they were asked for. */
  pending: Set<number>;
  /** Each id's eviction epoch when the batch started; a record for an id evicted since is dropped. */
  epochs: Map<number, number>;
  ctrl: AbortController;
}

type Timer = ReturnType<typeof setTimeout>;

/** Each subscription is its own object, so the same callback can want an id twice. */
interface Sub {
  cb: (url: string) => void;
  onGiveUp?: () => void;
}

/** Runs a caller's callback; one that throws is reported and does not stop the store's own work. */
function safely(fn: () => void) {
  try {
    fn();
  } catch (e) {
    if (typeof globalThis.reportError === 'function') globalThis.reportError(e);
    else console.error(e);
  }
}

export function createThumbStore(deps: {
  fetchBatch: ThumbBatchFetch;
  cache: Promise<ThumbCache | null>;
  /** Persistent-cache key for a photo: its single-thumbnail URL. */
  key(id: number): string;
  /**
   * The session is gone (401) or refused (403): the store stops until the next `want`. Every other
   * failure (a dropped connection, `busy`, a 500, a body that is not a batch) is retried with a
   * backoff, so the screen recovers by itself.
   */
  onFatal?(e: unknown): void;
}): ThumbStore {
  const cacheReady = deps.cache.catch(() => null);
  /** The persistent cache once it has opened. Every queued id has waited for it, so batches can rely on it. */
  let persistent: ThumbCache | null = null;
  void cacheReady.then((c) => {
    persistent = c;
  });

  const mem = new Map<number, string>();
  const subs = new Map<number, Set<Sub>>();
  /** Ids being looked up in the persistent cache. */
  const looking = new Set<number>();
  /** Ids waiting for a batch, in the order they were asked for. */
  let queue: number[] = [];
  const queued = new Set<number>();
  const inflight = new Set<Batch>();
  /** Undelivered ids of in-flight batches. */
  const inBatch = new Map<number, Batch>();
  /** Retries made for ids the server reported absent, and the timer of the next one. */
  const absentTries = new Map<number, number>();
  const absentTimers = new Map<number, Timer>();

  let flushTimer: Timer | null = null;
  let backoffTimer: Timer | null = null;
  /** When the running backoff ends (`performance.now()` time). */
  let backoffUntil = 0;
  let failures = 0;
  /** Set by a fatal error; the next `want` clears it. */
  let stopped = false;
  let disposed = false;
  /** Goes up on `clear` and `dispose`, so work started before is ignored when it finishes. */
  let generation = 0;
  /**
   * Goes up for an id each time it is evicted, so a cache read or batch record that was already on
   * its way is dropped instead of bringing the evicted thumbnail back.
   */
  const epochs = new Map<number, number>();
  const epochOf = (id: number) => epochs.get(id) ?? 0;

  const tracked = (id: number) => looking.has(id) || queued.has(id) || inBatch.has(id) || absentTimers.has(id);
  /** Retries used up and none left on its way: the last retry may still be queued or in flight. */
  const gaveUp = (id: number) => (absentTries.get(id) ?? 0) >= ABSENT_RETRY_MS.length && !tracked(id);

  function lookup(id: number) {
    looking.add(id);
    const gen = generation;
    const epoch = epochOf(id);
    void cacheReady
      .then((c) => (c ? c.get(deps.key(id)) : null))
      .catch(() => null)
      .then((blob) => {
        if (gen !== generation) return;
        looking.delete(id);
        if (blob && epochOf(id) === epoch) deliver(id, blob, false);
        else if (subs.has(id)) enqueue([id]);
      });
  }

  function enqueue(ids: number[], front = false) {
    const fresh = ids.filter((id) => !queued.has(id));
    for (const id of fresh) queued.add(id);
    queue = front ? [...fresh, ...queue] : [...queue, ...fresh];
    scheduleFlush();
  }

  function scheduleFlush() {
    if (flushTimer === null && !disposed) flushTimer = setTimeout(flush, FLUSH_DELAY_MS);
  }

  function flush() {
    if (flushTimer !== null) clearTimeout(flushTimer);
    flushTimer = null;
    if (disposed || stopped || backoffTimer !== null) return;
    while (inflight.size < THUMB_BATCH_CONCURRENCY) {
      const ids: number[] = [];
      while (queue.length > 0 && ids.length < THUMB_BATCH_MAX) {
        const id = queue.shift()!;
        queued.delete(id);
        if (subs.has(id)) ids.push(id); // nobody wants it any more: drop it
      }
      if (ids.length === 0) return;
      start(ids);
    }
  }

  function start(ids: number[]) {
    const batch: Batch = {
      pending: new Set(ids),
      epochs: new Map(ids.map((id) => [id, epochOf(id)])),
      ctrl: new AbortController(),
    };
    const gen = generation;
    inflight.add(batch);
    for (const id of ids) inBatch.set(id, batch);
    const opts = persistent ? { signal: batch.ctrl.signal, noStore: true } : { signal: batch.ctrl.signal };
    deps
      .fetchBatch(
        ids,
        (id, jpeg) => {
          if (gen !== generation || !batch.pending.has(id)) return;
          received(batch, id, jpeg);
          abortIfUnwanted(batch);
        },
        opts,
      )
      .then(
        () => {
          if (gen !== generation) return;
          end(batch);
          failures = 0;
          // A batch that finished without some of its ids: treat them as absent.
          for (const id of [...batch.pending]) received(batch, id, null);
          flush();
        },
        (e: unknown) => {
          if (gen !== generation) return;
          end(batch);
          enqueue([...batch.pending], true);
          if (batch.ctrl.signal.aborted) {
            flush();
          } else if (e instanceof ApiError && (e.status === 401 || e.status === 403)) {
            if (!stopped) {
              stopped = true;
              safely(() => deps.onFatal?.(e));
            }
          } else {
            backOff(e);
          }
        },
      );
  }

  function received(batch: Batch, id: number, jpeg: Blob | null) {
    batch.pending.delete(id);
    if (inBatch.get(id) === batch) inBatch.delete(id);
    if (epochOf(id) !== batch.epochs.get(id)) {
      // Evicted while on its way: drop it and ask again for whoever still wants it.
      if (subs.has(id)) enqueue([id]);
    } else if (jpeg) {
      deliver(id, jpeg, true);
    } else {
      absent(id);
    }
  }

  function end(batch: Batch) {
    inflight.delete(batch);
    for (const id of batch.pending) if (inBatch.get(id) === batch) inBatch.delete(id);
  }

  /**
   * Waits before the next batch. A batch failing while a backoff runs was sent before it, so it is
   * the same failure (one dropped connection fails both batches): it does not count again, and it
   * can only push the end of the backoff later, never earlier.
   */
  function backOff(e: unknown) {
    const running = backoffTimer !== null;
    if (!running) failures++;
    const retryAfter = e instanceof ApiError ? e.retryAfterSecs : undefined;
    const delay =
      retryAfter != null
        ? Math.min(retryAfter * 1000, RETRY_AFTER_MAX_MS) * (1 + 0.25 * Math.random())
        : Math.min(BACKOFF_MAX_MS, BACKOFF_BASE_MS * 2 ** (failures - 1)) * (0.5 + 0.5 * Math.random());
    const until = performance.now() + delay;
    if (running && until <= backoffUntil) return;
    if (backoffTimer !== null) clearTimeout(backoffTimer);
    backoffUntil = until;
    backoffTimer = setTimeout(() => {
      backoffTimer = null;
      flush();
    }, delay);
  }

  /** Aborts a batch once none of its undelivered ids has a subscriber. */
  function abortIfUnwanted(batch: Batch) {
    if (batch.pending.size === 0 || batch.ctrl.signal.aborted) return;
    for (const id of batch.pending) if (subs.has(id)) return;
    batch.ctrl.abort();
  }

  function deliver(id: number, jpeg: Blob, store: boolean) {
    let url = mem.get(id);
    if (url === undefined) {
      url = URL.createObjectURL(jpeg);
      mem.set(id, url);
    }
    forgetRetries(id);
    if (store) persistent?.put(deps.key(id), jpeg);
    const waiting = subs.get(id);
    subs.delete(id);
    if (waiting) for (const sub of waiting) safely(() => sub.cb(url));
  }

  function absent(id: number) {
    const tries = absentTries.get(id) ?? 0;
    const waiting = subs.get(id);
    if (!waiting) return;
    if (tries >= ABSENT_RETRY_MS.length) {
      subs.delete(id);
      for (const sub of waiting) if (sub.onGiveUp) safely(sub.onGiveUp);
      return;
    }
    absentTries.set(id, tries + 1);
    absentTimers.set(
      id,
      setTimeout(() => {
        absentTimers.delete(id);
        if (subs.has(id)) enqueue([id]);
      }, ABSENT_RETRY_MS[tries]),
    );
  }

  function forgetRetries(id: number) {
    absentTries.delete(id);
    const timer = absentTimers.get(id);
    if (timer !== undefined) clearTimeout(timer);
    absentTimers.delete(id);
  }

  /** Revokes and forgets these ids in memory and in the persistent cache. */
  function forget(ids: number[]) {
    for (const id of ids) {
      epochs.set(id, epochOf(id) + 1);
      const url = mem.get(id);
      if (url !== undefined) URL.revokeObjectURL(url);
      mem.delete(id);
      forgetRetries(id);
    }
    const keys = ids.map(deps.key);
    if (keys.length > 0) void cacheReady.then((c) => c?.delete(keys));
  }

  /** Revokes every URL, stops every timer and abandons in-flight work. */
  function reset() {
    generation++;
    for (const url of mem.values()) URL.revokeObjectURL(url);
    mem.clear();
    for (const timer of absentTimers.values()) clearTimeout(timer);
    absentTimers.clear();
    absentTries.clear();
    epochs.clear();
    for (const batch of inflight) batch.ctrl.abort();
    inflight.clear();
    inBatch.clear();
    subs.clear();
    looking.clear();
    queue = [];
    queued.clear();
    if (flushTimer !== null) clearTimeout(flushTimer);
    if (backoffTimer !== null) clearTimeout(backoffTimer);
    flushTimer = backoffTimer = null;
    failures = 0;
    stopped = false;
  }

  return {
    peek: (id) => mem.get(id) ?? null,

    want(id, cb, onGiveUp) {
      const url = mem.get(id);
      if (url !== undefined) {
        cb(url);
        return () => {};
      }
      if (disposed) return () => {};
      if (gaveUp(id)) {
        onGiveUp?.();
        return () => {};
      }
      let set = subs.get(id);
      if (!set) {
        set = new Set();
        subs.set(id, set);
        if (!tracked(id)) lookup(id);
      }
      const sub: Sub = { cb, onGiveUp };
      set.add(sub);
      if (stopped) {
        stopped = false;
        scheduleFlush();
      }
      const mine = set;
      return () => {
        if (!mine.delete(sub) || mine.size > 0 || subs.get(id) !== mine) return;
        subs.delete(id);
        const batch = inBatch.get(id);
        if (batch) abortIfUnwanted(batch);
      };
    },

    evict(ids) {
      const list = [...ids];
      forget(list);
      // Anyone still waiting on one of them gets it asked for again.
      for (const id of list) if (subs.has(id) && !tracked(id)) enqueue([id]);
    },

    clear() {
      forget([...new Set([...mem.keys(), ...absentTries.keys()])]);
      reset();
      void clearThumbCache();
    },

    dispose() {
      disposed = true;
      reset();
    },
  };
}

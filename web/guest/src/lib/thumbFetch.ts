import { ApiError, toError, type ThumbBatchFetch } from '../api';
import { BadBatchError, ThumbParser } from './thumbWire';

/**
 * A batch that receives no bytes for this long (waiting for the answer, or between two chunks of
 * it) is abandoned as a dropped connection, so a stalled link frees its slot and is retried.
 */
export const BATCH_STALL_MS = 30_000;

/** `GET {base}/thumbs?ids=…` (plus `&v=<rev()>` when it is above 0), reporting each thumbnail as its bytes arrive. */
export function httpThumbBatch(base: string, rev: () => number): ThumbBatchFetch {
  return async (ids, onThumb, opts = {}) => {
    const { signal, noStore } = opts;
    const v = rev();
    const url = `${base}/thumbs?ids=${ids.join(',')}${v > 0 ? `&v=${v}` : ''}`;

    // The request's own controller: the caller's abort and a stall both end it.
    const ctrl = new AbortController();
    const passAbort = () => ctrl.abort(signal?.reason);
    if (signal?.aborted) passAbort();
    else signal?.addEventListener('abort', passAbort);
    let stallTimer: ReturnType<typeof setTimeout> | undefined;
    let stalled: () => void = () => {};
    const stall = new Promise<never>((_, reject) => {
      stalled = () => reject(new ApiError(0, 'network', 'thumbnail batch stalled'));
    });
    stall.catch(() => {});
    /** Bytes arrived (or the request started): the stall clock starts again. */
    const alive = () => {
      clearTimeout(stallTimer);
      stallTimer = setTimeout(() => {
        stalled();
        ctrl.abort();
      }, BATCH_STALL_MS);
    };
    /** Runs one wait of the request; a failure is a dropped connection unless the caller aborted. */
    const step = async <T>(op: () => Promise<T>): Promise<T> => {
      try {
        return await Promise.race([op(), stall]);
      } catch (e) {
        if (signal?.aborted || e instanceof ApiError) throw e;
        throw new ApiError(0, 'network', 'network error');
      }
    };

    try {
      alive();
      const res = await step(() =>
        fetch(url, { credentials: 'same-origin', signal: ctrl.signal, cache: noStore ? 'no-store' : 'default' }),
      );
      if (!res.ok) throw await step(() => toError(res));

      const parser = new ThumbParser((id, bytes) =>
        onThumb(id, bytes ? new Blob([bytes as Uint8Array<ArrayBuffer>], { type: 'image/jpeg' }) : null),
      );
      // A body that is not a batch (a portal or proxy page answering 200) is an ApiError like any
      // other refusal; anything else `push` throws comes from `onThumb` and is passed on as it is.
      const push = (chunk: Uint8Array) => {
        try {
          parser.push(chunk);
        } catch (e) {
          if (e instanceof BadBatchError) throw new ApiError(res.status, 'bad_batch', e.message);
          throw e;
        }
      };
      if (res.body) {
        const reader = res.body.getReader();
        for (;;) {
          try {
            const chunk = await step(() => reader.read());
            if (chunk.done) break;
            alive();
            push(chunk.value);
          } catch (e) {
            // Release the connection instead of leaving the rest of the body unread.
            reader.cancel().catch(() => {});
            throw e;
          }
        }
      } else {
        push(new Uint8Array(await step(() => res.arrayBuffer())));
      }
      if (!parser.done) throw new ApiError(0, 'network', 'thumbnail batch ended early');
    } finally {
      clearTimeout(stallTimer);
      signal?.removeEventListener('abort', passAbort);
    }
  };
}

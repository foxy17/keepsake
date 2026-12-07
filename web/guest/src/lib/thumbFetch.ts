import { ApiError, toError, type ThumbBatchFetch } from '../api';
import { BadBatchError, ThumbParser } from './thumbWire';

/** `GET {base}/thumbs?ids=…` (plus `&v=<rev()>` when it is above 0), reporting each thumbnail as its bytes arrive. */
export function httpThumbBatch(base: string, rev: () => number): ThumbBatchFetch {
  return async (ids, onThumb, opts = {}) => {
    const { signal, noStore } = opts;
    const v = rev();
    const url = `${base}/thumbs?ids=${ids.join(',')}${v > 0 ? `&v=${v}` : ''}`;
    let res: Response;
    try {
      res = await fetch(url, { credentials: 'same-origin', signal, cache: noStore ? 'no-store' : 'default' });
    } catch (e) {
      if (signal?.aborted) throw e;
      throw new ApiError(0, 'network', 'network error');
    }
    if (!res.ok) throw await toError(res);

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
        const chunk = await read(() => reader.read(), signal);
        if (chunk.done) break;
        try {
          push(chunk.value);
        } catch (e) {
          // Release the connection instead of leaving the rest of the body unread.
          reader.cancel().catch(() => {});
          throw e;
        }
      }
    } else {
      push(new Uint8Array(await read(() => res.arrayBuffer(), signal)));
    }
    if (!parser.done) throw new ApiError(0, 'network', 'thumbnail batch ended early');
  };
}

/** Runs a body read; a failure is a dropped connection unless the caller aborted. */
async function read<T>(op: () => Promise<T>, signal?: AbortSignal): Promise<T> {
  try {
    return await op();
  } catch (e) {
    if (signal?.aborted) throw e;
    throw new ApiError(0, 'network', 'network error');
  }
}

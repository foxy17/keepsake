import { ApiError, toError, type ThumbBatchFetch } from '../api';
import { ThumbParser } from './thumbWire';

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
    if (res.body) {
      const reader = res.body.getReader();
      for (;;) {
        const chunk = await read(() => reader.read(), signal);
        if (chunk.done) break;
        parser.push(chunk.value);
      }
    } else {
      parser.push(new Uint8Array(await read(() => res.arrayBuffer(), signal)));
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

import { THUMB_BATCH_MAGIC } from '@photofinder/shared';

/** The body does not start with the batch magic: something other than the gallery answered. */
export class BadBatchError extends Error {
  constructor() {
    super('not a thumbnail batch');
    this.name = 'BadBatchError';
  }
}

const HEADER_LEN = 6; // magic (4) + count (u16)
const RECORD_HEADER_LEN = 12; // id (u64) + length (u32)

/**
 * Reads a thumbnail batch body as it streams in: `KST1`, `count` as u16 big-endian, then
 * `count` records of photo id (u64 big-endian), length (u32 big-endian, 0 meaning "not
 * available") and that many JPEG bytes. Pieces may split anywhere.
 */
export class ThumbParser {
  /** Bytes of the header or record header being read. */
  private head = new Uint8Array(RECORD_HEADER_LEN);
  private headLen = 0;
  /** Records announced by the header; -1 until it has been read. */
  private count = -1;
  private delivered = 0;
  /** The record whose bytes are being read. */
  private record: { id: number; bytes: Uint8Array; filled: number } | null = null;

  constructor(private readonly onThumb: (id: number, jpeg: Uint8Array | null) => void) {}

  /** True once the header and all `count` records have been delivered. */
  get done(): boolean {
    return this.count >= 0 && this.delivered === this.count;
  }

  /** Feed the next piece of the body. Throws {@link BadBatchError} on a wrong magic. */
  push(chunk: Uint8Array): void {
    let at = 0;
    while (at < chunk.length && !this.done) {
      if (this.count < 0) {
        at = this.fillHead(chunk, at, HEADER_LEN);
        if (this.headLen < HEADER_LEN) return;
        for (let i = 0; i < 4; i++) {
          if (this.head[i] !== THUMB_BATCH_MAGIC.charCodeAt(i)) throw new BadBatchError();
        }
        this.count = new DataView(this.head.buffer).getUint16(4);
        this.headLen = 0;
      } else if (!this.record) {
        at = this.fillHead(chunk, at, RECORD_HEADER_LEN);
        if (this.headLen < RECORD_HEADER_LEN) return;
        const view = new DataView(this.head.buffer);
        const id = view.getUint32(0) * 2 ** 32 + view.getUint32(4);
        const len = view.getUint32(8);
        this.headLen = 0;
        if (len === 0) this.deliver(id, null);
        else this.record = { id, bytes: new Uint8Array(len), filled: 0 };
      } else {
        const r = this.record;
        const take = Math.min(r.bytes.length - r.filled, chunk.length - at);
        r.bytes.set(chunk.subarray(at, at + take), r.filled);
        r.filled += take;
        at += take;
        if (r.filled === r.bytes.length) {
          this.record = null;
          this.deliver(r.id, r.bytes);
        }
      }
    }
  }

  /** Copies bytes into `head` until it holds `want` of them; returns the new position in `chunk`. */
  private fillHead(chunk: Uint8Array, at: number, want: number): number {
    const take = Math.min(want - this.headLen, chunk.length - at);
    this.head.set(chunk.subarray(at, at + take), this.headLen);
    this.headLen += take;
    return at + take;
  }

  private deliver(id: number, jpeg: Uint8Array | null) {
    this.delivered++;
    this.onThumb(id, jpeg);
  }
}

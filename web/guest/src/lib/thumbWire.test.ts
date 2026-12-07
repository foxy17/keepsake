import { BadBatchError, ThumbParser } from './thumbWire';

/** A batch body: `KST1`, count (u16 BE), then id (u64 BE), length (u32 BE) and bytes per record. */
function batchBody(records: [number, number[] | null][], magic = 'KST1'): Uint8Array {
  const size = 6 + records.reduce((n, [, bytes]) => n + 12 + (bytes?.length ?? 0), 0);
  const out = new Uint8Array(size);
  const view = new DataView(out.buffer);
  for (let i = 0; i < 4; i++) out[i] = magic.charCodeAt(i);
  view.setUint16(4, records.length);
  let at = 6;
  for (const [id, bytes] of records) {
    view.setUint32(at, Math.floor(id / 2 ** 32));
    view.setUint32(at + 4, id % 2 ** 32);
    view.setUint32(at + 8, bytes?.length ?? 0);
    at += 12;
    if (bytes) {
      out.set(bytes, at);
      at += bytes.length;
    }
  }
  return out;
}

function collect() {
  const got: [number, number[] | null][] = [];
  const parser = new ThumbParser((id, jpeg) => got.push([id, jpeg ? [...jpeg] : null]));
  return { got, parser };
}

describe('ThumbParser', () => {
  const records: [number, number[] | null][] = [
    [7, [1, 2, 3]],
    [9, [4, 5]],
  ];

  it('parses a two-record body fed whole', () => {
    const { got, parser } = collect();
    expect(parser.done).toBe(false);
    parser.push(batchBody(records));
    expect(got).toEqual(records);
    expect(parser.done).toBe(true);
  });

  it('parses a body fed one byte at a time', () => {
    const { got, parser } = collect();
    for (const byte of batchBody(records)) parser.push(Uint8Array.of(byte));
    expect(got).toEqual(records);
    expect(parser.done).toBe(true);
  });

  it('reports an absent record as null', () => {
    const { got, parser } = collect();
    parser.push(batchBody([[3, null], [4, [9]]]));
    expect(got).toEqual([
      [3, null],
      [4, [9]],
    ]);
    expect(parser.done).toBe(true);
  });

  it('reads an id above 2^32', () => {
    const { got, parser } = collect();
    parser.push(batchBody([[2 ** 32 + 5, [1]]]));
    expect(got).toEqual([[2 ** 32 + 5, [1]]]);
  });

  it('is not done after a truncated body', () => {
    const { got, parser } = collect();
    const body = batchBody(records);
    parser.push(body.subarray(0, body.length - 1));
    expect(got).toEqual([records[0]]);
    expect(parser.done).toBe(false);
  });

  it('is done straight after the header of an empty batch', () => {
    const { parser } = collect();
    parser.push(batchBody([]));
    expect(parser.done).toBe(true);
  });

  it('throws on a wrong magic', () => {
    const { parser } = collect();
    expect(() => parser.push(batchBody(records, 'HTML'))).toThrow(BadBatchError);
  });
});

import { describe, expect, it } from 'vitest';
import { formatAgo, formatEta, formatMB, formatRate, formatTime, plural } from './format';

describe('formatRate', () => {
  it('uses MB/s at a megabyte and above', () => {
    expect(formatRate(1_500_000)).toBe('1.5 MB/s');
  });
  it('uses KB/s below a megabyte', () => {
    expect(formatRate(900)).toBe('0.9 KB/s');
    expect(formatRate(0)).toBe('0 KB/s');
  });
});

describe('formatEta', () => {
  it('minutes and seconds', () => {
    expect(formatEta(125)).toBe('2 min 5 s');
    expect(formatEta(120)).toBe('2 min');
  });
  it('seconds only', () => {
    expect(formatEta(40)).toBe('40 s');
  });
  it('hours and minutes', () => {
    expect(formatEta(3_725)).toBe('1 h 2 min');
  });
});

describe('formatTime', () => {
  it('formats unix seconds as a readable local time', () => {
    const out = formatTime(1_765_000_000);
    expect(out).toMatch(/\d/);
    expect(out).toContain(String(new Date(1_765_000_000 * 1000).getDate()));
  });
});

describe('formatAgo', () => {
  it('is relative to now', () => {
    expect(formatAgo(1000, 1002)).toBe('just now');
    expect(formatAgo(1000, 1012)).toBe('12 s ago');
    expect(formatAgo(1000, 1000 + 180)).toBe('3 min ago');
    expect(formatAgo(1000, 1000 + 7_200)).toBe('2 h ago');
  });
});

describe('formatMB and plural', () => {
  it('rounds bytes to whole megabytes', () => {
    expect(formatMB(260_665_334)).toBe('261');
  });
  it('pluralizes', () => {
    expect(plural(1, 'photo')).toBe('1 photo');
    expect(plural(3, 'photo')).toBe('3 photos');
  });
});

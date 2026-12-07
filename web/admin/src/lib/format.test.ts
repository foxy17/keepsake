import { describe, expect, it } from 'vitest';
import { closesIn, formatAgo, formatEta, formatMB, formatRate, formatTime, fromLocalInput, plural, toLocalInput } from './format';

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

describe('toLocalInput and fromLocalInput', () => {
  it('round-trip a time to the minute', () => {
    const t = 1_796_678_695;
    const value = toLocalInput(t);
    expect(value).toMatch(/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}$/);
    expect(fromLocalInput(value)).toBe(Math.floor(t / 60) * 60);
  });
  it('reads the value in the browser time zone', () => {
    expect(fromLocalInput('2027-06-01T18:30')).toBe(new Date(2027, 5, 1, 18, 30).getTime() / 1000);
    expect(toLocalInput(new Date(2027, 0, 2, 3, 4).getTime() / 1000)).toBe('2027-01-02T03:04');
  });
  it('maps null and empty to each other, and refuses nonsense', () => {
    expect(toLocalInput(null)).toBe('');
    expect(fromLocalInput('')).toBeNull();
    expect(fromLocalInput('next tuesday')).toBeNull();
    expect(fromLocalInput('2027-13-45T99:99')).toBeNull();
  });
});

describe('fromLocalInput and years', () => {
  it('refuses years before 1970 instead of mapping 0 to 99 into the 1900s', () => {
    expect(fromLocalInput('0099-06-01T12:00')).toBeNull();
    expect(fromLocalInput('1969-12-31T23:59')).toBeNull();
    expect(fromLocalInput('1970-01-02T00:00')).toBe(new Date(1970, 0, 2).getTime() / 1000);
  });
  it('refuses a year that is still being typed', () => {
    // Some browsers fire `change` per keystroke while the year goes 0002, 0020, 0202, 2027.
    for (const partial of ['0002', '0020', '0202']) {
      expect(fromLocalInput(`${partial}-06-01T12:00`)).toBeNull();
    }
    expect(fromLocalInput('2027-06-01T12:00')).toBe(new Date(2027, 5, 1, 12).getTime() / 1000);
  });
});

describe('closesIn', () => {
  const now = 1_800_000_000;
  it('counts down in days, hours, then under an hour', () => {
    expect(closesIn(now + 3 * 86_400 + 3_600, now)).toBe('Closes in 3 days');
    expect(closesIn(now + 5.5 * 3_600, now)).toBe('Closes in 5 hours');
    expect(closesIn(now + 20 * 60, now)).toBe('Closes in under an hour');
    expect(closesIn(now + 86_400 + 60, now)).toBe('Closes in 1 day');
    expect(closesIn(now + 3_600, now)).toBe('Closes in 1 hour');
  });
  it('is closed once the time is reached', () => {
    expect(closesIn(now - 1, now)).toBe('Closed');
    expect(closesIn(now, now)).toBe('Closed');
  });
  it('is null without an expiry', () => {
    expect(closesIn(null, now)).toBeNull();
  });
});

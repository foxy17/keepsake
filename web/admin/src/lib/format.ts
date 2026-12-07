/** Bytes per second as KB/s or MB/s (decimal units, one decimal place). */
export function formatRate(bytesPerSec: number): string {
  if (bytesPerSec <= 0) return '0 KB/s';
  if (bytesPerSec >= 1_000_000) return `${(bytesPerSec / 1_000_000).toFixed(1)} MB/s`;
  return `${(bytesPerSec / 1_000).toFixed(1)} KB/s`;
}

/** A duration such as `40 s`, `2 min 5 s` or `1 h 2 min`. */
export function formatEta(secs: number): string {
  const s = Math.max(0, Math.round(secs));
  if (s < 60) return `${s} s`;
  if (s < 3600) {
    const rest = s % 60;
    return rest ? `${Math.floor(s / 60)} min ${rest} s` : `${Math.floor(s / 60)} min`;
  }
  const mins = Math.floor((s % 3600) / 60);
  return mins ? `${Math.floor(s / 3600)} h ${mins} min` : `${Math.floor(s / 3600)} h`;
}

/** Unix seconds as a short local date and time, e.g. `6 Dec, 14:05`. */
export function formatTime(unixSecs: number): string {
  return new Date(unixSecs * 1000).toLocaleString(undefined, {
    day: 'numeric',
    month: 'short',
    hour: '2-digit',
    minute: '2-digit',
  });
}

/** How long ago `unixSecs` was, relative to `nowSecs`. */
export function formatAgo(unixSecs: number, nowSecs: number = Date.now() / 1000): string {
  const d = Math.max(0, Math.floor(nowSecs - unixSecs));
  if (d < 5) return 'just now';
  if (d < 60) return `${d} s ago`;
  if (d < 3600) return `${Math.floor(d / 60)} min ago`;
  if (d < 86_400) return `${Math.floor(d / 3600)} h ago`;
  return formatTime(unixSecs);
}

/** Bytes as whole decimal megabytes (no unit). */
export function formatMB(bytes: number): string {
  return String(Math.round(bytes / 1_000_000));
}

/** `1 photo`, `3 photos`. */
export function plural(n: number, word: string, many = `${word}s`): string {
  return `${n.toLocaleString('en')} ${n === 1 ? word : many}`;
}

const pad2 = (n: number) => String(n).padStart(2, '0');

/** Unix seconds to the value of an <input type="datetime-local"> in the browser's time zone, '' for null. */
export function toLocalInput(secs: number | null): string {
  if (secs === null) return '';
  const d = new Date(secs * 1000);
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}T${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
}

/** The reverse; null for '' or an unparsable value. */
export function fromLocalInput(value: string): number | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})(?::(\d{2})(?:\.\d+)?)?$/.exec(value.trim());
  if (!m) return null;
  const [y, mo, d, h, mi, s] = m.slice(1).map((v) => Number(v ?? 0));
  // Also refuses a year still being typed (0002, 0202) in browsers that fire `change` per key.
  if (y < 1970) return null;
  const daysInMonth = new Date(y, mo, 0).getDate();
  if (mo < 1 || mo > 12 || d < 1 || d > daysInMonth || h > 23 || mi > 59 || s > 59) return null;
  // `setFullYear`, because the `Date` constructor reads years 0 to 99 as 1900 to 1999. A time
  // inside a daylight-saving gap moves forward, as the browser's own picker does.
  const date = new Date(2000, 0, 1);
  date.setFullYear(y, mo - 1, d);
  date.setHours(h, mi, s, 0);
  return Math.floor(date.getTime() / 1000);
}

/** "Closes in 3 days", "Closes in 5 hours", "Closes in under an hour", "Closed"; null when there is no expiry. */
export function closesIn(expiresAt: number | null, nowSecs: number): string | null {
  if (expiresAt === null) return null;
  const left = expiresAt - nowSecs;
  // The server treats the link as closed from `expires_at` on.
  if (left <= 0) return 'Closed';
  if (left < 3_600) return 'Closes in under an hour';
  if (left < 86_400) return `Closes in ${plural(Math.floor(left / 3_600), 'hour')}`;
  return `Closes in ${plural(Math.floor(left / 86_400), 'day')}`;
}

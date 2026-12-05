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

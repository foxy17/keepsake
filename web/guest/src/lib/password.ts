/** The password from an invite link fragment (`#pw=<password>`), or null when absent or empty. */
export function passwordFromHash(hash: string): string | null {
  for (const part of hash.replace(/^#/, '').split('&')) {
    if (!part.startsWith('pw=')) continue;
    const raw = part.slice(3);
    let value: string;
    try {
      value = decodeURIComponent(raw);
    } catch {
      value = raw;
    }
    return value === '' ? null : value;
  }
  return null;
}

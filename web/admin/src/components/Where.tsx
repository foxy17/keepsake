/** A table's "Where" cell content: the location when known, else the IP address (muted), on one line. */
export function Where({ country, ip }: { country: string | null; ip?: string | null }) {
  if (country) return <span title={ip ?? undefined}>{country}</span>;
  if (ip) return <span class="muted">{ip}</span>;
  return <span class="muted">—</span>;
}

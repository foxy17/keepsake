/** A guest's phone and email on one line; empty when they gave neither. */
export function contactLine(who: { phone: string | null; email: string | null }): string {
  return [who.phone, who.email].filter(Boolean).join(' · ');
}

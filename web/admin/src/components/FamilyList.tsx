import type { EventAdmin, FamilySummary, PersonSummary } from '@photofinder/shared';

export interface FamilyListProps {
  event: EventAdmin;
  families: FamilySummary[];
  /** Every person of the event (for the members' names and faces). */
  people: PersonSummary[];
  /** A family changed; the panel reloads its list. */
  onChange: () => void;
}

/** Suggested families to accept or dismiss, and accepted ones to name. Not built yet. */
export function FamilyList(_props: FamilyListProps) {
  return null;
}

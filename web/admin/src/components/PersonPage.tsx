import type { EventAdmin, PersonSummary } from '@photofinder/shared';

export interface PersonPageProps {
  event: EventAdmin;
  person: PersonSummary;
  /** Every person of the event (for "Together with…" and moving faces to someone else). */
  people: PersonSummary[];
  /** Back to the grid of people. */
  onBack: () => void;
  /** The person or the people changed; the panel reloads its list. */
  onChange: () => void;
}

/** One person: name, hide, couple, their photos with filters, and their faces. Not built yet. */
export function PersonPage(_props: PersonPageProps) {
  return null;
}

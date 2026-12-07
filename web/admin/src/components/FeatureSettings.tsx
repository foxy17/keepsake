import type { EventAdmin, EventPatch } from '@photofinder/shared';
import type { SaveFeedback } from './EventSettings';

/** Saves a patch and shows the outcome beside the control `key`; the same shape as in `EventSettings`. */
type Patch = (p: EventPatch, key: string, ok: string) => Promise<boolean>;

export interface FeatureSettingsProps {
  event: EventAdmin;
  patch: Patch;
  fb: SaveFeedback | null;
}

/** The event's settings for expiry, uploads, photo cleanup and people. Not built yet. */
export function FeatureSettings(_props: FeatureSettingsProps) {
  return null;
}

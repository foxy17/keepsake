import type { EventAdmin } from '@photofinder/shared';

export interface UploadsPanelProps {
  event: EventAdmin;
  /** The event changed (its `pending_uploads` count after a decision). */
  onChange: (ev: EventAdmin) => void;
}

/** The event page's Uploads tab: guests' photos waiting for approval. Not built yet. */
export function UploadsPanel(_props: UploadsPanelProps) {
  return null;
}

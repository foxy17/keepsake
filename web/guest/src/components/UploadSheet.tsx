import type { GuestApi } from '../api';
import type { SessionErrorHandler } from '../app';

export interface UploadSheetProps {
  api: GuestApi;
  onClose: () => void;
  /** Errors every session route can return (as in the gallery); true when it was dealt with. */
  onSessionError: SessionErrorHandler;
}

/** The sheet where a guest picks photos to add to the album and watches them upload. Not built yet. */
export function UploadSheet(_props: UploadSheetProps) {
  return null;
}

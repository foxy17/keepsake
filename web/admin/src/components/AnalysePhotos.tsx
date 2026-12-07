import type { EventAdmin } from '@photofinder/shared';

export interface AnalysePhotosProps {
  event: EventAdmin;
  /** The analysis ran to the end (the caller reloads the event). */
  onFinished: () => void;
}

/** Analyses the photos indexed before the analysis stage existed, with progress. Not built yet. */
export function AnalysePhotos(_props: AnalysePhotosProps) {
  return null;
}

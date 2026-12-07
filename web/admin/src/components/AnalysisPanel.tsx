import type { EventAdmin } from '@photofinder/shared';

export interface AnalysisPanelProps {
  event: EventAdmin;
  photoId: number;
  onClose: () => void;
}

/** What the analysis found in one photo: faces, eyes, scores and its burst. Not built yet. */
export function AnalysisPanel(_props: AnalysisPanelProps) {
  return null;
}

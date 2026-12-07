export interface SimilarStackProps {
  /** Other frames of the burst behind this tile. */
  count: number;
  /** The burst is opened in place. */
  open: boolean;
  onToggle: () => void;
}

/** The "+N similar" control on a collapsed burst's tile, which opens it in place. Not built yet. */
export function SimilarStack(_props: SimilarStackProps) {
  return null;
}

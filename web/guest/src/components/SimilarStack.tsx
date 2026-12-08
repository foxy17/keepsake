import './SimilarStack.css';

export interface SimilarStackProps {
  /** Other frames of the burst behind this tile. */
  count: number;
  /** The burst is opened in place. */
  open: boolean;
  /** The tile's own name, e.g. "Photo 3": screen readers hear which photo's burst this opens. */
  label: string;
  onToggle: () => void;
}

/** The "+N similar" control on a collapsed burst's tile, which opens it in place. */
export function SimilarStack({ count, open, label, onToggle }: SimilarStackProps) {
  const name = open ? `Hide similar photos to ${label}` : `Show ${count} similar ${count === 1 ? 'photo' : 'photos'} to ${label}`;
  return (
    <button type="button" class="similar-stack" data-testid="similar-stack" aria-label={name} aria-expanded={open} onClick={onToggle}>
      {open ? 'Show fewer' : `+${count} similar`}
    </button>
  );
}

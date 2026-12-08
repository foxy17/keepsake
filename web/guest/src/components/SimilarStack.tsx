import './SimilarStack.css';

export interface SimilarStackProps {
  /** Other frames of the burst behind this tile. */
  count: number;
  /** The burst is opened in place. */
  open: boolean;
  onToggle: () => void;
}

/** The "+N similar" control on a collapsed burst's tile, which opens it in place. */
export function SimilarStack({ count, open, onToggle }: SimilarStackProps) {
  return (
    <button type="button" class="similar-stack" data-testid="similar-stack" aria-expanded={open} onClick={onToggle}>
      {open ? 'Show fewer' : `+${count} similar`}
    </button>
  );
}

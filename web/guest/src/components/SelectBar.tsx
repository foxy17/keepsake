import { Icon } from '@photofinder/shared/navigation';

interface Props {
  count: number;
  busy: boolean;
  onSelectAll(): void;
  onDownload(): void;
  onCancel?: () => void;
}

export function SelectBar({ count, busy, onSelectAll, onDownload, onCancel }: Props) {
  return (
    <div class="selectbar" role="toolbar" aria-label="Selection">
      <div class="selectbar-row">
        <span class="selectbar-count" data-testid="selected-count" aria-live="polite">
          {count === 0 ? 'Tap photos to select' : `${count} selected`}
        </span>
        <button type="button" class="link-btn" data-testid="select-all" onClick={onSelectAll} disabled={busy}>
          Select all
        </button>
      </div>
      {onCancel && <button type="button" class="btn btn-ghost" data-testid="select-toggle" aria-pressed="true" onClick={onCancel}>Cancel</button>}
      <button
        type="button"
        class="btn btn-primary btn-block"
        data-testid="download-selected"
        aria-label={`Download selected (${count})`}
        onClick={onDownload}
        disabled={count === 0}
      >
        {onCancel ? <><Icon name="download" />Download</> : `Download selected (${count})`}
      </button>
    </div>
  );
}

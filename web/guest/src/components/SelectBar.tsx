interface Props {
  count: number;
  busy: boolean;
  onSelectAll(): void;
  onDownload(): void;
}

export function SelectBar({ count, busy, onSelectAll, onDownload }: Props) {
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
      <button
        type="button"
        class="btn btn-primary btn-block"
        data-testid="download-selected"
        onClick={onDownload}
        disabled={count === 0}
      >
        {`Download selected (${count})`}
      </button>
    </div>
  );
}

import { DownloadHelp } from './DownloadHelp';
import type { GuestApi } from '../api';
import { Icon } from '@photofinder/shared/navigation';

interface Props {
  ids: number[];
  downloadSize: GuestApi['downloadSize'];
  busy: boolean;
  onSelectAll(): void;
  onDownload(): void;
  compact: boolean;
}

export function SelectBar({ ids, downloadSize, busy, onSelectAll, onDownload, compact }: Props) {
  const count = ids.length;
  return (
    <div class="selectbar" role="toolbar" aria-label="Selection">
      <div class="selectbar-row">
        <span class="selectbar-count" data-testid="selected-count" aria-live="polite">
          {count === 0 ? 'Tap photos to select' : `${count} selected`}
        </span>
        {count > 0 && <DownloadHelp zip ids={ids} estimate={downloadSize} />}
        {!compact && <button type="button" class="link-btn" data-testid="select-all" onClick={onSelectAll} disabled={busy}>
          Select all
        </button>}
      </div>
      <button
        type="button"
        class="btn btn-primary btn-block"
        data-testid="download-selected"
        aria-label={`Download selected (${count})`}
        onClick={onDownload}
        disabled={count === 0}
      >
        {compact ? <><Icon name="download" />Download</> : `Download selected (${count})`}
      </button>
    </div>
  );
}

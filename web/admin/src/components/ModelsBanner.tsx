import { APP_NAME, type ModelsStatus } from '@photofinder/shared';
import { useContext } from 'preact/hooks';
import { ModelsContext } from '../api';
import { formatMB } from '../lib/format';

/** The banner text for a models status, or null when nothing should show. */
export function modelsText(m: ModelsStatus): string | null {
  switch (m.state) {
    case 'gallery_only':
      return 'Gallery-only mode · Selfie search and photo processing are off.';
    case 'ready':
      return null;
    case 'loading':
      return 'Preparing face recognition. You can set up events while you wait.';
    case 'error':
      return m.error || "Face recognition couldn't be started.";
    default: {
      const done = m.files.reduce((n, f) => n + f.done, 0);
      const total = m.files.reduce((n, f) => n + f.total, 0);
      return total > 0
        ? `Downloading face recognition files… ${formatMB(done)} / ${formatMB(total)} MB`
        : 'Downloading face recognition files…';
    }
  }
}

/** The secondary line under the banner text, or null when the main text says enough. */
export function modelsHint(m: ModelsStatus): string | null {
  switch (m.state) {
    case 'gallery_only':
      return 'Share person or family links, or allow All photos. Index new photos on your processing computer.';
    case 'error':
      return `Check the internet connection, then close ${APP_NAME} and start it again to try again.`;
    case 'downloading':
    case 'missing':
      return 'This download happens once. You can set up events while you wait.';
    default:
      return null;
  }
}

/** Startup banner: the one-time download with byte progress, then preparing; hidden when ready. */
export function ModelsBanner() {
  const m = useContext(ModelsContext);
  if (!m) return null;
  const text = modelsText(m);
  if (!text) return null;
  const hint = modelsHint(m);
  const done = m.files.reduce((n, f) => n + f.done, 0);
  const total = m.files.reduce((n, f) => n + f.total, 0);
  const downloading = (m.state === 'downloading' || m.state === 'missing') && total > 0;
  return (
    <div class={m.state === 'error' ? 'banner error' : 'banner'} data-testid="models-banner" role="status">
      <div class="banner-inner">
        <strong>{text}</strong>
        {hint && <span class="muted small">{hint}</span>}
        {downloading && (
          <div
            class="progress slim"
            role="progressbar"
            aria-label="Downloading face recognition files"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={Math.round((done / total) * 100)}
          >
            <div style={{ width: `${(done / total) * 100}%` }} />
          </div>
        )}
      </div>
    </div>
  );
}

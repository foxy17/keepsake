import { APP_NAME, type ModelsStatus } from '@photofinder/shared';
import { useContext } from 'preact/hooks';
import { ModelsContext } from '../api';
import { formatMB } from '../lib/format';

/** The banner text for a models status, or null when nothing should show. */
export function modelsText(m: ModelsStatus): string | null {
  switch (m.state) {
    case 'ready':
      return null;
    case 'loading':
      return 'Loading face models…';
    case 'error':
      return m.error || "The face models couldn't be loaded.";
    default: {
      const done = m.files.reduce((n, f) => n + f.done, 0);
      const total = m.files.reduce((n, f) => n + f.total, 0);
      return total > 0 ? `Downloading face models… ${formatMB(done)} / ${formatMB(total)} MB` : 'Downloading face models…';
    }
  }
}

/** First-run banner: download progress, then loading; hidden when ready. */
export function ModelsBanner() {
  const m = useContext(ModelsContext);
  if (!m) return null;
  const text = modelsText(m);
  if (!text) return null;
  const done = m.files.reduce((n, f) => n + f.done, 0);
  const total = m.files.reduce((n, f) => n + f.total, 0);
  const downloading = (m.state === 'downloading' || m.state === 'missing') && total > 0;
  return (
    <div class={m.state === 'error' ? 'banner error' : 'banner'} data-testid="models-banner" role="status">
      <div class="banner-inner">
        <strong>{text}</strong>
        {m.state === 'error' ? (
          <span class="muted small">Check the internet connection, then close {APP_NAME} and start it again to try again.</span>
        ) : (
          <span class="muted small">This happens once. You can set up events meanwhile.</span>
        )}
        {downloading && (
          <div class="progress slim" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round((done / total) * 100)}>
            <div style={{ width: `${(done / total) * 100}%` }} />
          </div>
        )}
      </div>
    </div>
  );
}

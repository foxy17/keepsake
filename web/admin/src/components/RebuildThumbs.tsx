import type { EventAdmin, RebuildAction, RebuildStatus } from '@photofinder/shared';
import { Dialog } from '@photofinder/shared/navigation';
import { useEffect, useState } from 'preact/hooks';
import { errorText, useApi, usePoll } from '../api';
import { plural } from '../lib/format';

const count = (n: number) => n.toLocaleString('en');

/** The line under the button for a rebuild that has started at least once, else null. */
export function rebuildLine(s: RebuildStatus): string | null {
  switch (s.state) {
    case 'running':
      return `Rebuilding thumbnails… ${count(s.done)} of ${count(s.total)}`;
    case 'done': {
      const skipped = s.skipped > 0 ? ` · ${count(s.skipped)} skipped because the file changed or is missing. Rescan the folder to pick those up.` : '';
      return `Thumbnails rebuilt · ${plural(s.done, 'photo')}${skipped}`;
    }
    case 'cancelled':
      return `Rebuild cancelled · ${count(s.done)} of ${count(s.total)} done`;
    case 'error':
      return `Rebuild stopped: ${s.message ?? 'something went wrong.'}`;
    default:
      return null;
  }
}

/**
 * "Rebuild thumbnails" under the Indexing panel: makes the event's thumbnails and previews again.
 * Asks first, because guests' phones then download every photo again. `indexBusy` is true while
 * indexing scans or runs (the server refuses a rebuild then); `onRunning` reports whether a
 * rebuild is running, so the panel can hold back its own Start.
 */
export function RebuildThumbs({
  event,
  indexBusy,
  onRunning,
}: {
  event: EventAdmin;
  indexBusy: boolean;
  onRunning?: (running: boolean) => void;
}) {
  const api = useApi();
  const st = usePoll(() => api.rebuildStatus(event.id), (s) => (s?.state === 'running' ? 1000 : 5000), [api, event.id]);
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const running = st.data?.state === 'running';
  useEffect(() => onRunning?.(running), [running]);
  useEffect(() => () => onRunning?.(false), []);

  async function run(action: RebuildAction) {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      st.set(await api.rebuildCommand(event.id, action));
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  const s = st.data;
  if (!s) {
    return <div class="card">{st.error ? <p class="error">{errorText(st.error)}</p> : <p class="muted">Loading…</p>}</div>;
  }
  const line = rebuildLine(s);
  const blocked = !running && indexBusy;

  return (
    <div class="card" data-testid="rebuild">
      <div class="row space">
        <p class="muted">Makes the thumbnails and previews again with the current settings. Original photos are not changed.</p>
        <div class="actions">
          {running ? (
            <button class="btn" data-testid="rebuild-cancel" disabled={busy} onClick={() => run('cancel')}>
              Cancel
            </button>
          ) : (
            <button
              class="btn"
              data-testid="rebuild-start"
              disabled={blocked || busy}
              aria-describedby={blocked ? 'rebuild-reason' : undefined}
              onClick={() => setAsking(true)}
            >
              Rebuild thumbnails
            </button>
          )}
        </div>
      </div>
      {blocked && (
        <p class="note" id="rebuild-reason" data-testid="rebuild-reason">
          Wait for indexing to finish first.
        </p>
      )}
      {line && (
        <p class={s.state === 'error' ? 'error' : undefined} data-testid="rebuild-status">
          {line}
        </p>
      )}
      {error && (
        <p class="error" role="alert">
          {error}
        </p>
      )}

      {asking && (
        <Dialog title="Rebuild thumbnails?" onClose={() => setAsking(false)}>
          <p>
            Guests keep seeing photos while this runs. Afterwards their phones download the photos again in the new, smaller size, so do
            this before you share the link if you can.
          </p>
          <div class="dialog-actions">
            <button type="button" class="btn ghost" data-testid="rebuild-dismiss" data-autofocus onClick={() => setAsking(false)}>
              Cancel
            </button>
            <button
              type="button"
              class="btn primary"
              data-testid="rebuild-confirm"
              onClick={() => {
                setAsking(false);
                void run('start');
              }}
            >
              Rebuild
            </button>
          </div>
        </Dialog>
      )}
    </div>
  );
}

import { APP_NAME, type EventAdmin, type IndexAction, type IndexStatus } from '@photofinder/shared';
import { useContext, useEffect, useRef, useState } from 'preact/hooks';
import { ModelsContext, errorText, useApi, usePoll } from '../api';
import { formatEta, formatTime } from '../lib/format';

const busyState = (s: IndexStatus | undefined) => s?.state === 'scanning' || s?.state === 'running';

/** The start button's label, or null while scanning/running (then only Pause shows). */
export function startLabel(s: IndexStatus, photoCount: number): string | null {
  if (busyState(s)) return null;
  if (s.state === 'paused') return 'Resume';
  const hasPhotos = s.total > 0 || s.done > 0 || photoCount > 0;
  return hasPhotos ? 'Rescan folder' : 'Start indexing';
}

/** The one-line progress text for a status. */
export function statusLine(s: IndexStatus, ev: Pick<EventAdmin, 'photo_count' | 'face_count'>): string {
  switch (s.state) {
    case 'running':
      return `${s.done} / ${s.total} photos · ${s.faces} faces` + (s.eta_secs !== null ? ` · ${formatEta(s.eta_secs)} left` : '');
    case 'scanning':
      return s.total > 0 ? `Looking for photos in the folder… ${s.total} found so far` : 'Looking for photos in the folder…';
    case 'paused':
      return `Paused · ${s.done} / ${s.total} photos · ${s.faces} faces`;
    case 'done':
      return `Done · ${s.total} photos · ${s.faces} faces`;
    case 'error':
      return `Indexing stopped: ${s.message ?? 'something went wrong.'}`;
    default: {
      const total = s.total || ev.photo_count;
      if (!total) return 'Not indexed yet. Start indexing to get the photos ready for guests.';
      return `${total} photos · ${s.faces || ev.face_count} faces`;
    }
  }
}

/** Indexing tab: start / pause / resume / rescan, live progress and the unreadable-files list. */
export function IndexPanel({ event, onFinished }: { event: EventAdmin; onFinished: () => void }) {
  const api = useApi();
  const models = useContext(ModelsContext);
  const ready = models?.state === 'ready';
  const st = usePoll(() => api.indexStatus(event.id), (s) => (busyState(s) ? 1000 : 5000), [api, event.id]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [showErrors, setShowErrors] = useState(false);

  // Refresh the event's counts when a run finishes.
  const prev = useRef<IndexStatus['state'] | undefined>(undefined);
  useEffect(() => {
    const now = st.data?.state;
    if (prev.current && prev.current !== now && (prev.current === 'running' || prev.current === 'scanning')) onFinished();
    prev.current = now;
  }, [st.data?.state]);

  async function run(action: IndexAction) {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      st.set(await api.indexCommand(event.id, action));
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
  const label = startLabel(s, event.photo_count);
  const pct = s.total > 0 ? Math.round((s.done / s.total) * 100) : 0;
  const showBar = s.state === 'running' || s.state === 'paused' || s.state === 'scanning';

  return (
    <div class="card">
      <div class="row space">
        <div>
          <h2>Get the photos ready for guests</h2>
          <p class="muted">
            {APP_NAME} reads every photo in <span class="mono">{event.photo_dir}</span> once, so it can show each guest the photos
            they're in. Photos reach guests as soon as they're done.
          </p>
        </div>
        <div class="actions">
          {label && (
            <button class="btn primary" data-testid="index-start" disabled={!ready || busy} onClick={() => ready && run('start')}>
              {label}
            </button>
          )}
          {busyState(s) && (
            <button class="btn" data-testid="index-pause" disabled={busy} onClick={() => run('pause')}>
              Pause
            </button>
          )}
        </div>
      </div>
      {label && !ready && <p class="note">Face models are still loading</p>}

      <p class={s.state === 'error' ? 'status-line error' : 'status-line'} data-testid="index-status" aria-live="polite">
        {statusLine(s, event)}
      </p>
      {showBar && (
        <div
          class={s.state === 'scanning' ? 'progress indeterminate' : 'progress'}
          role="progressbar"
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={pct}
        >
          <div style={{ width: s.state === 'scanning' ? undefined : `${pct}%` }} />
        </div>
      )}
      {s.state === 'done' && <p class="muted small">Added more photos to the folder? Click Rescan folder to pick them up.</p>}
      {error && (
        <p class="error" role="alert">
          {error}
        </p>
      )}

      {s.errors > 0 && (
        <div class="index-errors-wrap">
          <button type="button" class="link warn" data-testid="index-errors-toggle" onClick={() => setShowErrors(!showErrors)}>
            {s.errors === 1 ? "1 file couldn't be read" : `${s.errors} files couldn't be read`}
          </button>
          {showErrors && <ErrorList eventId={event.id} count={s.errors} />}
        </div>
      )}
    </div>
  );
}

function ErrorList({ eventId, count }: { eventId: number; count: number }) {
  const api = useApi();
  const list = usePoll(() => api.indexErrors(eventId), () => null, [api, eventId, count]);
  if (!list.data) return <p class="muted">{list.error ? errorText(list.error) : 'Loading…'}</p>;
  return (
    <div data-testid="index-errors">
      <p class="muted small">These files were skipped. The files themselves are left as they are.</p>
      <table class="table compact">
        <thead>
          <tr>
            <th>File</th>
            <th>Problem</th>
            <th>When</th>
          </tr>
        </thead>
        <tbody>
          {list.data.map((e) => (
            <tr key={e.rel_path} data-testid="index-error-row">
              <td class="mono">{e.rel_path}</td>
              <td>{e.message}</td>
              <td class="nowrap">{formatTime(e.ts)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

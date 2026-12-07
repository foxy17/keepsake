import { APP_NAME, type EventAdmin, type IndexAction, type IndexErrorItem, type IndexStatus, type ModelsStatus } from '@photofinder/shared';
import { Fragment } from 'preact';
import { useContext, useEffect, useRef, useState } from 'preact/hooks';
import { ModelsContext, errorText, useApi, usePoll } from '../api';
import { formatEta, formatTime, plural } from '../lib/format';
import { AnalysePhotos } from './AnalysePhotos';
import { RebuildThumbs } from './RebuildThumbs';
import './IndexPanel.css';

const busyState = (s: IndexStatus | undefined) => s?.state === 'scanning' || s?.state === 'running';

/** How long "Scan complete" may wait for the refreshed event counts before showing what it has. */
const COUNT_WAIT_MS = 5000;

/** The start button's label, or null while scanning/running (then only Pause shows). */
export function startLabel(s: IndexStatus, photoCount: number): string | null {
  if (busyState(s)) return null;
  if (s.state === 'paused') return 'Resume';
  const hasPhotos = s.total > 0 || s.done > 0 || photoCount > 0;
  return hasPhotos ? 'Rescan folder' : 'Start indexing';
}

/** "299 photos indexed · 368 faces", from the event's stored counts (hidden photos included). */
function indexedLine(ev: Pick<EventAdmin, 'photo_count' | 'face_count'>, faces: number): string {
  return `${plural(ev.photo_count, 'photo')} indexed · ${plural(faces, 'face')}`;
}

/**
 * The one-line progress text for a status. Scan progress counts files (`done` of `total`);
 * the finished line counts the event's indexed photos. `awaitingCount` is true while the
 * refreshed event counts are still on their way after a run finished.
 */
export function statusLine(s: IndexStatus, ev: Pick<EventAdmin, 'photo_count' | 'face_count'>, awaitingCount = false): string {
  switch (s.state) {
    case 'running':
      return `${s.done} of ${s.total} files checked`;
    case 'scanning':
      return s.total > 0 ? `Looking for photos in the folder… ${plural(s.total, 'file')} found so far` : 'Looking for photos in the folder…';
    case 'paused':
      return `Paused · ${s.done} of ${s.total} files checked`;
    case 'done':
      if (awaitingCount) return 'Scan complete';
      if (s.total === 0 && s.errors === 0 && ev.photo_count === 0) return 'Done · No photos found in this folder';
      return `Done · ${indexedLine(ev, s.faces)}`;
    case 'error':
      return `Indexing stopped: ${s.message ?? 'something went wrong.'}`;
    default:
      if (!ev.photo_count && !s.total && !s.errors) return 'Not indexed yet. Start indexing to get the photos ready for guests.';
      return indexedLine(ev, s.faces || ev.face_count);
  }
}

/** Secondary progress detail (faces found, time left) while indexing, else null. */
export function statusDetail(s: IndexStatus): string | null {
  if (s.state !== 'running' && s.state !== 'paused') return null;
  const faces = `${plural(s.faces, 'face')} found`;
  return s.state === 'running' && s.eta_secs !== null ? `${faces} · ${formatEta(s.eta_secs)} left` : faces;
}

/** Why the start button is disabled while face recognition is not ready. */
export function notReadyReason(m: ModelsStatus | null | undefined): string {
  return m?.state === 'error' ? 'Face recognition is unavailable. See the message above.' : 'Face recognition is still getting ready.';
}

/** The one-time screen-reader announcement for moving into a phase, or null for none. */
function phaseAnnouncement(s: IndexStatus): string | null {
  switch (s.state) {
    case 'scanning':
      return 'Indexing started. Looking for photos in the folder.';
    case 'running':
      return 'Indexing photos.';
    case 'paused':
      return 'Indexing paused.';
    case 'error':
      return `Indexing stopped: ${s.message ?? 'something went wrong.'}`;
    default:
      return null;
  }
}

/** What the owner should do about a skipped file; the stored reason goes in technical details. */
export function errorAdvice(e: Pick<IndexErrorItem, 'kind'>): string {
  return e.kind === 'heic_unavailable'
    ? "This installation can't read HEIC photos. Use a HEIC-enabled installation, then rescan the folder."
    : `${APP_NAME} couldn't read this file. Replace it with a complete copy, then choose Rescan folder.`;
}

/** Splits a relative path into its file name and containing folder ('' at the top level). */
export function splitPath(relPath: string): { name: string; folder: string } {
  const cut = relPath.lastIndexOf('/');
  return cut < 0 ? { name: relPath, folder: '' } : { name: relPath.slice(cut + 1), folder: relPath.slice(0, cut) };
}

/** Text with line-break opportunities after separators, so long names wrap there first. */
function Breakable({ text }: { text: string }) {
  const parts = text.split(/(?<=[_\-./ ])/);
  return (
    <>
      {parts.map((p, i) => (
        <Fragment key={i}>
          {p}
          {i < parts.length - 1 && <wbr />}
        </Fragment>
      ))}
    </>
  );
}

/** Indexing tab: start / pause / resume / rescan, live progress, the skipped-files list, the thumbnail rebuild and the photo analysis. */
export function IndexPanel({ event, onFinished }: { event: EventAdmin; onFinished: () => void }) {
  const api = useApi();
  const models = useContext(ModelsContext);
  const ready = models?.state === 'ready';
  const st = usePoll(() => api.indexStatus(event.id), (s) => (busyState(s) ? 1000 : 5000), [api, event.id]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [showErrors, setShowErrors] = useState(false);
  // The event object whose counts were current when a run finished; while it is still the
  // one shown, the final count is on its way and the status reads "Scan complete".
  const [countFrom, setCountFrom] = useState<EventAdmin | null>(null);
  const [announcement, setAnnouncement] = useState('');
  const [rebuilding, setRebuilding] = useState(false);
  const [analysing, setAnalysing] = useState(false);

  const prev = useRef<IndexStatus['state'] | undefined>(undefined);
  // Counts need refreshing on entry and after any start, so a fast rescan that finishes
  // between polls (done → done) still refreshes them.
  const needCount = useRef(true);
  const announceDone = useRef(false);

  useEffect(() => {
    const s = st.data;
    if (!s) return;
    const before = prev.current;
    prev.current = s.state;
    if (busyState(s)) needCount.current = true;
    if (s.state === 'done' && needCount.current) {
      needCount.current = false;
      announceDone.current = before !== undefined;
      setCountFrom(event);
      onFinished();
    } else if (before !== s.state && (before === 'running' || before === 'scanning')) {
      onFinished();
    }
    if (before !== undefined && before !== s.state) {
      const text = phaseAnnouncement(s);
      if (text) setAnnouncement(text);
    }
  }, [st.data]);

  const awaitingCount = countFrom !== null && countFrom === event;
  useEffect(() => {
    if (!countFrom) return;
    if (countFrom !== event) {
      setCountFrom(null);
      return;
    }
    const t = setTimeout(() => setCountFrom(null), COUNT_WAIT_MS);
    return () => clearTimeout(t);
  }, [countFrom, event]);

  // Completion is announced once, with the final count.
  useEffect(() => {
    const s = st.data;
    if (!announceDone.current || awaitingCount || s?.state !== 'done') return;
    announceDone.current = false;
    const skipped = s.errors > 0 ? ` ${plural(s.errors, 'file')} skipped.` : '';
    setAnnouncement(`Indexing done. ${statusLine(s, event).replace(/^Done · /, '')}.${skipped}`);
  }, [awaitingCount, st.data, event]);

  async function run(action: IndexAction) {
    if (busy) return;
    setBusy(true);
    setError(null);
    if (action === 'start') needCount.current = true;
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
  const scanning = s.state === 'scanning';
  const showBar = s.state === 'running' || s.state === 'paused' || scanning;
  const detail = statusDetail(s);
  const startReason = !ready
    ? notReadyReason(models)
    : rebuilding
      ? 'Thumbnails are being rebuilt.'
      : analysing
        ? 'Photos are being analysed.'
        : null;
  const blocked = Boolean(label) && startReason !== null;
  const firstRun = label === 'Start indexing';

  return (
    <>
      <div class="card">
        <div class="row space">
          <div>
            <h2>Get the photos ready for guests</h2>
            <p class="muted">
              {APP_NAME} reads every photo in <span class="mono">{event.photo_dir}</span> once, so it can show each guest the photos
              they're in. Photos reach guests as soon as they're done.
            </p>
            {firstRun && (
              <p class="muted small" data-testid="index-heic-note">
                iPhone HEIC photos work too. {APP_NAME} makes JPEG copies for guests. Your original files stay in the photo folder.
              </p>
            )}
          </div>
          <div class="actions">
            {label && (
              <button
                class="btn primary"
                data-testid="index-start"
                disabled={blocked || busy}
                aria-describedby={blocked ? 'index-start-reason' : undefined}
                onClick={() => !blocked && run('start')}
              >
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
        {blocked && (
          <p class="note index-start-reason" id="index-start-reason" data-testid="index-start-reason">
            {startReason}
          </p>
        )}

        <p class={s.state === 'error' ? 'status-line error' : 'status-line'} data-testid="index-status">
          {statusLine(s, event, awaitingCount)}
        </p>
        {detail && (
          <p class="muted small index-detail" data-testid="index-detail">
            {detail}
          </p>
        )}
        {showBar && (
          <div
            class={scanning ? 'progress indeterminate' : 'progress'}
            role="progressbar"
            aria-label="Indexing photos"
            aria-valuemin={scanning ? undefined : 0}
            aria-valuemax={scanning ? undefined : 100}
            aria-valuenow={scanning ? undefined : pct}
            aria-valuetext={scanning ? undefined : `${s.done} of ${s.total} files checked`}
          >
            <div style={{ width: scanning ? undefined : `${pct}%` }} />
          </div>
        )}
        <p class="index-sr" role="status" data-testid="index-announce">
          {announcement}
        </p>
        {s.state === 'done' && <p class="muted small">Added more photos to the folder? Click Rescan folder to pick them up.</p>}
        {error && (
          <p class="error" role="alert">
            {error}
          </p>
        )}

        {s.errors > 0 && (
          <div class="index-errors-wrap">
            <button
              type="button"
              class="link warn index-errors-toggle"
              data-testid="index-errors-toggle"
              aria-expanded={showErrors}
              aria-controls="index-errors-panel"
              onClick={() => setShowErrors(!showErrors)}
            >
              {plural(s.errors, 'file')} skipped
            </button>
            <div id="index-errors-panel">{showErrors && <ErrorList eventId={event.id} count={s.errors} />}</div>
          </div>
        )}
      </div>
      {event.photo_count > 0 && <RebuildThumbs event={event} indexBusy={busyState(s)} onRunning={setRebuilding} />}
      {event.photo_count > 0 && (
        <AnalysePhotos event={event} onFinished={onFinished} indexBusy={busyState(s)} rebuilding={rebuilding} onRunning={setAnalysing} />
      )}
    </>
  );
}

function ErrorList({ eventId, count }: { eventId: number; count: number }) {
  const api = useApi();
  const list = usePoll(() => api.indexErrors(eventId), () => null, [api, eventId, count]);
  if (!list.data) return <p class="muted">{list.error ? errorText(list.error) : 'Loading…'}</p>;
  return (
    <div data-testid="index-errors">
      <p class="muted small">These files were skipped. The files themselves are left as they are.</p>
      <ul class="index-error-list">
        {list.data.map((e) => {
          const { name, folder } = splitPath(e.rel_path);
          return (
            <li key={e.rel_path} class="index-error" data-testid="index-error-row">
              <p class="index-error-name">
                <Breakable text={name} />
              </p>
              {folder && (
                <p class="muted small index-error-folder">
                  In <Breakable text={folder} />
                </p>
              )}
              <p class="small index-error-advice">{errorAdvice(e)}</p>
              <details class="index-error-details">
                <summary class="small">Technical details</summary>
                <p class="small">
                  <span class="mono">{e.rel_path}</span>
                </p>
                <p class="small">
                  <span class="mono">{e.message}</span>
                </p>
                <p class="muted small">{formatTime(e.ts)}</p>
              </details>
            </li>
          );
        })}
      </ul>
    </div>
  );
}

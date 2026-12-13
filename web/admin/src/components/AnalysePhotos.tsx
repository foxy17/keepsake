import type { EventAdmin, RebuildAction, RebuildStatus } from '@photofinder/shared';
import { useEffect, useRef, useState } from 'preact/hooks';
import { errorText, useApi, usePoll } from '../api';

export interface AnalysePhotosProps {
  event: EventAdmin;
  /** A run ended (done, stopped or failed): the caller reloads the event for its fresh counts. */
  onFinished: () => void;
  /** Indexing scans or runs (the server refuses to analyse then). */
  indexBusy: boolean;
  /** A thumbnail rebuild runs (the server refuses to analyse then). */
  rebuilding: boolean;
  /** Whether an analysis is running, so the panel can hold back its own Start. */
  onRunning?: (running: boolean) => void;
}

const count = (n: number) => n.toLocaleString('en');

/** The line under the button for an analysis that has started at least once, else null. */
export function analyseLine(s: RebuildStatus): string | null {
  switch (s.state) {
    case 'running':
      return `Analysing photos… ${count(s.done)} of ${count(s.total)}`;
    case 'done':
      if (s.total === 0) return 'No photos needed analysis on the last run. See results in the Photos tab.';
      return `Analysed ${count(s.done - s.skipped)}, skipped ${count(s.skipped)}.`;
    case 'cancelled':
      return `Analysis stopped · ${count(s.done)} of ${count(s.total)} done`;
    case 'error':
      return `Analysis stopped: ${s.message ?? 'something went wrong.'}`;
    default:
      return null;
  }
}

/** "300 photos have not been analysed", "1 photo has not been analysed". */
function waitingLine(n: number): string {
  return n === 1 ? '1 photo has not been analysed' : `${count(n)} photos have not been analysed`;
}

/**
 * "Analyse photos" under the Indexing panel: finds bursts, blur, closed eyes and smiles in photos
 * indexed before the analysis existed. Polls every second while running, as `RebuildThumbs` does.
 */
export function AnalysePhotos({ event, onFinished, indexBusy, rebuilding, onRunning }: AnalysePhotosProps) {
  const api = useApi();
  const st = usePoll(() => api.analysisStatus(event.id), (s) => (s?.state === 'running' ? 1000 : 5000), [api, event.id]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const running = st.data?.state === 'running';
  useEffect(() => onRunning?.(running), [running]);
  useEffect(() => () => onRunning?.(false), []);

  // A run that ends while this panel watches changes the event's counts: ask for them again.
  const wasRunning = useRef(false);
  useEffect(() => {
    if (!st.data) return;
    if (wasRunning.current && !running) onFinished();
    wasRunning.current = running;
  }, [st.data]);

  async function run(action: RebuildAction) {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      st.set(await api.analysisCommand(event.id, action));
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
  const line = analyseLine(s);
  const reason = running ? null : indexBusy ? 'Wait for indexing to finish first.' : rebuilding ? 'Wait for the thumbnail rebuild to finish first.' : null;
  const waiting = event.unanalysed_count ?? 0;
  const pct = s.total > 0 ? Math.round((s.done / s.total) * 100) : 0;

  return (
    <div class="card" data-testid="analyse">
      <div class="row space">
        <div>
          <p class="muted">
            Indexing automatically checks for bursts and blurry shots. Analyse photos fills in missing results without changing originals.
            To check for closed eyes and smiles, turn on Extra photo analysis in <a href="#/settings">Settings</a> and run this again.
          </p>
          {waiting > 0 && !running && <p data-testid="analyse-waiting">{waitingLine(waiting)}</p>}
        </div>
        <div class="actions">
          {running ? (
            <button class="btn" data-testid="analyse-cancel" disabled={busy} onClick={() => run('cancel')}>
              Stop
            </button>
          ) : (
            <button
              class="btn"
              data-testid="analyse-start"
              disabled={reason !== null || busy}
              aria-describedby={reason ? 'analyse-reason' : undefined}
              onClick={() => reason === null && run('start')}
            >
              Analyse photos
            </button>
          )}
        </div>
      </div>
      {reason && (
        <p class="note" id="analyse-reason" data-testid="analyse-reason">
          {reason}
        </p>
      )}
      {line && (
        <p class={s.state === 'error' ? 'error' : undefined} data-testid="analyse-status" role="status">
          {line}
        </p>
      )}
      {running && (
        <div
          class="progress"
          role="progressbar"
          aria-label="Analysing photos"
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={pct}
          aria-valuetext={`${count(s.done)} of ${count(s.total)} photos analysed`}
        >
          <div style={{ width: `${pct}%` }} />
        </div>
      )}
      {error && (
        <p class="error" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}

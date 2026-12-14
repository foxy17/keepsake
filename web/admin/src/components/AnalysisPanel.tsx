import { Enlarge } from './Enlarge';
import type { EventAdmin, EyeState, FaceAnalysis, PhotoAnalysis } from '@photofinder/shared';
import { Dialog } from '@photofinder/shared/navigation';
import { useEffect, useRef, useState } from 'preact/hooks';
import { errorText, useApi, usePoll } from '../api';
import './AnalysisPanel.css';

export interface AnalysisPanelProps {
  event: EventAdmin;
  photoId: number;
  onClose: () => void;
}

const NOT_MEASURED = 'not measured';
const pct = (v: number) => `${Math.round(v * 100)}%`;
const fixed2 = (v: number) => v.toFixed(2);
const orNotMeasured = (v: number | null, show: (v: number) => string) => (v === null ? NOT_MEASURED : show(v));
/** A score in 0..1 with two decimals, or "no score" before the photo has one. */
const scoreText = (v: number | null) => (v === null ? 'no score' : fixed2(v));

/** The folder approved guest uploads are stored under (`pf_core::config::UPLOAD_PREFIX` without its slash). */
const UPLOADS_FOLDER = '.keepsake-uploads';

/** How a folder or photo path is shown: under the guest uploads folder it reads "Guest uploads", else as it is. */
export function folderLabel(path: string): string {
  if (path === UPLOADS_FOLDER) return 'Guest uploads';
  if (path.startsWith(`${UPLOADS_FOLDER}/`)) return `Guest uploads${path.slice(UPLOADS_FOLDER.length)}`;
  return path;
}

const EYES: Record<EyeState, string> = { open: 'Open', closed: 'Closed', unknown: "Can't tell" };

/**
 * When a photo was taken, and where that time came from. A camera (EXIF) time has no time zone
 * and is stored as written, so it is shown in UTC to read back exactly as the camera wrote it; a
 * file time is a real instant, shown in the browser's time zone.
 */
export function takenLine(takenAt: number | null, exif: boolean): string {
  if (takenAt === null) return 'Capture time unknown';
  const when = new Date(takenAt * 1000).toLocaleString(undefined, {
    day: 'numeric',
    month: 'short',
    year: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hourCycle: 'h23',
    timeZone: exif ? 'UTC' : undefined,
  });
  return `Taken ${when}, ${exif ? 'from the camera' : 'from the file date'}`;
}

/** The cells of one face's row after its number, in the order of the table's headings. */
function faceCells(f: FaceAnalysis): string[] {
  return [
    pct(f.rel_size),
    String(Math.round(f.blur)),
    EYES[f.eyes],
    orNotMeasured(f.eye_ratio, fixed2),
    orNotMeasured(f.quality, fixed2),
    orNotMeasured(f.smile, pct),
    `${Math.round(f.roll)}°`,
    fixed2(f.yaw),
    scoreText(f.score),
  ];
}

const HEADINGS = ['Size', 'Sharpness', 'Eyes', 'Eye opening', 'Quality', 'Smile', 'Tilt', 'Turn', 'Score'];

/**
 * What the analysis found in one photo, so the owner can judge the defaults by eye: a box per
 * face on the preview (main subjects solid, background faces dashed), a row of signals per face,
 * the photo's capture time and score, and its burst. Clicking a burst frame shows that frame.
 */
export function AnalysisPanel({ event, photoId, onClose }: AnalysisPanelProps) {
  const api = useApi();
  const [current, setCurrent] = useState(photoId);
  const res = usePoll(() => api.photoAnalysis(event.id, current), () => null, [api, event.id, current]);
  // While another frame's analysis loads, the last one stays on screen, so the burst strip (and
  // the frame button that has keyboard focus) is not torn down and rebuilt.
  const shown = useRef<PhotoAnalysis | undefined>(undefined);
  if (res.data) shown.current = res.data;
  const a = shown.current;
  const loading = res.data === undefined;

  return (
    <Dialog title="Photo analysis" onClose={onClose}>
      <div class="analysis-panel" data-testid="analysis-panel" aria-busy={loading ? 'true' : undefined}>
        {res.error !== undefined && (
          <p class="error" role="alert">
            {errorText(res.error)}
          </p>
        )}
        {a ? <Body event={event} a={a} onFrame={setCurrent} /> : !res.error && <p class="muted">Loading…</p>}
        <div class="dialog-actions">
          <button type="button" class="btn" data-autofocus onClick={onClose}>
            Close
          </button>
        </div>
      </div>
    </Dialog>
  );
}

function Body({ event, a, onFrame }: { event: EventAdmin; a: PhotoAnalysis; onFrame: (photoId: number) => void }) {
  const api = useApi();
  const strip = useRef<HTMLOListElement>(null);
  // If a frame was chosen and focus fell out of the dialog anyway, put it on the new current frame.
  const chose = useRef(false);
  useEffect(() => {
    if (!chose.current) return;
    chose.current = false;
    const active = document.activeElement;
    if (!active || active === document.body || !active.isConnected) {
      strip.current?.querySelector<HTMLElement>('[aria-current="true"]')?.focus();
    }
  }, [a.photo_id]);
  const best = a.burst.some((f) => f.photo_id === a.photo_id && f.best);
  const photoLine = [takenLine(a.taken_at, a.taken_exif)];
  if (a.score !== null) photoLine.push(`Score ${fixed2(a.score)}`);
  if (best) photoLine.push('Best of its burst');
  if (a.hidden) photoLine.push('Hidden as a bad shot');

  return (
    <>
      <p class="mono small analysis-path">{folderLabel(a.rel_path)}</p>
      <div class="analysis-preview" data-testid="analysis-preview">
        <img src={api.photoPreviewUrl(event.id, a.photo_id)} alt={folderLabel(a.rel_path)} />
        <Enlarge eventId={event.id} id={a.photo_id} name={folderLabel(a.rel_path)}
          page={() => a.burst.length ? a.burst.map(frame => frame.photo_id) : [a.photo_id]} />
        {a.faces.map((f, i) => (
          <div
            key={f.face_id}
            class={f.main_subject ? 'face-box main' : 'face-box background'}
            data-testid="face-box"
            data-kind={f.main_subject ? 'main' : 'background'}
            style={{ left: pct100(f.x), top: pct100(f.y), width: pct100(f.w), height: pct100(f.h) }}
          >
            <span class="face-number">{i + 1}</span>
          </div>
        ))}
      </div>
      <p class="muted small">Solid boxes are main subjects. Dashed boxes are faces in the background.</p>

      {!a.analysed ? (
        <p class="note" data-testid="analysis-missing">
          This photo has not been analysed yet. Run Analyse photos in the Indexing tab.
        </p>
      ) : (
        <>
          <p data-testid="analysis-photo">{photoLine.join(' · ')}</p>
          {!a.graded && (
            <p class="note" data-testid="analysis-ungraded">
              Eyes, quality and smile need the extra models (Settings).
            </p>
          )}
          {a.faces.length === 0 ? (
            <p class="muted small">No faces were found in this photo.</p>
          ) : (
            <div class="analysis-table-wrap">
              <table class="analysis-table">
                <thead>
                  <tr>
                    <th scope="col">Face</th>
                    <th scope="col">Subject</th>
                    {HEADINGS.map((h) => (
                      <th key={h} scope="col">
                        {h}
                      </th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {a.faces.map((f, i) => (
                    <tr key={f.face_id} data-testid="face-row">
                      <td>{i + 1}</td>
                      <td>{f.main_subject ? 'Main' : 'Background'}</td>
                      {f.analysed ? (
                        faceCells(f).map((c, k) => <td key={k}>{c}</td>)
                      ) : (
                        <>
                          <td>{pct(f.rel_size)}</td>
                          <td colSpan={HEADINGS.length - 1} class="muted">
                            This face was not analysed.
                          </td>
                        </>
                      )}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </>
      )}

      {a.burst.length > 0 && (
        <div class="burst">
          <h3 class="burst-title">Its burst</h3>
          <ol class="burst-strip" ref={strip}>
            {a.burst.map((f, k) => {
              const here = f.photo_id === a.photo_id;
              const marks = [f.best && 'Best', f.hidden && 'Hidden'].filter(Boolean).join(', ');
              return (
                <li class="view-anchor" key={f.photo_id}>
                  <button
                    type="button"
                    class={'burst-frame' + (here ? ' current' : '') + (f.hidden ? ' is-hidden' : '')}
                    data-testid="burst-frame"
                    data-photo-id={f.photo_id}
                    aria-current={here ? 'true' : undefined}
                    aria-label={`Frame ${k + 1} of ${a.burst.length}, score ${scoreText(f.score)}${marks ? `, ${marks}` : ''}`}
                    onClick={() => {
                      if (here) return;
                      chose.current = true;
                      onFrame(f.photo_id);
                    }}
                  >
                    <img src={api.eventPhotoThumbUrl(event.id, f.photo_id)} alt="" loading="lazy" />
                    <span class="burst-score">{scoreText(f.score)}</span>
                    {f.best && <span class="burst-mark best">Best</span>}
                    {f.hidden && <span class="burst-mark">Hidden</span>}
                  </button>
                  <Enlarge eventId={event.id} id={f.photo_id} name={'frame ' + (k + 1)}
                    page={() => a.burst.map(frame => frame.photo_id)} />
                </li>
              );
            })}
          </ol>
        </div>
      )}
    </>
  );
}

/** A fraction of the photo as a CSS percentage, e.g. 0.1 → `10%`. */
const pct100 = (v: number) => `${+(v * 100).toFixed(3)}%`;

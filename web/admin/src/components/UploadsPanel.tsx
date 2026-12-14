import { Enlarge } from './Enlarge';
import type { EventAdmin, UploadAdmin, UploadStatus } from '@photofinder/shared';
import { Dialog } from '@photofinder/shared/navigation';
import { useContext, useEffect, useState } from 'preact/hooks';
import { errorText, ModelsContext, useApi, usePoll } from '../api';
import { plural } from '../lib/format';
import './UploadsPanel.css';

export interface UploadsPanelProps {
  event: EventAdmin;
  /** The event changed (its `pending_uploads` count after a decision). */
  onChange: (ev: EventAdmin) => void;
}

const PAGE = 60;
/** How often the waiting list is read again while it is open, so new photos from guests show up. */
const WAITING_POLL_MS = 15_000;

const FILTERS: { value: UploadStatus; label: string }[] = [
  { value: 'pending', label: 'Waiting' },
  { value: 'approved', label: 'Approved' },
  { value: 'rejected', label: 'Rejected' },
];

const EMPTY: Record<UploadStatus, string> = {
  pending: 'No photos are waiting.',
  approved: 'No photos have been approved yet.',
  rejected: 'No photos have been rejected.',
};

export const APPROVED_NOTE = 'Approved. They appear in the album once indexed.';

/**
 * A file size in decimal units, like the server's size cap: whole kilobytes below 1 MB (`12 KB`, at
 * least `1 KB` for any bytes), megabytes with one decimal from there (`2.1 MB`).
 */
export function sizeText(bytes: number): string {
  const kb = Math.round(bytes / 1_000);
  if (kb < 1_000) return `${bytes > 0 ? Math.max(1, kb) : 0} KB`;
  return `${(bytes / 1_000_000).toFixed(1)} MB`;
}

/** The event page's Uploads tab: guests' photos waiting for approval. */
export function UploadsPanel({ event, onChange }: UploadsPanelProps) {
  const galleryOnly = useContext(ModelsContext)?.state === 'gallery_only';
  const api = useApi();
  const [status, setStatus] = useState<UploadStatus>('pending');
  const [offset, setOffset] = useState(0);
  const [selected, setSelected] = useState<Set<number>>(() => new Set());
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [confirmReject, setConfirmReject] = useState(false);

  const page = usePoll(
    () => api.uploads(event.id, { status, offset, limit: PAGE }),
    () => (status === 'pending' ? WAITING_POLL_MS : null),
    [api, event.id, status, offset],
  );
  const items: UploadAdmin[] = page.data?.items ?? [];
  const total = page.data?.total ?? 0;
  const pendingCount = page.data?.pending_count;

  // Guests keep adding photos: keep the tab's badge in step with what the list says.
  useEffect(() => {
    if (pendingCount !== undefined && pendingCount !== (event.pending_uploads ?? 0)) {
      onChange({ ...event, pending_uploads: pendingCount });
    }
  }, [pendingCount]);

  // A decision can empty the last page: step back to one that has photos.
  useEffect(() => {
    const d = page.data;
    if (d && d.items.length === 0 && offset > 0) setOffset(Math.max(0, Math.floor((d.total - 1) / PAGE) * PAGE));
  }, [page.data]);

  function view(next: { status?: UploadStatus; offset?: number }) {
    if (next.status !== undefined) setStatus(next.status);
    setOffset(next.offset ?? 0);
    setSelected(new Set());
    setConfirmReject(false);
    setNote('');
    setError(null);
  }

  function toggle(id: number) {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
    setNote('');
  }

  // Only what is still on screen: a refresh may have taken some away.
  const chosen = items.filter((u) => selected.has(u.id)).map((u) => u.id);
  const n = chosen.length;
  const waiting = status === 'pending';

  async function decide(approve: boolean) {
    if (busy || n === 0) return;
    setBusy(true);
    setError(null);
    try {
      const d = await api.decideUploads(event.id, chosen, approve);
      setSelected(new Set());
      setNote(d.changed === 0 ? 'Nothing changed.' : approve ? APPROVED_NOTE : `${plural(d.changed, 'photo')} rejected.`);
      onChange({ ...event, pending_uploads: d.pending_count });
      page.reload();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div class="card uploads-panel">
      <h2>Photos from guests</h2>
      <p class="muted small">
        {galleryOnly
          ? 'Approval saves uploads on this server. Export approved photos and index them on your processing computer to add them to the gallery.'
          : "Guests' photos wait here until you approve them. Approved photos join the album once they are indexed."}
        {' '}Rejected photos are deleted.
      </p>

      <div class="uploads-toolbar">
        <label class="field">
          <span>Show</span>
          <select data-testid="uploads-filter" value={status} onChange={(e) => view({ status: e.currentTarget.value as UploadStatus })}>
            {FILTERS.map((f) => (
              <option key={f.value} value={f.value}>
                {f.label}
              </option>
            ))}
          </select>
        </label>
        {total > PAGE && (
          <div class="row pager" data-testid="uploads-pager">
            <button type="button" class="btn small ghost" disabled={offset === 0} onClick={() => view({ offset: Math.max(0, offset - PAGE) })}>
              ← Previous
            </button>
            <span class="muted small nowrap">
              {offset + 1}–{Math.min(offset + PAGE, total)} of {total}
            </span>
            <button
              type="button"
              class="btn small ghost"
              disabled={page.data?.next_offset == null}
              onClick={() => page.data?.next_offset != null && view({ offset: page.data.next_offset })}
            >
              Next →
            </button>
          </div>
        )}
      </div>

      {waiting && items.length > 0 && (
        <div class="selection-bar uploads-actions">
          <button
            type="button"
            class="btn small"
            data-testid="uploads-select-all"
            onClick={() => {
              setSelected(new Set(items.map((u) => u.id)));
              setNote('');
            }}
          >
            Select all
          </button>
          <button
            type="button"
            class="btn small primary"
            data-testid="uploads-approve"
            disabled={busy || n === 0}
            onClick={() => void decide(true)}
          >
            Approve
          </button>
          <button
            type="button"
            class="btn small danger"
            data-testid="uploads-reject"
            disabled={busy || n === 0}
            onClick={() => setConfirmReject(true)}
          >
            Reject
          </button>
          {/* After the buttons and always there, so selecting a photo never moves them. */}
          <span class="selection-count" data-testid="uploads-selected">
            {n > 0 ? `${n.toLocaleString('en')} selected` : ''}
          </span>
        </div>
      )}
      {confirmReject && (
        <Dialog title="Reject photos?" onClose={() => setConfirmReject(false)}>
          <p>{n === 1 ? 'Reject 1 photo? It is deleted.' : `Reject ${n.toLocaleString('en')} photos? They are deleted.`}</p>
          <div class="dialog-actions">
            <button type="button" class="btn ghost" data-testid="dialog-cancel" onClick={() => setConfirmReject(false)}>
              Cancel
            </button>
            <button
              type="button"
              class="btn danger"
              data-testid="dialog-confirm"
              disabled={busy}
              onClick={() => {
                setConfirmReject(false);
                void decide(false);
              }}
            >
              Reject
            </button>
          </div>
        </Dialog>
      )}

      <p class="uploads-status" role="status" data-testid="uploads-status">
        {note}
      </p>
      {error && (
        <p class="error" role="alert">
          {error}
        </p>
      )}

      {status === 'approved' && <ExportRow eventId={event.id} />}

      {page.error && !page.data ? (
        <p class="error">{errorText(page.error)}</p>
      ) : !page.data ? (
        <p class="muted small">Loading photos…</p>
      ) : items.length === 0 ? (
        <p class="uploads-empty muted" data-testid="uploads-empty">
          {EMPTY[status]}
        </p>
      ) : (
        <ul class="uploads-grid">
          {items.map((u) => {
            const on = selected.has(u.id);
            const meta = (
              <span class="upload-meta">
                <strong>{u.guest_name}</strong>
                <span class="upload-file" title={u.file_name}>
                  {u.file_name}
                </span>
                <span class="muted">{sizeText(u.bytes)}</span>
              </span>
            );
            return (
              <li key={u.id} class={'upload-tile' + (on ? ' selected' : '')} data-testid="upload-tile" data-upload-id={u.id}>
                {waiting && <Enlarge src={api.uploadThumbUrl(event.id, u.id)} name={u.file_name} />}
                {waiting ? (
                  <label class="upload-pick">
                    <img src={api.uploadThumbUrl(event.id, u.id)} alt="" loading="lazy" draggable={false} />
                    <input type="checkbox" checked={on} aria-label={`Select ${u.file_name} from ${u.guest_name}`} onChange={() => toggle(u.id)} />
                    {meta}
                  </label>
                ) : (
                  <div class="upload-pick">
                    <span class="upload-decided">{u.status === 'approved' ? 'Approved' : 'Rejected and deleted'}</span>
                    {meta}
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}

/** Under Approved: copy every approved photo to a folder the owner picks, as `Guest uploads/<guest name>/…`. */
function ExportRow({ eventId }: { eventId: number }) {
  const api = useApi();
  const [dest, setDest] = useState('');
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  async function run(e: Event) {
    e.preventDefault();
    if (busy || !dest.trim()) return;
    setBusy(true);
    setResult(null);
    setError(null);
    try {
      const r = await api.exportUploads(eventId, dest.trim());
      setResult(`Copied ${r.copied.toLocaleString('en')}, skipped ${r.skipped.toLocaleString('en')} already there.`);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <form class="uploads-export" onSubmit={(e) => void run(e)}>
      <h3>Export guest uploads</h3>
      <p class="muted small">
        Copies every approved photo into a "Guest uploads" folder inside the folder you choose, one folder per guest.
        Photos already there are skipped.
      </p>
      <div class="uploads-export-row">
        <label class="field">
          <span>Folder on this computer</span>
          <input
            type="text"
            class="mono"
            data-testid="uploads-export-dest"
            value={dest}
            placeholder="D:\Wedding"
            onInput={(e) => setDest(e.currentTarget.value)}
          />
        </label>
        <button type="submit" class="btn" data-testid="uploads-export" disabled={busy || !dest.trim()}>
          {busy ? 'Copying…' : 'Export guest uploads'}
        </button>
      </div>
      {result && (
        <p class="uploads-export-result" role="status" data-testid="uploads-export-result">
          {result}
        </p>
      )}
      {error && (
        <p class="error" role="alert">
          {error}
        </p>
      )}
    </form>
  );
}

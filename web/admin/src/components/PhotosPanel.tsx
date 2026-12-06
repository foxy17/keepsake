import type { AdminPhoto, EventAdmin, ExclusionRequest, PhotoFilter } from '@photofinder/shared';
import { useEffect, useState } from 'preact/hooks';
import { errorText, useApi, usePoll } from '../api';
import { plural } from '../lib/format';

const PAGE = 60;

const FILTERS: { value: PhotoFilter; label: string }[] = [
  { value: 'all', label: 'All photos' },
  { value: 'shared', label: 'Shared with guests' },
  { value: 'excluded', label: 'Not shared' },
];

/** The status line after a change, e.g. `4 photos are no longer shared.` */
export function changeLine(changed: number, excluded: boolean, coverCleared: boolean): string {
  let line =
    changed === 0
      ? 'Nothing changed.'
      : `${plural(changed, 'photo')} ${changed === 1 ? 'is' : 'are'} ${excluded ? 'no longer shared' : 'shared again'}.`;
  if (coverCleared) line += ' The cover photo was one of them, so this event has no cover now.';
  return line;
}

interface Selection {
  ids: Set<number>;
  /** Index on the page of the last clicked tile, where a shift-click range starts. */
  anchor: number | null;
}
const NO_SELECTION: Selection = { ids: new Set(), anchor: null };

/** Photos tab: a paged grid of every indexed photo, where the owner chooses which ones guests never see. */
export function PhotosPanel({ event, onChange }: { event: EventAdmin; onChange: () => void }) {
  const api = useApi();
  const [filter, setFilter] = useState<PhotoFilter>('all');
  const [folder, setFolder] = useState('');
  const [offset, setOffset] = useState(0);
  const [sel, setSel] = useState<Selection>(NO_SELECTION);
  const [excludedCount, setExcludedCount] = useState(event.excluded_count);
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState('');
  const [error, setError] = useState<string | null>(null);
  useEffect(() => setExcludedCount(event.excluded_count), [event.excluded_count]);

  const page = usePoll(
    () => api.eventPhotos(event.id, { offset, limit: PAGE, filter, folder: folder || undefined }),
    () => null,
    [api, event.id, offset, filter, folder],
  );
  const folders = usePoll(() => api.photoFolders(event.id), () => null, [api, event.id]);
  const items: AdminPhoto[] = page.data?.items ?? [];

  // A change can empty the last page (e.g. sharing every photo under "Not shared"): step back to one that has photos.
  useEffect(() => {
    const d = page.data;
    if (d && d.items.length === 0 && offset > 0) setOffset(Math.max(0, Math.floor((d.total - 1) / PAGE) * PAGE));
  }, [page.data]);

  function view(next: { filter?: PhotoFilter; folder?: string; offset?: number }) {
    if (next.filter !== undefined) setFilter(next.filter);
    if (next.folder !== undefined) setFolder(next.folder);
    setOffset(next.offset ?? 0);
    setSel(NO_SELECTION);
  }

  function clickTile(index: number, shift: boolean) {
    setSel((prev) => {
      const ids = new Set(prev.ids);
      if (shift && prev.anchor !== null && prev.anchor < items.length) {
        const [from, to] = prev.anchor < index ? [prev.anchor, index] : [index, prev.anchor];
        for (let i = from; i <= to; i++) ids.add(items[i].id);
      } else if (ids.has(items[index].id)) {
        ids.delete(items[index].id);
      } else {
        ids.add(items[index].id);
      }
      return { ids, anchor: index };
    });
  }

  async function apply(body: ExclusionRequest, clearSelection: boolean) {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      const r = await api.setExclusion(event.id, body);
      setExcludedCount(r.excluded_count);
      setStatus(changeLine(r.changed, body.excluded, r.cover_cleared));
      if (clearSelection) setSel(NO_SELECTION);
      page.reload();
      folders.reload();
      onChange();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  const selectedIds = items.filter((p) => sel.ids.has(p.id)).map((p) => p.id);
  const n = selectedIds.length;
  const summary = plural(event.photo_count, 'photo') + (excludedCount > 0 ? ` · ${excludedCount.toLocaleString('en')} not shared` : '');
  const total = page.data?.total ?? 0;

  return (
    <div class="card photos-panel">
      <h2 data-testid="photos-summary">{summary}</h2>
      <p class="muted small">
        Photos marked "Not shared" are never shown to guests: not in their own photos, not in All photos, not in downloads.
      </p>

      <div class="photos-toolbar">
        <label class="field">
          <span>Show</span>
          <select data-testid="photos-filter" value={filter} onChange={(e) => view({ filter: e.currentTarget.value as PhotoFilter })}>
            {FILTERS.map((f) => (
              <option key={f.value} value={f.value}>
                {f.label}
              </option>
            ))}
          </select>
        </label>
        {folders.data && folders.data.length > 0 && (
          <label class="field">
            <span>Folder</span>
            <select data-testid="photos-folder" value={folder} onChange={(e) => view({ folder: e.currentTarget.value })}>
              <option value="">Every folder</option>
              {folders.data.map((f) => (
                <option key={f.path} value={f.path}>
                  {f.path} ({f.photo_count}, {f.excluded_count} not shared)
                </option>
              ))}
            </select>
          </label>
        )}
        {total > PAGE && (
          <div class="row pager">
            <button
              type="button"
              class="btn small ghost"
              data-testid="photos-prev"
              disabled={offset === 0}
              onClick={() => view({ offset: Math.max(0, offset - PAGE) })}
            >
              ← Previous
            </button>
            <span class="muted small nowrap">
              {offset + 1}–{Math.min(offset + PAGE, total)} of {total}
            </span>
            <button
              type="button"
              class="btn small ghost"
              data-testid="photos-next"
              disabled={page.data?.next_offset == null}
              onClick={() => page.data?.next_offset != null && view({ offset: page.data.next_offset })}
            >
              Next →
            </button>
          </div>
        )}
      </div>

      {folder && (
        <div class="folder-actions">
          <button
            type="button"
            class="btn small"
            data-testid="photos-folder-exclude"
            disabled={busy}
            onClick={() => apply({ excluded: true, photo_ids: [], folder }, true)}
          >
            Don't share this folder
          </button>
          <button
            type="button"
            class="btn small"
            data-testid="photos-folder-include"
            disabled={busy}
            onClick={() => apply({ excluded: false, photo_ids: [], folder }, true)}
          >
            Share this folder again
          </button>
          <span class="muted small">Photos added to this folder later are shared until you mark them.</span>
        </div>
      )}

      <div class="selection-bar" data-testid="photos-selection">
        <button
          type="button"
          class="btn small ghost"
          data-testid="photos-select-page"
          disabled={items.length === 0}
          onClick={() => setSel({ ids: new Set(items.map((p) => p.id)), anchor: null })}
        >
          Select all on this page
        </button>
        {n > 0 && (
          <>
            <span class="selection-count">{n} selected</span>
            <button
              type="button"
              class="btn small primary"
              data-testid="photos-exclude-selected"
              disabled={busy}
              onClick={() => apply({ excluded: true, photo_ids: selectedIds, folder: null }, true)}
            >
              Don't share selected ({n})
            </button>
            <button
              type="button"
              class="btn small"
              data-testid="photos-include-selected"
              disabled={busy}
              onClick={() => apply({ excluded: false, photo_ids: selectedIds, folder: null }, true)}
            >
              Share selected again ({n})
            </button>
            <button type="button" class="btn small ghost" data-testid="photos-clear" onClick={() => setSel(NO_SELECTION)}>
              Clear selection
            </button>
          </>
        )}
      </div>

      <p class="photos-status" role="status" data-testid="photos-status">
        {status}
      </p>
      {error && (
        <p class="error" role="alert">
          {error}
        </p>
      )}

      {page.error && !page.data ? (
        <p class="error">{errorText(page.error)}</p>
      ) : !page.data ? (
        <p class="muted small">Loading photos…</p>
      ) : total === 0 ? (
        <p class="photos-empty muted">
          {filter === 'excluded'
            ? 'Every photo is shared with guests.'
            : filter === 'shared'
              ? 'None of these photos are shared with guests.'
              : folder
                ? 'There are no photos in this folder.'
                : 'Index the photos first.'}
        </p>
      ) : (
        <div class="photo-grid">
          {items.map((p, i) => {
            const selected = sel.ids.has(p.id);
            return (
              <div
                key={p.id}
                class={'photo-tile' + (selected ? ' selected' : '') + (p.excluded ? ' excluded' : '')}
                data-testid="admin-photo"
                data-photo-id={p.id}
                data-excluded={String(p.excluded)}
                title={p.rel_path}
                onClick={(e) => clickTile(i, e.shiftKey)}
              >
                <button type="button" class="photo-select" aria-pressed={selected} aria-label={p.rel_path}>
                  <img src={api.eventPhotoThumbUrl(event.id, p.id)} alt="" loading="lazy" draggable={false} />
                </button>
                <span class="photo-check" aria-hidden="true" />
                {p.excluded && <span class="photo-badge">Not shared</span>}
                <button
                  type="button"
                  class="photo-toggle"
                  data-testid="photo-toggle"
                  title={p.excluded ? 'Share again' : "Don't share"}
                  aria-label={p.excluded ? `Share ${p.rel_path} again` : `Don't share ${p.rel_path}`}
                  disabled={busy}
                  onClick={(e) => {
                    e.stopPropagation();
                    void apply({ excluded: !p.excluded, photo_ids: [p.id], folder: null }, false);
                  }}
                >
                  <EyeIcon off={p.excluded} />
                </button>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

/** An eye (shared with guests), or a struck-through eye (not shared). */
function EyeIcon({ off }: { off: boolean }) {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M2 12s3.6-6.5 10-6.5S22 12 22 12s-3.6 6.5-10 6.5S2 12 2 12z" />
      <circle cx="12" cy="12" r="2.8" />
      {off && <path d="M4 4l16 16" />}
    </svg>
  );
}

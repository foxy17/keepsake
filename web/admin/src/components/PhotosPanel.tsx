import { HighlightsPicker } from './HighlightsPicker';
import { Enlarge } from './Enlarge';
import type { AdminPhoto, EventAdmin, ExclusionRequest, PhotoFilter } from '@photofinder/shared';
import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { errorText, useApi, usePoll } from '../api';
import { plural } from '../lib/format';
import { Dialog } from '@photofinder/shared/navigation';
import { AnalysisPanel, folderLabel } from './AnalysisPanel';
import { CoverPreview } from './CoverPicker';
import { AddToFolder } from './ShareFolders';
import './PhotosPanel.css';
import './PhotosPanel.hidden.css';

const PAGE = 200;
const BANNER_UPDATED = 'Event banner updated.';

const FILTERS: { value: PhotoFilter; label: string }[] = [
  { value: 'all', label: 'All photos' },
  { value: 'shared', label: 'Shared with guests' },
  { value: 'excluded', label: 'Not shared' },
  { value: 'all_hidden', label: 'Hidden from All photos' },
  { value: 'in_burst', label: 'In a burst' },
  { value: 'hidden', label: 'Hidden' },
];

/** What an empty page says, by filter. */
function emptyText(filter: PhotoFilter, folder: string): string {
  switch (filter) {
    case 'excluded':
      return 'Every photo is shared with guests.';
    case 'shared':
      return 'None of these photos are shared with guests.';
    case 'all_hidden':
      return 'You haven’t hidden any photos from All photos.';
    case 'in_burst':
      return 'None of these photos are in a burst. Bursts are found when the photos are analysed.';
    case 'hidden':
      return 'None of these photos are hidden as bad shots.';
    default:
      return folder ? 'There are no photos in this folder.' : 'Index the photos first.';
  }
}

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
  /**
   * Id of the last clicked photo, where a shift-click range starts. An id, not a place on the page:
   * a toggle under a filter can take tiles off the page and move the rest up.
   */
  anchor: number | null;
}
const NO_SELECTION: Selection = { ids: new Set(), anchor: null };

/** Smooth scrolling, unless the system asks for less motion. */
function scrollBehavior(): ScrollBehavior {
  return window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth';
}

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
  const [confirmShare, setConfirmShare] = useState(false);
  /** The photo whose analysis is open, or null. */
  const [analysisOf, setAnalysisOf] = useState<number | null>(null);
  const gridRef = useRef<HTMLDivElement>(null);
  /** Set by the pager below the grid: bring the top of the next page into view once it is shown. */
  const scrollToGrid = useRef(false);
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

  // A layout effect: a deferred one left over from the page before could fire first, on the old grid.
  useLayoutEffect(() => {
    if (page.data && scrollToGrid.current) {
      scrollToGrid.current = false;
      gridRef.current?.scrollIntoView?.({ block: 'start', behavior: scrollBehavior() });
    }
  }, [page.data]);

  function view(next: { filter?: PhotoFilter; folder?: string; offset?: number }) {
    if (next.filter !== undefined) setFilter(next.filter);
    if (next.folder !== undefined) setFolder(next.folder);
    setConfirmShare(false);
    setOffset(next.offset ?? 0);
    setSel(NO_SELECTION);
    setStatus('');
  }

  /** A new selection: the result of the last change no longer describes what is selected. */
  function select(next: Selection | ((prev: Selection) => Selection)) {
    setSel(next);
    setStatus('');
    setError(null);
  }

  function clickTile(index: number, shift: boolean) {
    const id = items[index].id;
    select((prev) => {
      const ids = new Set(prev.ids);
      // An anchor no longer on the page makes this a plain click.
      const anchor = shift && prev.anchor !== null ? items.findIndex((p) => p.id === prev.anchor) : -1;
      if (anchor >= 0) {
        const [from, to] = anchor < index ? [anchor, index] : [index, anchor];
        for (let i = from; i <= to; i++) ids.add(items[i].id);
      } else if (ids.has(id)) {
        ids.delete(id);
      } else {
        ids.add(id);
      }
      return { ids, anchor: id };
    });
  }

  /** Shows a hidden shot to guests again (`unhidden`), or hides it again; it stays in the Hidden filter either way. */
  async function setUnhidden(photoId: number, unhidden: boolean) {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      const r = await api.setUnhidden(event.id, [photoId], unhidden);
      setStatus(r.changed === 0 ? 'Nothing changed.' : unhidden ? 'Shown to guests again.' : 'Hidden from guests again.');
      page.reload();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  async function apply(body: ExclusionRequest, clearSelection: boolean) {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      const r = await api.setExclusion(event.id, body);
      setExcludedCount(r.excluded_count);
      if (body.all_only && r.changed) {
        const action = body.excluded ? 'hidden from' : 'restored to';
        setStatus(`${plural(r.changed, 'photo')} ${action} All photos.${r.cover_cleared ? ' The public banner was cleared.' : ''}`);
      } else {
        setStatus(changeLine(r.changed, body.excluded, r.cover_cleared));
      }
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

  // Split the selection by what each action would change: hiding a photo that is already hidden does nothing.
  const selected = items.filter((p) => sel.ids.has(p.id));
  const toHide = selected.filter((p) => !p.excluded).map((p) => p.id);
  const toShare = selected.filter((p) => p.excluded).map((p) => p.id);
  const fromAll = selected.filter((p) => !p.excluded && !p.all_hidden).map((p) => p.id);
  const intoAll = selected.filter((p) => !p.excluded && p.all_hidden).map((p) => p.id);
  const n = selected.length;
  const [actionsOpen, setActionsOpen] = useState(false);
  useEffect(() => { if (!n) setActionsOpen(false); }, [n]);
  const banner = n === 1 && !selected[0].excluded && !selected[0].all_hidden ? selected[0].id : null;
  const summary = plural(event.photo_count, 'photo') + (excludedCount > 0 ? ` · ${excludedCount.toLocaleString('en')} not shared` : '');
  const total = page.data?.total ?? 0;
  const folderInfo = folder ? folders.data?.find((f) => f.path === folder) : undefined;
  const nextOffset = page.data?.next_offset ?? null;

  async function setBrowsing(allow: boolean) {
    setBusy(true);
    setError(null);
    try {
      await api.patchEvent(event.id, { allow_all_photos: allow });
      onChange();
      setStatus(allow ? 'All photos is available to guests.' : 'All photos is off for guests.');
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  async function setBanner() {
    if (busy || banner === null || banner === event.cover_photo_id) return;
    setBusy(true);
    setError(null);
    try {
      await api.patchEvent(event.id, { cover_photo_id: banner });
      setStatus(BANNER_UPDATED);
      onChange();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  function shareFolder() {
    // Sharing a folder again also shares photos in it that were marked one by one: say how many first.
    if (folderInfo && folderInfo.excluded_count > 0) setConfirmShare(true);
    else void apply({ excluded: false, photo_ids: [], folder }, true);
  }

  return (
    <div class="card photos-panel">
      <div class="row space photos-heading">
        <h2 data-testid="photos-summary">{summary}</h2>
        <details class="photo-visibility">
          <summary>Guest visibility · All photos {event.allow_all_photos ? 'on' : 'off'}</summary>
          <label class="check">
            <input type="checkbox" checked={event.allow_all_photos} disabled={busy} data-testid="photos-allow-all"
              onChange={(e) => void setBrowsing(e.currentTarget.checked)} />
            Show the “All photos” tab to guests
          </label>
          <p class="muted small">Hide removes a photo everywhere. Hide from All photos also removes it from Highlights, but keeps it available in selfie matches and private links.</p>
          <p class="muted small">Select one shared photo to set the banner. Anyone with the link can see it before sign-in. Hiding the banner clears it.</p>
        </details>
      </div>

      <div class="photos-toolbar">
        <div class="photos-filters">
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
                    {folderLabel(f.path)} ({f.photo_count}, {f.excluded_count} not shared)
                  </option>
                ))}
              </select>
            </label>
          )}
        </div>
        <button
          type="button"
          class="btn small"
          data-testid="photos-select-page"
          disabled={items.length === 0}
          onClick={() => select({ ids: new Set(items.map((p) => p.id)), anchor: null })}
        >
          Select all on this page
        </button>
        {total > PAGE && (
          <Pager where="top" offset={offset} total={total} nextOffset={nextOffset} onPage={(o) => view({ offset: o })} />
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
            onClick={shareFolder}
          >
            Share this folder again
          </button>
          <span class="muted small">Photos added to this folder later are shared until you mark them.</span>
        </div>
      )}
      {confirmShare && folderInfo && (
        <Dialog title="Share this folder again?" onClose={() => setConfirmShare(false)}>
          <p>
            {folderInfo.photo_count === 1
              ? `This shares the photo in "${folderLabel(folderInfo.path)}" with guests. `
              : `This shares all ${plural(folderInfo.photo_count, 'photo')} in "${folderLabel(folderInfo.path)}" with guests. `}
            {folderInfo.excluded_count.toLocaleString('en')} of them {folderInfo.excluded_count === 1 ? 'is' : 'are'} not
            shared now, including any you marked one by one.
          </p>
          <div class="dialog-actions">
            <button type="button" class="btn ghost" data-testid="dialog-cancel" onClick={() => setConfirmShare(false)}>
              Cancel
            </button>
            <button
              type="button"
              class="btn primary"
              data-testid="dialog-confirm"
              disabled={busy}
              onClick={() => {
                setConfirmShare(false);
                void apply({ excluded: false, photo_ids: [], folder }, true);
              }}
            >
              Share again
            </button>
          </div>
        </Dialog>
      )}

      <p class="photos-status" role="status" data-testid="photos-status">
        {status}
      </p>
      {status === BANNER_UPDATED && banner !== null && banner === event.cover_photo_id &&
        <CoverPreview key={banner} event={event} cover={banner} />}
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
        <p class="photos-empty muted">{emptyText(filter, folder)}</p>
      ) : (
        <>
          <div class="photo-grid" ref={gridRef}>
            {items.map((p, i) => {
              const selected = sel.ids.has(p.id);
              // Guest uploads read "Guest uploads/…" in the tooltip and the screen-reader labels.
              const name = folderLabel(p.rel_path);
              return (
                <div
                  key={p.id}
                  class={'photo-tile' + (selected ? ' selected' : '') + (p.excluded ? ' excluded' : '')}
                  data-testid="admin-photo"
                  data-photo-id={p.id}
                  data-excluded={String(p.excluded)}
                  title={name}
                  onClick={(e) => clickTile(i, e.shiftKey)}
                >
                  <div class="photo-image">
                    <button type="button" class="photo-select" aria-pressed={selected} aria-label={name}>
                      <img src={api.eventPhotoThumbUrl(event.id, p.id)} alt="" loading="lazy" draggable={false} />
                    </button>
                    <Enlarge eventId={event.id} id={p.id} name={name} page={() => items.map(item => item.id)} />
                    <span class="photo-check" aria-hidden="true" />
                    {p.excluded && <span class="photo-badge">Not shared</span>}
                    {!p.excluded && p.all_hidden && <span class="photo-badge">Hidden from All</span>}
                    {!p.excluded && event.cover_photo_id === p.id && <span class="photo-badge">Banner</span>}
                    {filter === 'hidden' && p.hidden && !p.all_hidden && (
                      <div class="photo-unhide">
                        {p.unhidden && <span class="photo-unhide-note">Shown again by you</span>}
                        <button
                          type="button"
                          class="photo-unhide-btn"
                          data-testid={p.unhidden ? 'photo-hide-again' : 'photo-unhide'}
                          aria-label={p.unhidden ? `Hide ${name} again` : `Show ${name} to guests`}
                          disabled={busy}
                          onClick={(e) => {
                            e.stopPropagation();
                            void setUnhidden(p.id, !p.unhidden);
                          }}
                        >
                          {p.unhidden ? 'Hide again' : 'Show to guests'}
                        </button>
                      </div>
                    )}
                  </div>
                  <div class="photo-actions">
                    <button
                      type="button"
                      class="photo-toggle"
                      data-testid="photo-toggle"
                      title={p.excluded ? 'Share again' : "Don't share"}
                      aria-label={p.excluded ? `Share ${name} again` : `Don't share ${name}`}
                      disabled={busy}
                      onClick={(e) => {
                        e.stopPropagation();
                        void apply({ excluded: !p.excluded, photo_ids: [p.id], folder: null }, false);
                      }}
                    >
                      {p.excluded ? 'Share' : 'Hide'}
                    </button>
                    <button
                      type="button"
                      class="photo-analysis"
                      data-testid="photo-analysis"
                      aria-label={`Analysis of ${name}`}
                      onClick={(e) => {
                        e.stopPropagation();
                        setAnalysisOf(p.id);
                      }}
                    >
                      Analysis
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
          {total > PAGE && (
            <Pager
              where="bottom"
              offset={offset}
              total={total}
              nextOffset={nextOffset}
              onPage={(o) => {
                scrollToGrid.current = true;
                view({ offset: o });
              }}
            />
          )}
        </>
      )}
      <div class="selection-bar" data-testid="photos-selection" hidden={!n} aria-label="Selected photos" role="group" aria-busy={busy}>
        <span class="selection-count" data-testid="photos-selected">
          {n > 0 ? `${n.toLocaleString('en')} selected` : ''}
        </span>
        <button type="button" class="btn small photo-action-toggle" aria-expanded={actionsOpen}
          aria-controls="selected-photo-actions" onClick={() => setActionsOpen(!actionsOpen)}>
          {actionsOpen ? 'Close' : 'Actions'}
        </button>
        <div class="selected-actions" id="selected-photo-actions">
          {!!n && fromAll.length === n && !busy && (
            <HighlightsPicker event={event} shortcut addIds={fromAll} onPublish={() => {
              select(NO_SELECTION);
              setStatus('Highlights saved.');
              onChange();
            }} />
          )}
          <AddToFolder eventId={event.id} ids={toHide} disabled={busy || toHide.length !== n} onDone={() => select(NO_SELECTION)} />
          <button
            type="button"
            class="btn small"
            data-testid="photos-exclude-selected"
            disabled={busy || toHide.length === 0}
            onClick={() => apply({ excluded: true, photo_ids: toHide, folder: null }, true)}
          >
            {toHide.length > 0 ? `Hide ${plural(toHide.length, 'photo')}` : 'Hide'}
          </button>
          <button
            type="button"
            class="btn small"
            data-testid="photos-include-selected"
            disabled={busy || toShare.length === 0}
            onClick={() => apply({ excluded: false, photo_ids: toShare, folder: null }, true)}
          >
            {toShare.length > 0 ? `Share ${plural(toShare.length, 'photo')}` : 'Share'}
          </button>
          <button type="button" class="btn small" data-testid="photos-hide-all" disabled={busy || !fromAll.length}
            onClick={() => apply({ excluded: true, all_only: true, photo_ids: fromAll, folder: null }, true)}>
            Hide from All photos
          </button>
          <button type="button" class="btn small" data-testid="photos-show-all" disabled={busy || !intoAll.length}
            onClick={() => apply({ excluded: false, all_only: true, photo_ids: intoAll, folder: null }, true)}>
            Restore to All photos
          </button>
          <button type="button" class="btn small" data-testid="photos-set-banner"
            disabled={busy || banner === null || banner === event.cover_photo_id} onClick={setBanner}>
            Set banner
          </button>
        </div>
        <button
          type="button"
          class="btn small ghost"
          data-testid="photos-clear"
          disabled={n === 0}
          onClick={() => select(NO_SELECTION)}
        >
          Clear
        </button>
      </div>

      {analysisOf !== null && <AnalysisPanel event={event} photoId={analysisOf} onClose={() => setAnalysisOf(null)} />}
    </div>
  );
}

/** Previous / Next with the range shown; the Photos tab puts one above the grid and one below it. */
function Pager(props: {
  where: 'top' | 'bottom';
  offset: number;
  total: number;
  nextOffset: number | null;
  onPage: (offset: number) => void;
}) {
  const { offset, total, nextOffset, onPage } = props;
  return (
    <div class={`row pager pager-${props.where}`} data-testid={`photos-pager-${props.where}`}>
      <button
        type="button"
        class="btn small ghost"
        data-testid="photos-prev"
        disabled={offset === 0}
        onClick={() => onPage(Math.max(0, offset - PAGE))}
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
        disabled={nextOffset === null}
        onClick={() => nextOffset !== null && onPage(nextOffset)}
      >
        Next →
      </button>
    </div>
  );
}

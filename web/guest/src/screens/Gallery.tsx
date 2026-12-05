import type { EventPublic, GuestPage, PhotoItem, Scope } from '@photofinder/shared';
import { useCallback, useEffect, useRef, useState } from 'preact/hooks';
import { ALL_PHOTOS_OFF, ApiError, DOWNLOADS_OFF, errorMessage, type GuestApi } from '../api';
import type { SessionErrorHandler } from '../app';
import { PhotoGrid } from '../components/PhotoGrid';
import { SelectBar } from '../components/SelectBar';
import { Viewer } from '../components/Viewer';
import { Selection } from '../lib/selection';

export const PAGE_SIZE = 60;
export const ADJUST_MAX = 2;

const EMPTY_MINE = 'No photos of you yet. Try "Show more", or check back later if photos are still being added.';

interface Props {
  api: GuestApi;
  event: EventPublic;
  onSessionError: SessionErrorHandler;
  onRetake(): void;
  onPage(page: GuestPage): void;
}

interface ListState {
  items: PhotoItem[];
  total: number;
  next: number | null;
  loaded: boolean;
}

const EMPTY_LIST: ListState = { items: [], total: 0, next: null, loaded: false };

const clampAdjust = (n: number) => Math.max(-ADJUST_MAX, Math.min(ADJUST_MAX, Math.round(n)));
const adjustKey = (slug: string) => `pf-adjust:${slug}`;

function readAdjust(slug: string): number {
  try {
    const n = Number(localStorage.getItem(adjustKey(slug)));
    return Number.isFinite(n) ? clampAdjust(n) : 0;
  } catch {
    return 0;
  }
}

function writeAdjust(slug: string, n: number) {
  try {
    localStorage.setItem(adjustKey(slug), String(n));
  } catch {
    // Private mode or storage full: the setting just won't survive a reload.
  }
}

/** Let the browser stream the zip itself: a plain form POST to the zip route. */
function postZip(action: string, ids: number[]) {
  const form = document.createElement('form');
  form.method = 'post';
  form.action = action;
  form.hidden = true;
  const input = document.createElement('input');
  input.type = 'hidden';
  input.name = 'ids';
  input.value = ids.join(',');
  form.appendChild(input);
  document.body.appendChild(form);
  form.submit();
  form.remove();
}

export function Gallery({ api, event, onSessionError, onRetake, onPage }: Props) {
  const [tab, setTab] = useState<Scope>('mine');
  const [adjust, setAdjust] = useState(() => readAdjust(event.slug));
  const [list, setList] = useState<ListState>(EMPTY_LIST);
  const [loading, setLoading] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  // offset says what Try again re-requests: 0 restarts the list, otherwise the failed next page.
  const [error, setError] = useState<{ message: string; offset: number } | null>(null);
  // The owner can turn these off while a guest is browsing; the server's refusal flips them.
  const [allOff, setAllOff] = useState(!event.allow_all_photos);
  const [downloadsOff, setDownloadsOff] = useState(event.download_mode === 'none');
  const [selecting, setSelecting] = useState(false);
  const [selection, setSelection] = useState(() => new Selection());
  const [selectingAll, setSelectingAll] = useState(false);
  const [viewer, setViewer] = useState<number | null>(null);
  const [toast, setToast] = useState<string | null>(null);
  const request = useRef(0);
  const busy = useRef(false);

  const canDownload = !downloadsOff;
  const scope: Scope = allOff ? 'mine' : tab;

  /** Errors the gallery recovers from by itself. Returns true when handled. */
  function recover(e: unknown): boolean {
    if (onSessionError(e)) return true;
    if (!(e instanceof ApiError)) return false;
    if (e.code === 'all_photos_disabled') {
      setAllOff(true);
      setTab('mine');
      setList(EMPTY_LIST);
      setViewer(null);
      stopSelecting();
      setToast(ALL_PHOTOS_OFF);
      return true;
    }
    if (e.code === 'downloads_disabled') {
      setDownloadsOff(true);
      stopSelecting();
      setToast(DOWNLOADS_OFF);
      return true;
    }
    return false;
  }
  const recoverRef = useRef(recover);
  recoverRef.current = recover;

  const fetchPage = useCallback(
    async (offset: number) => {
      const id = offset === 0 ? ++request.current : request.current;
      busy.current = true;
      setLoading(true);
      if (offset === 0) setRefreshing(true);
      setError(null);
      try {
        const page = await api.photos({ scope, offset, limit: PAGE_SIZE, adjust });
        if (id !== request.current) return;
        setList((prev) => ({
          items: offset === 0 ? page.items : [...prev.items, ...page.items],
          total: page.total,
          next: page.next_offset,
          loaded: true,
        }));
      } catch (e) {
        if (id !== request.current || recoverRef.current(e)) return;
        setError({ message: errorMessage(e), offset });
      } finally {
        if (id === request.current) {
          busy.current = false;
          setLoading(false);
          setRefreshing(false);
        }
      }
    },
    [api, scope, adjust],
  );

  useEffect(() => {
    void fetchPage(0);
  }, [fetchPage]);

  useEffect(() => {
    onPage(viewer !== null ? 'viewer' : scope);
  }, [viewer, scope, onPage]);

  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(null), 4000);
    return () => clearTimeout(t);
  }, [toast]);

  const loadMore = useCallback(() => {
    if (busy.current || list.next === null) return;
    void fetchPage(list.next);
  }, [fetchPage, list.next]);

  function switchTab(next: Scope) {
    if (next === tab) return;
    setTab(next);
    setList(EMPTY_LIST);
    stopSelecting();
    (document.scrollingElement ?? document.documentElement).scrollTop = 0;
  }

  function changeAdjust(delta: number) {
    const next = clampAdjust(adjust + delta);
    if (next === adjust) return;
    writeAdjust(event.slug, next);
    setAdjust(next);
    stopSelecting();
  }

  function stopSelecting() {
    setSelecting(false);
    setSelection(new Selection());
  }

  async function selectAll() {
    setSelectingAll(true);
    try {
      const { ids } = await api.photoIds(scope, adjust);
      setSelection((s) => s.selectAll(ids));
    } catch (e) {
      if (!recover(e)) setToast(errorMessage(e));
    } finally {
      setSelectingAll(false);
    }
  }

  function download() {
    if (selection.count === 0) return;
    postZip(api.zipUrl(), selection.ids);
    setToast(`Preparing ${selection.count === 1 ? '1 photo' : `${selection.count} photos`}. Your download will start shortly.`);
    stopSelecting();
  }

  const countText = list.loaded ? (list.total === 1 ? '1 photo' : `${list.total} photos`) : ' ';
  const initialLoad = loading && !list.loaded;

  return (
    <div class={`gallery${selecting ? ' has-selectbar' : ''}`}>
      <header class="topbar">
        <div class="topbar-row">
          <span class="topbar-title">{event.name}</span>
          {canDownload && (
            <button
              type="button"
              class="link-btn topbar-action"
              data-testid="select-toggle"
              aria-pressed={selecting}
              onClick={() => (selecting ? stopSelecting() : setSelecting(true))}
              disabled={!list.items.length && !selecting}
            >
              {selecting ? 'Cancel' : 'Select'}
            </button>
          )}
        </div>
        <div class="tabs" role="tablist">
          <button
            type="button"
            role="tab"
            class="tab"
            data-testid="tab-mine"
            aria-selected={scope === 'mine'}
            onClick={() => switchTab('mine')}
          >
            Your photos
          </button>
          {!allOff && (
            <button
              type="button"
              role="tab"
              class="tab"
              data-testid="tab-all"
              aria-selected={scope === 'all'}
              onClick={() => switchTab('all')}
            >
              All photos
            </button>
          )}
        </div>
      </header>

      <section class="toolbar">
        <div class="toolbar-row">
          <span class="photo-count" data-testid="photo-count">
            {countText}
          </span>
          {scope === 'mine' && (
            <div class="adjust" role="group" aria-label="How many matches to show">
              <button
                type="button"
                class="chip"
                data-testid="show-fewer"
                onClick={() => changeAdjust(-1)}
                disabled={adjust <= -ADJUST_MAX}
              >
                Show fewer
              </button>
              <button
                type="button"
                class="chip"
                data-testid="show-more"
                onClick={() => changeAdjust(1)}
                disabled={adjust >= ADJUST_MAX}
              >
                Show more
              </button>
            </div>
          )}
        </div>
        {scope === 'mine' && (
          <button type="button" class="link-btn retake" data-testid="retake" onClick={onRetake}>
            Not you? Retake selfie
          </button>
        )}
      </section>

      {error && (
        <div class="alert gallery-alert" role="alert">
          <span>{error.message}</span>
          <button type="button" class="link-btn" onClick={() => void fetchPage(error.offset)}>
            Try again
          </button>
        </div>
      )}

      {initialLoad ? (
        <div class="grid" aria-busy="true">
          {Array.from({ length: 15 }, (_, i) => (
            <div key={i} class="tile skeleton" />
          ))}
        </div>
      ) : list.loaded && list.items.length === 0 ? (
        <div class="empty">
          <div class="empty-icon" aria-hidden="true">
            <svg viewBox="0 0 48 48" width="40" height="40">
              <rect x="6" y="11" width="36" height="28" rx="5" fill="none" stroke="currentColor" stroke-width="2.4" />
              <circle cx="24" cy="25" r="7" fill="none" stroke="currentColor" stroke-width="2.4" />
              <path d="M17 11l2.5-4h9L31 11" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linejoin="round" />
            </svg>
          </div>
          <p>{scope === 'mine' ? EMPTY_MINE : 'No photos have been added yet. Check back soon.'}</p>
        </div>
      ) : (
        <div class={refreshing ? 'is-refreshing' : undefined}>
          <PhotoGrid
            items={list.items}
            thumbUrl={api.thumbUrl}
            selecting={selecting}
            selection={selection}
            hasMore={list.next !== null}
            onOpen={setViewer}
            onToggle={(id) => setSelection((s) => s.toggle(id))}
            onLoadMore={loadMore}
          />
        </div>
      )}

      {selecting && (
        <SelectBar count={selection.count} busy={selectingAll} onSelectAll={selectAll} onDownload={download} />
      )}

      {toast && (
        <div class="toast" role="status">
          {toast}
        </div>
      )}

      {viewer !== null && list.items[viewer] && (
        <Viewer
          items={list.items}
          index={viewer}
          total={list.total}
          hasMore={list.next !== null}
          thumbUrl={api.thumbUrl}
          previewUrl={api.previewUrl}
          downloadUrl={canDownload ? api.downloadUrl : null}
          onIndex={setViewer}
          onClose={() => setViewer(null)}
          onNeedMore={loadMore}
          onDownloadError={(e) => {
            if (!recover(e)) setToast(errorMessage(e));
          }}
        />
      )}
    </div>
  );
}

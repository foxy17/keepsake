import type { EventPublic, GuestPage, PhotoItem, Scope } from '@photofinder/shared';
import { useCallback, useEffect, useRef, useState } from 'preact/hooks';
import { ALL_PHOTOS_OFF, ApiError, errorMessage, type GuestApi } from '../api';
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
  /** The event's exclusion revision from the heartbeat; a change means the owner changed which photos are shared. */
  photosRev: number | null;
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

export function Gallery({ api, event, onSessionError, onRetake, onPage, photosRev }: Props) {
  const [tab, setTab] = useState<Scope>('mine');
  const [adjust, setAdjust] = useState(() => readAdjust(event.slug));
  const [list, setList] = useState<ListState>(EMPTY_LIST);
  const [loading, setLoading] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  // offset says what Try again re-requests: 0 restarts the list, otherwise the failed next page.
  const [error, setError] = useState<{ message: string; offset: number } | null>(null);
  // The owner can turn All photos off while a guest is browsing; the server's refusal flips this.
  const [allOff, setAllOff] = useState(!event.allow_all_photos);
  const [selecting, setSelecting] = useState(false);
  const [selection, setSelection] = useState(() => new Selection());
  const [selectingAll, setSelectingAll] = useState(false);
  const [viewer, setViewer] = useState<number | null>(null);
  const [toast, setToast] = useState<string | null>(null);
  const request = useRef(0);
  const busy = useRef(false);
  // The first revision seen is the baseline; a later, different one marks the list stale.
  const seenRev = useRef<number | null>(null);
  const [stale, setStale] = useState(false);

  const canDownload = event.download_mode !== 'none';
  const scope: Scope = allOff ? 'mine' : tab;

  // Read after an await, so the answer is applied to what is on screen by then.
  const latest = useRef({ list, viewer, scope, adjust });
  latest.current = { list, viewer, scope, adjust };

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
    return false;
  }
  const recoverRef = useRef(recover);
  recoverRef.current = recover;

  /** Loads a page. `followViewer` (offset 0 only) keeps an open viewer on its photo, or closes it if the photo is gone. */
  const fetchPage = useCallback(
    async (offset: number, followViewer = false) => {
      const id = offset === 0 ? ++request.current : request.current;
      busy.current = true;
      setLoading(true);
      if (offset === 0) setRefreshing(true);
      setError(null);
      try {
        const page = await api.photos({ scope, offset, limit: PAGE_SIZE, adjust });
        if (id !== request.current) return;
        if (followViewer) {
          const { list: shown, viewer: open } = latest.current;
          const openId = open !== null ? shown.items[open]?.id : undefined;
          if (openId !== undefined) {
            const at = page.items.findIndex((p) => p.id === openId);
            setViewer(at >= 0 ? at : null);
          }
        }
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
    if (photosRev === null || photosRev === seenRev.current) return;
    const first = seenRev.current === null;
    seenRev.current = photosRev;
    if (!first) setStale(true);
  }, [photosRev]);

  /**
   * The owner stopped (or started) sharing some photos: drop the withdrawn ones from what is
   * loaded without a reload, or start the list over when photos were added before its end.
   */
  const syncShared = useCallback(async () => {
    const token = request.current;
    let ids: number[];
    try {
      ids = (await api.photoIds(scope, adjust)).ids;
    } catch (e) {
      recoverRef.current(e);
      return;
    }
    const now = latest.current;
    if (token !== request.current || now.scope !== scope || now.adjust !== adjust) return;
    const shared = new Set(ids);
    const kept = now.list.items.filter((p) => shared.has(p.id));
    const openId = now.viewer !== null ? now.list.items[now.viewer]?.id : undefined;
    setSelection((s) => s.keepOnly(ids));
    if (kept.every((p, i) => p.id === ids[i])) {
      // A next page still on its way (or its Try again) counted offsets in the old list: drop it.
      request.current += 1;
      busy.current = false;
      setLoading(false);
      setError(null);
      setList({ items: kept, total: ids.length, next: kept.length < ids.length ? kept.length : null, loaded: true });
      if (openId !== undefined) {
        const at = kept.findIndex((p) => p.id === openId);
        setViewer(at >= 0 ? at : null);
      }
    } else {
      if (openId !== undefined && !shared.has(openId)) setViewer(null);
      void fetchPage(0, true);
    }
  }, [api, scope, adjust, fetchPage]);

  // Sync once the list is loaded and no restart is under way (a restart brings fresh data anyway).
  useEffect(() => {
    if (!stale || !list.loaded || refreshing) return;
    setStale(false);
    void syncShared();
  }, [stale, list.loaded, refreshing, syncShared]);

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
        />
      )}
    </div>
  );
}

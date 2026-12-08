import type { EventPublic, GuestPage, PhotoItem, PhotoPage, Scope } from '@photofinder/shared';
import { Dialog, Icon, usePhoneLayout } from '@photofinder/shared/navigation';
import { useCallback, useEffect, useRef, useState } from 'preact/hooks';
import { ALL_PHOTOS_OFF, ApiError, errorMessage, type GuestApi } from '../api';
import type { SessionErrorHandler } from '../app';
import { PhotoGrid } from '../components/PhotoGrid';
import { SelectBar } from '../components/SelectBar';
import { UploadSheet } from '../components/UploadSheet';
import { Viewer } from '../components/Viewer';
import { DOWNLOADS_CLOSED } from '../lib/closed';
import type { UploadQueue } from '../lib/uploadQueue';
import { flatten, Selection } from '../lib/selection';
import type { ThumbStore } from '../lib/thumbStore';
import './Gallery.css';
import './Gallery.cleanup.css';

export const PAGE_SIZE = 60;
/** The most tiles one `GET /photos` returns (the server's `PAGE_MAX`). */
export const PAGE_MAX = 200;
export const ADJUST_MAX = 2;

const EMPTY_MINE = 'No photos of you yet. Try "Show more", or check back later if photos are still being added.';

/** One heartbeat's exclusion revision. A new object every beat, so a repeated revision still re-runs the check. */
export interface PhotosRev {
  rev: number;
}

interface Props {
  api: GuestApi;
  event: EventPublic;
  onSessionError: SessionErrorHandler;
  onRetake(): void;
  onPage(page: GuestPage): void;
  /** The event's exclusion revision from the heartbeat; a change means the owner changed which photos are shared. */
  photosRev: PhotosRev | null;
  /** Loads and keeps thumbnails in batches; null when the API has no batch route. */
  store?: ThumbStore | null;
}

interface ListState {
  /** Tiles: a collapsed burst is one, with its other frames in `similar`. */
  items: PhotoItem[];
  /** Tiles in the whole list. */
  total: number;
  next: number | null;
  loaded: boolean;
  /** Every frame in the list, collapsed ones included; only when cleanup is on. */
  allCount?: number;
  /** Shots hidden from this list (shown or not); only when cleanup is on. */
  hiddenCount?: number;
}

const EMPTY_LIST: ListState = { items: [], total: 0, next: null, loaded: false };

/** Lists that name only each tile's shown frame in `photoIds`; the guest's own lists name every frame. */
const leadsOnly = (scope: Scope) => scope === 'all' || scope === 'link';

/** The ids of every frame a tile stands for. */
const framesOf = (p: PhotoItem) => [p.id, ...(p.similar ?? []).map((f) => f.id)];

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

export function Gallery({ api, event: given, onSessionError, onRetake, onPage, photosRev, store = null }: Props) {
  const phone = usePhoneLayout();
  const [menu, setMenu] = useState(false);
  const [adding, setAdding] = useState(false);
  // The guest's photos on their way: kept while the sheet is closed, so they keep going and a
  // reopened sheet shows them. Leaving the gallery lets the one being sent finish and drops the rest.
  const uploadQueue = useRef<UploadQueue | null>(null);
  useEffect(() => () => uploadQueue.current?.cancel(), []);
  // The event as read again during the visit (downloads closed meanwhile); the app's copy until then.
  const [reread, setReread] = useState<EventPublic | null>(null);
  useEffect(() => setReread(null), [given]);
  const event = reread ?? given;
  useEffect(() => { if (!phone) setMenu(false); }, [phone]);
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
  /** Index into the shown photos: the tiles plus the frames of open bursts. */
  const [viewer, setViewer] = useState<number | null>(null);
  /** Ids of the tiles whose burst is opened in place. */
  const [open, setOpen] = useState<ReadonlySet<number>>(() => new Set());
  /** "Show hidden" in All photos: hidden shots are listed too, marked. */
  const [showHidden, setShowHidden] = useState(false);
  const [toast, setToast] = useState<string | null>(null);
  const request = useRef(0);
  const busy = useRef(false);
  // The first revision seen is the baseline. A later, different one marks the list stale until a refresh
  // lands; a refresh that fails is tried again on the next heartbeat, which repeats the revision.
  const appliedRev = useRef<number | null>(null);
  const latestRev = useRef<number | null>(null);
  const syncing = useRef(false);
  const [stale, setStale] = useState(false);
  // Bumped by every refresh that lands, with the shared ids it brought: a Select all answered from
  // before then is narrowed to them. selectEpoch is bumped whenever selecting stops (tab, adjust, Cancel).
  const syncGen = useRef(0);
  const syncedIds = useRef<number[]>([]);
  const selectEpoch = useRef(0);

  // Downloads that have closed hide the same controls as downloads turned off, with a line saying why.
  const downloadsClosed = event.download_mode !== 'none' && event.downloads_closed === true;
  const canDownload = event.download_mode !== 'none' && !downloadsClosed;
  const scope: Scope = allOff ? 'mine' : tab;
  // Hidden shots are only ever left out of All photos, so only there can they be asked for.
  const hiddenOn = scope === 'all' && showHidden;

  // Read after an await, so the answer is applied to what is on screen by then.
  const latest = useRef({ list, viewer, scope, adjust, selecting, open, hiddenOn });
  latest.current = { list, viewer, scope, adjust, selecting, open, hiddenOn };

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
    if (e.code === 'downloads_closed') {
      // Downloads closed while the link still works: hide the controls now, then read the event again.
      setReread((ev) => ({ ...(ev ?? given), downloads_closed: true }));
      stopSelecting();
      setToast(DOWNLOADS_CLOSED);
      api.event().then(
        (fresh) => setReread({ ...fresh, downloads_closed: fresh.downloads_closed ?? false }),
        () => {},
      );
      return true;
    }
    return false;
  }
  const recoverRef = useRef(recover);
  recoverRef.current = recover;

  /** Loads a page. Resolves to true when the page was put on screen. */
  const fetchPage = useCallback(
    async (offset: number): Promise<boolean> => {
      const id = offset === 0 ? ++request.current : request.current;
      busy.current = true;
      setLoading(true);
      if (offset === 0) setRefreshing(true);
      setError(null);
      try {
        const page = await api.photos({ scope, offset, limit: PAGE_SIZE, adjust, ...(hiddenOn ? { showHidden: true } : {}) });
        if (id !== request.current) return false;
        setList((prev) => ({
          items: offset === 0 ? page.items : [...prev.items, ...page.items],
          total: page.total,
          next: page.next_offset,
          loaded: true,
          allCount: page.all_count,
          hiddenCount: page.hidden_count,
        }));
        return true;
      } catch (e) {
        if (id !== request.current || recoverRef.current(e)) return false;
        setError({ message: errorMessage(e), offset });
        return false;
      } finally {
        if (id === request.current) {
          busy.current = false;
          setLoading(false);
          setRefreshing(false);
        }
      }
    },
    [api, scope, adjust, hiddenOn],
  );

  /**
   * Loads the list again from the top, as far as `want` tiles (what was loaded), in one go: the
   * guest keeps their place. An open viewer stays on its photo, opening the burst it now sits in,
   * or closes if the photo is gone. Resolves to the new tiles once they are on screen.
   */
  const reloadInPlace = useCallback(
    async (want: number): Promise<PhotoItem[] | null> => {
      const id = ++request.current;
      busy.current = true;
      setLoading(true);
      setRefreshing(true);
      setError(null);
      try {
        const items: PhotoItem[] = [];
        let page: PhotoPage;
        let offset = 0;
        do {
          const limit = Math.min(PAGE_MAX, Math.max(PAGE_SIZE, want - items.length));
          page = await api.photos({ scope, offset, limit, adjust, ...(hiddenOn ? { showHidden: true } : {}) });
          if (id !== request.current) return null;
          items.push(...page.items);
          if (page.next_offset === null || page.items.length === 0) break;
          offset = page.next_offset;
        } while (items.length < want);

        const { list: shown, viewer: at0, open: opened } = latest.current;
        const openId = at0 !== null ? flatten(shown.items, opened)[at0]?.id : undefined;
        if (openId !== undefined) {
          let open = opened;
          // The photo may now sit behind a tile's "+N similar": open that burst to keep it in view.
          const holder = items.find((p) => p.id !== openId && p.similar?.some((f) => f.id === openId));
          if (holder && !items.some((p) => p.id === openId) && !open.has(holder.id)) {
            open = new Set(open).add(holder.id);
            setOpen(open);
          }
          const at = flatten(items, open).findIndex((p) => p.id === openId);
          setViewer(at >= 0 ? at : null);
        }
        setList({
          items,
          total: page.total,
          next: page.next_offset,
          loaded: true,
          allCount: page.all_count,
          hiddenCount: page.hidden_count,
        });
        return items;
      } catch (e) {
        if (id !== request.current || recoverRef.current(e)) return null;
        setError({ message: errorMessage(e), offset: 0 });
        return null;
      } finally {
        if (id === request.current) {
          busy.current = false;
          setLoading(false);
          setRefreshing(false);
        }
      }
    },
    [api, scope, adjust, hiddenOn],
  );

  useEffect(() => {
    void fetchPage(0);
  }, [fetchPage]);

  useEffect(() => {
    // Live now knows two lists; the family and link views (Phase 2) count as the guest's own.
    onPage(viewer !== null ? 'viewer' : scope === 'all' ? 'all' : 'mine');
  }, [viewer, scope, onPage]);

  useEffect(() => {
    if (photosRev === null) return;
    latestRev.current = photosRev.rev;
    if (appliedRev.current === null) appliedRev.current = photosRev.rev;
    else if (photosRev.rev !== appliedRev.current && !syncing.current) setStale(true);
  }, [photosRev]);

  /**
   * The owner stopped (or started) sharing, hiding or grouping some photos: drop the withdrawn ones
   * from what is loaded at once, then load what was loaded again in place when the ids alone can't
   * say what the list looks like now (photos came back, or bursts and hidden shots may have changed).
   */
  const syncShared = useCallback(async () => {
    const target = latestRev.current;
    const token = request.current;
    let applied = false;
    syncing.current = true;
    try {
      let ids: number[];
      try {
        ids = (await (hiddenOn ? api.photoIds(scope, adjust, true) : api.photoIds(scope, adjust))).ids;
      } catch (e) {
        // Not applied: the next heartbeat repeats the revision and this runs again.
        recoverRef.current(e);
        return;
      }
      const now = latest.current;
      if (token !== request.current || now.scope !== scope || now.adjust !== adjust || now.hiddenOn !== hiddenOn) return;
      const shared = new Set(ids);
      // A list with bursts or hidden shots: the ids alone can't say how its tiles regroup, so it starts over below.
      const cleaned = now.list.allCount !== undefined || now.list.items.some((p) => p.similar);
      const kept: PhotoItem[] = now.list.items
        .filter((p) => shared.has(p.id))
        .map((p) => {
          // The guest's own lists name every frame: a withdrawn frame leaves its burst now.
          if (!p.similar || leadsOnly(scope)) return p;
          const similar = p.similar.filter((f) => shared.has(f.id));
          const { similar: _gone, ...lead } = p;
          return similar.length > 0 ? { ...p, similar } : lead;
        });
      // A withdrawn photo's thumbnail does not stay on the phone.
      const keptIds = new Set(kept.flatMap(framesOf));
      const withdrawn = now.list.items.flatMap(framesOf).filter((id) => !keptIds.has(id));
      if (withdrawn.length > 0) store?.evict(withdrawn);
      syncGen.current += 1;
      syncedIds.current = ids;
      // In All photos the ids name tiles only: the other frames of the bursts still listed stay selectable.
      const keptFrames = kept.flatMap((p) => (p.similar ?? []).map((f) => f.id));
      setSelection((s) => s.keepOnly(keptFrames.length > 0 ? [...ids, ...keptFrames] : ids));
      // A next page still on its way (or its Try again) counted offsets in the old list: drop it.
      request.current += 1;
      busy.current = false;
      setLoading(false);
      setError(null);
      // Withdrawn photos leave the screen now, even if the reload below fails.
      const inOrder = !cleaned && kept.every((p, i) => p.id === ids[i]);
      // All photos names only each tile's shown frame: photos leaving it may be frames collapsing
      // into a burst (cleanup just turned on), which only the list itself can show.
      const reload = !inOrder || (leadsOnly(scope) && withdrawn.length > 0);
      const openId = now.viewer !== null ? flatten(now.list.items, now.open)[now.viewer]?.id : undefined;
      // In All photos a tile missing from the ids may only have joined a burst: the one open in the
      // viewer stays until the reload says where it went.
      const holding =
        reload && leadsOnly(scope) && openId !== undefined
          ? now.list.items.find((p) => !shared.has(p.id) && framesOf(p).includes(openId))
          : undefined;
      const onScreen = holding ? now.list.items.filter((p) => p === holding || kept.includes(p)) : kept;
      const at = openId !== undefined ? flatten(onScreen, now.open).findIndex((p) => p.id === openId) : -1;
      const viewer = openId !== undefined && at >= 0 ? at : null;
      const pruned: ListState = {
        ...now.list,
        items: onScreen,
        total: cleaned ? now.list.total - (now.list.items.length - onScreen.length) : ids.length,
        next: inOrder && kept.length < ids.length ? kept.length : null,
        loaded: true,
      };
      setList(pruned);
      if (openId !== undefined) setViewer(viewer);
      latest.current = { ...now, list: pruned, viewer: openId !== undefined ? viewer : now.viewer };
      if (reload) {
        const items = await reloadInPlace(now.list.items.length);
        if (!items) return;
        // The tiles may have regrouped: keep what is still listed, the frames of the new bursts included.
        if (leadsOnly(scope)) setSelection((s) => s.keepOnly([...ids, ...items.flatMap((p) => (p.similar ?? []).map((f) => f.id))]));
      }
      appliedRev.current = target;
      applied = true;
    } finally {
      syncing.current = false;
      // The revision moved on while this ran: go again.
      if (applied && latestRev.current !== appliedRev.current) setStale(true);
    }
  }, [api, scope, adjust, hiddenOn, reloadInPlace, store]);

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
    setOpen(new Set());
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

  function toggleHidden() {
    setShowHidden((on) => !on);
    stopSelecting();
  }

  function toggleBurst(id: number) {
    setOpen((was) => {
      const next = new Set(was);
      if (!next.delete(id)) next.add(id);
      return next;
    });
  }

  function stopSelecting() {
    selectEpoch.current += 1;
    setSelecting(false);
    setSelection(new Selection());
  }

  async function selectAll() {
    const asked = { scope, adjust, hiddenOn, epoch: selectEpoch.current, gen: syncGen.current };
    setSelectingAll(true);
    try {
      // The guest's own lists answer with every frame; All photos with each tile's shown frame.
      let { ids } = await (hiddenOn ? api.photoIds(scope, adjust, true) : api.photoIds(scope, adjust));
      const now = latest.current;
      // The guest moved on (tab, Show more/fewer, Show hidden, Cancel): this answer is for a list no longer shown.
      if (
        now.scope !== asked.scope ||
        now.adjust !== asked.adjust ||
        now.hiddenOn !== asked.hiddenOn ||
        selectEpoch.current !== asked.epoch ||
        !now.selecting
      ) return;
      // A refresh landed meanwhile: the answer may predate it, so keep only what is still shared.
      if (syncGen.current !== asked.gen) {
        const shared = new Set(syncedIds.current);
        ids = ids.filter((id) => shared.has(id));
      }
      // Plus the frames of every burst opened in place: they are on screen too.
      if (leadsOnly(asked.scope)) {
        const opened = now.list.items.filter((p) => now.open.has(p.id)).flatMap((p) => (p.similar ?? []).map((f) => f.id));
        ids = [...ids, ...opened];
      }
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

  // Every frame counts, the ones behind "+N similar" too.
  const photoCount = list.allCount ?? list.total;
  const countText = list.loaded ? (photoCount === 1 ? '1 photo' : `${photoCount} photos`) : ' ';
  const shown = flatten(list.items, open);
  const initialLoad = loading && !list.loaded;
  const dock = phone && !allOff;
  const select = canDownload && (
    <button type="button" class={dock ? 'dock-item select-action' : 'link-btn topbar-action'} data-testid="select-toggle"
      aria-pressed={selecting} disabled={!list.items.length && !selecting}
      onClick={() => selecting ? stopSelecting() : setSelecting(true)}>
      {dock && <Icon name="select" />}{selecting ? 'Cancel' : 'Select'}
    </button>
  );
  const closedNote = downloadsClosed && (
    <p class="downloads-closed" data-testid="downloads-closed" style={{ margin: 0, fontSize: 'var(--text-small)' }}>
      {DOWNLOADS_CLOSED}
    </p>
  );
  const tabs = !allOff && (
    <div class={phone ? 'dock-tabs' : 'tabs'} role="tablist" aria-label="Photo collections">
      {(['mine', 'all'] as const).map((id) =>
        <button key={id} type="button" role="tab" class={phone ? 'dock-item' : 'tab'} data-testid={`tab-${id}`}
          aria-selected={scope === id} aria-current={scope === id ? 'page' : undefined} onClick={() => switchTab(id)}>
          {phone && <Icon name={id === 'mine' ? 'mine' : 'photos'} />}{id === 'mine' ? 'Your photos' : 'All photos'}
        </button>
      )}
    </div>
  );

  const uploadsOpen = event.uploads_open === true;
  function openUploads() {
    setMenu(false);
    setAdding(true);
  }
  /** The sheet's refusals: the app's session errors, and the album no longer taking photos (the entry goes). */
  function uploadError(e: unknown): boolean {
    if (onSessionError(e)) return true;
    if (e instanceof ApiError && (e.code === 'uploads_closed' || e.code === 'uploads_off')) {
      setReread((ev) => ({ ...(ev ?? given), uploads_open: false }));
    }
    return false;
  }

  return (
    <div class={`gallery${selecting ? ' has-selectbar' : dock ? ' has-dock' : ''}`}>
      <header class="topbar">
        <div class="topbar-row">
          <span class="topbar-title">{event.name}</span>
          {!phone && uploadsOpen && (
            <button type="button" class="link-btn topbar-action" data-testid="add-photos" style={{ marginLeft: 'auto' }}
              onClick={openUploads}>
              Add your photos
            </button>
          )}
          {(!phone || (allOff && !selecting)) && select}
          {!phone && closedNote}
          {phone && (
            <button type="button" class="icon-button" aria-label="Album menu" aria-haspopup="dialog" aria-expanded={menu}
              onClick={(e) => { e.currentTarget.focus(); setMenu(true); }}>
              <Icon name="more" />
            </button>
          )}
        </div>
        {!phone && tabs}
      </header>
      {phone && menu && <Dialog sheet title="Album menu" onClose={() => setMenu(false)}>
        {uploadsOpen && (
          <button type="button" class="sheet-action" data-testid="add-photos" onClick={openUploads}><Icon name="sharing" />Add your photos</button>
        )}
        <button type="button" class="sheet-action" data-testid="retake" onClick={onRetake}><Icon name="camera" />Retake selfie</button>
      </Dialog>}
      {adding && <UploadSheet api={api} holder={uploadQueue} onClose={() => setAdding(false)} onSessionError={uploadError} />}

      <section class="toolbar">
        {(allOff || phone) && (
          <h1 class="gallery-heading" data-testid={allOff ? 'mine-heading' : undefined}>
            {scope === 'mine' ? 'Your photos' : 'All photos'}
          </h1>
        )}
        <div class="toolbar-row">
          <span class="photo-count" data-testid="photo-count">
            {countText}
          </span>
          {phone && closedNote}
          {scope === 'all' && (list.hiddenCount ?? 0) > 0 && (
            <button type="button" class="chip show-hidden" data-testid="show-hidden" aria-pressed={showHidden} onClick={toggleHidden}>
              Show hidden ({list.hiddenCount})
            </button>
          )}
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
        {!phone && scope === 'mine' && (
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
            open={open}
            onToggleBurst={toggleBurst}
            thumbUrl={api.thumbUrl}
            store={store}
            selecting={selecting}
            selection={selection}
            hasMore={list.next !== null}
            onOpen={setViewer}
            onToggle={(id) => setSelection((s) => s.toggle(id))}
            onLoadMore={loadMore}
          />
        </div>
      )}

      {dock && !selecting && viewer === null && <nav class="dock" aria-label="Gallery">{tabs}{select}</nav>}
      {selecting && (
        <SelectBar count={selection.count} busy={selectingAll} onSelectAll={selectAll} onDownload={download} onCancel={phone ? stopSelecting : undefined} />
      )}

      {toast && (
        <div class="toast" role="status">
          {toast}
        </div>
      )}

      {viewer !== null && shown[viewer] && (
        <Viewer
          items={shown}
          index={viewer}
          total={list.total + shown.length - list.items.length}
          hasMore={list.next !== null}
          thumbUrl={api.thumbUrl}
          store={store}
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

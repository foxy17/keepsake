import type { EventPublic, GuestPage, PhotoItem, PhotoPage, Scope } from '@photofinder/shared';
import { Dialog, Icon, PhotoDialog, usePhoneLayout } from '@photofinder/shared/navigation';
import { useCallback, useEffect, useRef, useState } from 'preact/hooks';
import { ALL_PHOTOS_OFF, ApiError, errorMessage, type GuestApi } from '../api';
import type { SessionErrorHandler } from '../app';
import { PhotoGrid } from '../components/PhotoGrid';
import { Thumb } from '../components/Thumb';
import { SelectBar } from '../components/SelectBar';
import { UploadSheet } from '../components/UploadSheet';
import { Viewer } from '../components/Viewer';
import { DOWNLOADS_CLOSED } from '../lib/closed';
import type { UploadQueue } from '../lib/uploadQueue';
import { flatten, needsZip, Selection } from '../lib/selection';
import type { ThumbStore } from '../lib/thumbStore';
import './Gallery.css';
import './Gallery.cleanup.css';
import './Gallery.people.css';

const UNGROUPED_KEY = 'keepsake.ungrouped';

export const PAGE_SIZE = 60;
/** The most tiles one `GET /photos` returns (the server's `PAGE_MAX`). */
export const PAGE_MAX = 200;
export const ADJUST_MAX = 2;

const EMPTY_MINE = 'No photos of you yet. Try "Show more", or check back later if photos are still being added.';
const EMPTY_FAMILY = 'No photos of your family yet. Try "Show more", or check back later if photos are still being added.';
const EMPTY_TOGETHER = 'No photos of all of you together yet. Try "Show more", or check back later if photos are still being added.';
const EMPTY_LINK = 'No photos here yet. Check back soon.';
const EMPTY_ALL = 'No photos have been added yet. Check back soon.';
export const NOT_ME_DONE = 'Removed from your photos.';
/** How long a toast with Undo stays; others go after TOAST_MS. */
const TOAST_MS = 4000;
const UNDO_MS = 6000;

/** The tabs: a link's photos, the guest's own (one of three views when they added family), and All photos. */
type Tab = 'link' | 'mine' | 'all' | 'highlights';
/** The three views of "Your photos" once the guest added a family member. */
type Who = 'mine' | 'family' | 'together' | 'family_album';
const WHO: [Who, string][] = [
  ['mine', 'Me'],
  ['family', 'My family'],
  ['together', 'All of us together'],
];

/** The guest's own lists: nothing in them is hidden, "Not me" applies, and Show more / fewer. */
const own = (scope: Scope) => scope === 'mine' || scope === 'family' || scope === 'together';

/**
 * What the couple's Live page says the guest is looking at. It knows two lists, All photos and
 * the guest's own; a link's photos and the family views are the guest's own.
 */
function pageOf(scope: Scope): GuestPage {
  switch (scope) {
    case 'all':
    case 'highlights':
      return 'all';
    case 'mine':
    case 'family':
    case 'together':
    case 'family_album':
    case 'link':
      return 'mine';
  }
}

function emptyText(scope: Scope): string {
  switch (scope) {
    case 'mine':
      return EMPTY_MINE;
    case 'family_album':
      return 'This family album is no longer available.';
    case 'family':
      return EMPTY_FAMILY;
    case 'together':
      return EMPTY_TOGETHER;
    case 'link':
      return EMPTY_LINK;
    case 'all':
      return EMPTY_ALL;
    case 'highlights':
      return 'No highlights are available right now.';
  }
}

/** The tab a gallery opens on. */
function firstTab(initialScope: Scope | undefined, linkLabel: string | null): Tab {
  if (initialScope === 'highlights' || initialScope === 'all' || initialScope === 'link') return initialScope;
  if (initialScope !== undefined) return 'mine';
  return linkLabel ? 'link' : 'mine';
}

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
  /** The label of the person or family link the guest came in through: its photos are the first tab. */
  linkLabel?: string | null;
  /** Whether the guest has taken a selfie (a link visitor may not have yet). */
  hasSelfie?: boolean;
  /** Family members the guest added. */
  familyCount?: number;
  /** Opens the selfie screen for a family member's photo. */
  onAddMember?(): void;
  /** The number of family members changed here (cleared, or forgotten by the server); `max` when the server said. */
  onFamilyCount?(count: number, max?: number): void;
  /** How many family members the album allows, once known: at that many, "Add a family member" goes. */
  familyMax?: number | null;
  /** The owner turned family members off (the server refused a family view). */
  onFamilyOff?(): void;
  /** The server said family members are off; the app keeps it across galleries. */
  familyGone?: boolean;
  /** A sentence to show once as a toast when the gallery opens (a dead link, for one). */
  notice?: string | null;
  onNoticeShown?(): void;
  /** The list to open on (a family view right after adding a member); else the first tab. */
  initialScope?: Scope;
}

/** A short message at the foot of the screen; `undo` adds an Undo button. `key` makes each one a new element. */
interface Toast {
  text: string;
  undo?: () => void;
  key: number;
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
  /** The list was read without its hidden shots: they are in `allCount` but out of reach. */
  hiddenLeftOut?: boolean;
}

const EMPTY_LIST: ListState = { items: [], total: 0, next: null, loaded: false };

/** Lists that name only each tile's shown frame in `photoIds`; the guest's own lists name every frame. */
const leadsOnly = (scope: Scope) => scope === 'family_album' || scope === 'all' || scope === 'highlights' || scope === 'link';

/** The ids of every frame a tile stands for. */
const framesOf = (p: PhotoItem) => [p.id, ...(p.similar ?? []).map((f) => f.id)];

/**
 * The tiles without photo `id`. A burst whose shown frame goes is led by its next frame (and stays
 * open if it was); a burst left with one frame becomes a plain tile. `tileGone` when a whole tile went.
 */
export function dropPhoto(items: PhotoItem[], open: ReadonlySet<number>, id: number) {
  let found = false;
  let tileGone = false;
  let nextOpen = open;
  const out: PhotoItem[] = [];
  for (const p of items) {
    if (p.id === id) {
      found = true;
      const [first, ...rest] = p.similar ?? [];
      if (!first) {
        tileGone = true;
        continue;
      }
      out.push(rest.length > 0 ? { ...first, similar: rest } : first);
      if (open.has(p.id)) {
        const changed = new Set(nextOpen);
        changed.delete(p.id);
        if (rest.length > 0) changed.add(first.id);
        nextOpen = changed;
      }
      continue;
    }
    if (p.similar?.some((f) => f.id === id)) {
      found = true;
      const similar = p.similar.filter((f) => f.id !== id);
      if (similar.length > 0) {
        out.push({ ...p, similar });
      } else {
        const { similar: _gone, ...lead } = p;
        out.push(lead);
        if (nextOpen.has(p.id)) {
          const changed = new Set(nextOpen);
          changed.delete(p.id);
          nextOpen = changed;
        }
      }
      continue;
    }
    out.push(p);
  }
  return { items: out, open: nextOpen, found, tileGone };
}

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

export function Gallery(props: Props) {
  const { api, event: given, onSessionError, onRetake, onPage, photosRev, store = null } = props;
  const { linkLabel = null, hasSelfie = true, familyCount = 0, onAddMember, onFamilyCount, initialScope } = props;
  const { familyMax = null, onFamilyOff, familyGone = false, notice = null, onNoticeShown } = props;
  const phone = usePhoneLayout();
  const [menu, setMenu] = useState(false);
  const [confirmClear, setConfirmClear] = useState(false);
  const notMeButton = useRef<HTMLButtonElement>(null);
  const countRef = useRef<HTMLSpanElement>(null);
  // Focus goes to the count once the screen has settled (the viewer or a dialog closed, the list
  // changed): after Not me emptied the list, and after the family members were removed.
  const focusCount = useRef(false);
  const [focusTick, setFocusTick] = useState(0);
  const focusCountSoon = () => {
    focusCount.current = true;
    setFocusTick((n) => n + 1);
  };
  const [adding, setAdding] = useState(false);
  // The guest's photos on their way: kept while the sheet is closed, so they keep going and a
  // reopened sheet shows them. Leaving the gallery lets the one being sent finish and drops the rest.
  const uploadQueue = useRef<UploadQueue | null>(null);
  useEffect(() => () => uploadQueue.current?.cancel(), []);
  // The event as read again during the visit (downloads closed meanwhile); the app's copy until then.
  const [reread, setReread] = useState<EventPublic | null>(null);
  useEffect(() => {
    setReread((latest) => latest && { ...latest, uploads_open: given.uploads_open });
  }, [given.uploads_open]);
  const event = reread ?? given;
  useEffect(() => { if (!phone) setMenu(false); }, [phone]);
  const [tab, setTab] = useState<Tab>(() => firstTab(initialScope, linkLabel));
  const [familyAlbum, setFamilyAlbum] = useState(false);
  const [who, setWho] = useState<Who>(initialScope === 'family' || initialScope === 'together' ? initialScope : 'mine');
  const [adjust, setAdjust] = useState(() => readAdjust(event.slug));
  const [list, setList] = useState<ListState>(EMPTY_LIST);
  const [loading, setLoading] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  // offset says what Try again re-requests: 0 restarts the list, otherwise the failed next page.
  const [error, setError] = useState<{ message: string; offset: number } | null>(null);
  // The owner can turn All photos off while a guest is browsing; the server's refusal flips this.
  const [allOff, setAllOff] = useState(!event.allow_all_photos);
  const [retryPreview, setRetryPreview] = useState<number | null>(null);
  const [individual, setIndividual] = useState<number[]>([]);
  useEffect(() => setIndividual((ids) => ids.length ? [] : ids), [photosRev?.rev]);
  const [selecting, setSelecting] = useState(false);
  const [selection, setSelection] = useState(() => new Selection());
  const [selectingAll, setSelectingAll] = useState(false);
  /** Index into the shown photos: the tiles plus the frames of open bursts. */
  const [viewer, setViewer] = useState<number | null>(null);
  /** Ids of the tiles whose burst is opened in place. */
  const [open, setOpen] = useState<ReadonlySet<number>>(() => new Set());
  /** "Show hidden" in All photos: hidden shots are listed too, marked. */
  const [preferBest, setBest] = useState(false);
  const [ungrouped, setUngrouped] = useState(() => {
    try {
      return localStorage.getItem(UNGROUPED_KEY) === 'true';
    } catch {
      return false;
    }
  });
  const [showHidden, setShowHidden] = useState(false);
  const [toast, setToast] = useState<Toast | null>(null);
  const toastKey = useRef(0);
  const notMeBusy = useRef(false);
  const request = useRef(0);
  const busy = useRef(false);
  // The first revision seen is the baseline. A later, different one marks the list stale until a refresh
  // lands; a refresh that fails is tried again on the next heartbeat, which repeats the revision.
  const appliedRev = useRef<number | null>(null);
  const latestRev = useRef<number | null>(null);
  const settingsRev = useRef<number | null>(null);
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
  const shownTabs: Tab[] = [];
  if (api.folder) {
    shownTabs.push('highlights');
    if (!event.gallery_only) shownTabs.push('mine');
    shownTabs.push('link');
  } else {
    if (linkLabel) shownTabs.push('link');
    if (hasSelfie || (phone && !event.gallery_only)) shownTabs.push('mine');
    if (!allOff) shownTabs.push('all');
    if (event.highlights) shownTabs.push('highlights');
  }
  // Nothing else to show: the guest's own list, whose refusal (no selfie) takes them to the selfie screen.
  const tabs: Tab[] = shownTabs.length > 0 ? shownTabs : ['mine'];
  const current: Tab = !hasSelfie && tab === 'mine'
    ? tabs.find(id => id !== 'mine') ?? 'mine'
    : tabs.includes(tab) ? tab : tabs[0];
  const single = tabs.length === 1;
  // Adding family members needs the owner's setting and the guest's own selfie.
  const familyOn = event.guest_family === true && !familyGone && hasSelfie;
  const hasFamily = familyOn && familyCount > 0;
  const familyFull = familyMax !== null && familyCount >= familyMax;
  const canAddMember = familyOn && !familyFull;
  const options = hasFamily ? [...WHO] : WHO.slice(0, 1);
  if (familyAlbum) options.push(['family_album', 'Family photos']);
  const scope: Scope = current === 'mine' ? (options.some(([id]) => id === who) ? who : 'mine') : current;
  // Hidden shots are only ever left out of the lists that are not the guest's own, so only there can they be asked for.
  const best = !api.folder && scope !== 'highlights' && scope !== 'family_album' && preferBest;
  const hiddenOn = !best && leadsOnly(scope) && showHidden;
  const view = best ? { best } : { ...(ungrouped ? { ungrouped } : {}), ...(hiddenOn ? { showHidden: true } : {}) };
  function photoIds() {
    if (best) return api.photoIds(scope, adjust, false, false, true);
    if (ungrouped) return api.photoIds(scope, adjust, hiddenOn, true);
    return hiddenOn ? api.photoIds(scope, adjust, true) : api.photoIds(scope, adjust);
  }

  // Read after an await, so the answer is applied to what is on screen by then.
  const latest = useRef({ list, viewer, scope, adjust, selecting, open, hiddenOn, best });
  latest.current = { list, viewer, scope, adjust, selecting, open, hiddenOn, best };

  /** Errors the gallery recovers from by itself. Returns true when handled. */
  function recover(e: unknown): boolean {
    if (onSessionError(e)) return true;
    if (!(e instanceof ApiError)) return false;
    if (e.code === 'all_photos_disabled') {
      setAllOff(true);
      setTab(event.highlights ? 'highlights' : linkLabel ? 'link' : 'mine');
      setList(EMPTY_LIST);
      setViewer(null);
      stopSelecting();
      say(ALL_PHOTOS_OFF);
      return true;
    }
    if (e.code === 'family_off' || e.code === 'no_family') {
      // The owner turned family members off, or the server forgot them (a restart): back to "Me".
      if (e.code === 'family_off') onFamilyOff?.();
      else onFamilyCount?.(0);
      setWho('mine');
      setList(EMPTY_LIST);
      setViewer(null);
      stopSelecting();
      say(errorMessage(e));
      return true;
    }
    if (e.code === 'downloads_closed') {
      // Downloads closed while the link still works: hide the controls now, then read the event again.
      setReread((ev) => ({ ...(ev ?? given), downloads_closed: true }));
      stopSelecting();
      say(DOWNLOADS_CLOSED);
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
        const page = await api.photos({ scope, offset, limit: PAGE_SIZE, adjust, ...view });
        if (id !== request.current) return false;
        if (scope === 'mine' && offset === 0) setFamilyAlbum(!!page.family_album);
        setList((prev) => ({
          items: offset === 0 ? page.items : [...prev.items, ...page.items],
          total: page.total,
          next: page.next_offset,
          loaded: true,
          allCount: page.all_count,
          hiddenCount: page.hidden_count,
          hiddenLeftOut: leadsOnly(scope) && !hiddenOn,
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
    [api, scope, adjust, best, ungrouped, hiddenOn],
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
          page = await api.photos({ scope, offset, limit, adjust, ...view });
          if (id !== request.current) return null;
          if (scope === 'mine' && offset === 0) setFamilyAlbum(!!page.family_album);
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
          hiddenLeftOut: leadsOnly(scope) && !hiddenOn,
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
    [api, scope, adjust, best, ungrouped, hiddenOn],
  );

  useEffect(() => {
    void fetchPage(0);
  }, [fetchPage]);

  const reloadRef = useRef(reloadInPlace);
  reloadRef.current = reloadInPlace;

  useEffect(() => {
    onPage(viewer !== null ? 'viewer' : pageOf(scope));
  }, [viewer, scope, onPage]);

  useEffect(() => {
    if (photosRev === null) return;
    latestRev.current = photosRev.rev;
    if (appliedRev.current === null) appliedRev.current = photosRev.rev;
    else if (photosRev.rev !== appliedRev.current && !syncing.current) setStale(true);
  }, [photosRev]);

  useEffect(() => {
    if (!photosRev) return;
    const { rev } = photosRev;
    settingsRev.current ??= rev;
    if (settingsRev.current === rev) return;
    let cancelled = false;
    api.event().then((fresh) => {
      if (cancelled) return;
      settingsRev.current = rev;
      setReread((previous) => api.folder ? fresh : { ...(previous ?? given), highlights: fresh.highlights });
      setAllOff(!fresh.allow_all_photos);
      const removed = (latest.current.scope === 'highlights' && !api.folder && !fresh.highlights)
        || (latest.current.scope === 'all' && !fresh.allow_all_photos);
      if (removed) {
        setViewer(null);
        resetList();
        if (!fresh.allow_all_photos && !fresh.highlights && !linkLabel && !hasSelfie) {
          recoverRef.current(new ApiError(403, 'all_photos_disabled', ALL_PHOTOS_OFF));
        }
        setTab(fresh.allow_all_photos ? 'all' : fresh.highlights ? 'highlights' : linkLabel ? 'link' : 'mine');
      }
    }, () => { /* Retry on the next heartbeat. */ });
    return () => { cancelled = true; };
  }, [api, photosRev, linkLabel, given, hasSelfie]);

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
      let result;
      try {
        result = await photoIds();
      } catch (e) {
        // Not applied: the next heartbeat repeats the revision and this runs again.
        recoverRef.current(e);
        return;
      }
      const now = latest.current;
      if (token !== request.current || now.scope !== scope || now.adjust !== adjust || now.hiddenOn !== hiddenOn || now.best !== best) return;
      if (scope === 'mine') setFamilyAlbum(!!result.family_album);
      const shared = new Set(result.ids);
      const ids = result.ids;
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
  }, [api, scope, adjust, best, ungrouped, hiddenOn, reloadInPlace, store]);

  // Sync once the list is loaded and no restart is under way (a restart brings fresh data anyway).
  useEffect(() => {
    if (!stale || !list.loaded || refreshing) return;
    setStale(false);
    void syncShared();
  }, [stale, list.loaded, refreshing, syncShared]);

  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(null), toast.undo ? UNDO_MS : TOAST_MS);
    return () => clearTimeout(t);
  }, [toast]);

  // A sentence from the app (a dead link) is shown once, as the gallery opens.
  useEffect(() => {
    if (!notice) return;
    say(notice);
    onNoticeShown?.();
  }, [notice]);

  useEffect(() => {
    if (focusCount.current && viewer === null) {
      focusCount.current = false;
      countRef.current?.focus();
    }
  }, [viewer, list, focusTick]);

  function say(text: string, undo?: () => void) {
    toastKey.current += 1;
    setToast({ text, undo, key: toastKey.current });
  }

  const loadMore = useCallback(() => {
    if (busy.current || list.next === null) return;
    void fetchPage(list.next);
  }, [fetchPage, list.next]);

  /** A different list is coming: start it from the top. */
  function resetList() {
    setList(EMPTY_LIST);
    setOpen(new Set());
    stopSelecting();
    (document.scrollingElement ?? document.documentElement).scrollTop = 0;
  }

  function switchTab(next: Tab) {
    if (next === current) return;
    if (next === 'mine' && !hasSelfie) return onRetake();
    setTab(next);
    resetList();
  }

  function switchWho(next: Who) {
    if (next === scope) return;
    setWho(next);
    resetList();
  }

  function addMember() {
    setMenu(false);
    onAddMember?.();
  }

  /** "Remove family members" asks first: the photos would have to be taken again. */
  function askClearFamily() {
    setMenu(false);
    setConfirmClear(true);
  }

  async function clearFamily() {
    setConfirmClear(false);
    try {
      const info = await api.clearFamily();
      onFamilyCount?.(info.count, info.max);
      if (scope !== 'mine') resetList();
      setWho('mine');
      // The button that opened the question is gone with the members.
      focusCountSoon();
    } catch (e) {
      if (!recoverRef.current(e)) say(errorMessage(e));
    }
  }

  /**
   * "Not me" in the viewer: the photo leaves the guest's own lists. It goes from the list on screen
   * at once, the viewer moves on to the next photo (or closes when none is left), and the toast
   * offers Undo.
   */
  async function notMe(id: number) {
    if (notMeBusy.current) return;
    notMeBusy.current = true;
    const asked = latest.current.scope;
    try {
      await api.notMe(id, true);
    } catch (e) {
      if (!recoverRef.current(e)) say(errorMessage(e));
      return;
    } finally {
      notMeBusy.current = false;
    }
    const now = latest.current;
    if (now.scope === asked) {
      const before = flatten(now.list.items, now.open);
      const at = before.findIndex((p) => p.id === id);
      const shownId = now.viewer !== null ? before[now.viewer]?.id : undefined;
      const dropped = dropPhoto(now.list.items, now.open, id);
      if (dropped.found) {
        const { list: was } = now;
        const pruned: ListState = {
          ...was,
          items: dropped.items,
          total: dropped.tileGone ? was.total - 1 : was.total,
          // The server's list is one tile shorter too: the next page starts one earlier.
          next: dropped.tileGone && was.next !== null ? was.next - 1 : was.next,
          allCount: was.allCount === undefined ? undefined : was.allCount - 1,
        };
        const after = flatten(dropped.items, dropped.open);
        let viewerAt = now.viewer;
        if (shownId === id) viewerAt = after.length > 0 ? Math.min(at, after.length - 1) : null;
        else if (shownId !== undefined) {
          const i = after.findIndex((p) => p.id === shownId);
          viewerAt = i >= 0 ? i : null;
        }
        setList(pruned);
        setOpen(dropped.open);
        setViewer(viewerAt);
        if (viewerAt === null && after.length === 0) focusCountSoon();
        setSelection((sel) => sel.keepOnly(dropped.items.flatMap(framesOf)));
        latest.current = { ...now, list: pruned, open: dropped.open, viewer: viewerAt };
        // A different frame can take the removed pick's place anywhere in the ranked list.
        if (now.best) await reloadRef.current(was.items.length);
      }
    }
    say(NOT_ME_DONE, () => void undoNotMe(id));
  }

  /** Undo of "Not me": the photo comes back, and the list is read again in place to show it. */
  async function undoNotMe(id: number) {
    // Undo lives in the toast, which goes now: focus moves to the Not me it undoes in the viewer,
    // or to the count in the grid.
    if (latest.current.viewer !== null) notMeButton.current?.focus();
    else countRef.current?.focus();
    setToast(null);
    try {
      await api.notMe(id, false);
    } catch (e) {
      if (!recoverRef.current(e)) say(errorMessage(e));
      return;
    }
    await reloadRef.current(latest.current.list.items.length + 1);
  }

  function changeAdjust(delta: number) {
    const next = clampAdjust(adjust + delta);
    if (next === adjust) return;
    writeAdjust(event.slug, next);
    setAdjust(next);
    stopSelecting();
  }

  function toggleGrouping() {
    setUngrouped(!ungrouped);
    try {
      localStorage.setItem(UNGROUPED_KEY, String(!ungrouped));
    } catch {
      // Keep the preference for this visit when browser storage is unavailable.
    }
    resetList();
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
      let { ids } = await photoIds();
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
      if (!recover(e)) say(errorMessage(e));
    } finally {
      setSelectingAll(false);
    }
  }

  function download() {
    const ids = selection.ids;
    if (!canDownload || !ids.length) return;
    if (needsZip(ids.length)) {
      postZip(api.zipUrl(), ids);
      say('Preparing ' + ids.length + ' photos. Look for the ZIP in Downloads.');
    } else {
      for (const id of ids) {
        const link = document.createElement('a');
        link.href = api.downloadUrl(id);
        link.download = '';
        document.body.appendChild(link);
        link.click();
        link.remove();
      }
      if (ids.length > 1) {
        setRetryPreview(null);
        setIndividual(ids);
      }
      else say('Look for the photo in Downloads.');
    }
    stopSelecting();
  }

  // Every frame the guest can reach counts, the ones behind "+N similar" too. The server's
  // `all_count` includes hidden shots, which are out of reach until "Show hidden".
  const photoCount =
    list.allCount === undefined ? list.total : list.allCount - (list.hiddenLeftOut ? (list.hiddenCount ?? 0) : 0);
  const countText = list.loaded ? (photoCount === 1 ? '1 photo' : `${photoCount} photos`) : ' ';
  const countLabel = <span class="photo-count" data-testid="photo-count" ref={countRef} tabIndex={-1}>{countText}</span>;
  const shown = flatten(list.items, open);
  const initialLoad = loading && !list.loaded;
  const uploadsOpen = event.uploads_open === true;
  const dock = phone && (!single || uploadsOpen || current === 'mine');
  const dockSelect = dock && !api.folder && tabs.length + Number(uploadsOpen) < 5;
  const select = canDownload && (
    <button type="button" class={dockSelect ? 'dock-item select-action' : 'link-btn topbar-action'} data-testid="select-toggle"
      aria-pressed={selecting} disabled={!list.items.length && !selecting}
      onClick={() => selecting ? stopSelecting() : setSelecting(true)}>
      {dockSelect && <Icon name="select" />}{selecting ? 'Cancel' : 'Select'}
    </button>
  );
  const closedNote = downloadsClosed && (
    <p class="downloads-closed" data-testid="downloads-closed" style={{ margin: 0, fontSize: 'var(--text-small)' }}>
      {DOWNLOADS_CLOSED}
    </p>
  );
  const tabLabel = (t: Tab) => (t === 'link' ? (api.folder ? 'Shared photos' : linkLabel) : t === 'mine' ? (phone ? 'My photos' : 'Your photos') : t === 'highlights' ? 'Highlights' : 'All photos');
  const crowded = phone && tabs.length + Number(uploadsOpen) + Number(canDownload && dockSelect) >= 5;
  function dockLabel(id: Tab) {
    if (phone && id === 'link' && (api.folder ? uploadsOpen : (linkLabel?.length ?? 0) > 10)) return 'Shared';
    if (crowded && id === 'all') return 'All';
    return tabLabel(id);
  }
  const tabList = (!single || dock) && (
    <div class={phone ? 'dock-tabs' : 'tabs'} role="tablist" aria-label="Photo collections">
      {tabs.map((id) =>
        <button key={id} type="button" role="tab" class={phone ? 'dock-item' : 'tab'} data-testid={`tab-${id}`}
          aria-label={tabLabel(id) ?? undefined} aria-selected={current === id} aria-current={current === id ? 'page' : undefined} onClick={() => switchTab(id)}>
          {phone && <Icon name={id === 'link' ? 'people' : id === 'mine' ? 'mine' : id === 'highlights' ? 'star' : 'photos'} />}<span>{dockLabel(id)}</span>
        </button>
      )}
    </div>
  );
  const viewerOpen = viewer !== null && shown[viewer] !== undefined;
  const toastEl = toast && (
    <div key={toast.key} class="toast" role="status">
      {toast.text}
      {toast.undo && (
        <button type="button" class="toast-undo" data-testid="undo" onClick={toast.undo}>
          Undo
        </button>
      )}
    </div>
  );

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
    <div class={`gallery${api.folder ? ' shared-folder' : ''}${selecting ? ' has-selectbar' : dock ? ' has-dock' : ''}`}>
      {phone && selecting && (
        <div class="selection-heading">
          <strong>{tabLabel(current)}</strong>
          <button type="button" class="link-btn" data-testid="select-all" disabled={selectingAll} onClick={selectAll}>Select all</button>
          <button type="button" class="btn btn-ghost" data-testid="select-toggle" aria-pressed="true" onClick={stopSelecting}>Done</button>
        </div>
      )}
      <header class="topbar">
        <div class="topbar-row">
          <span class="topbar-title">{event.name}</span>
          <div class="topbar-actions">
            {/* The phone's album menu has the same entries; a wide screen has no menu. */}
            {!phone && uploadsOpen && (
              <button type="button" class="link-btn topbar-action" data-testid="add-photos" onClick={openUploads}>
                Add your photos
              </button>
            )}
            {!phone && canAddMember && (
              <button type="button" class="link-btn topbar-action" data-testid="add-family" onClick={addMember}>
                Add a family member
              </button>
            )}
            {!phone && hasFamily && (
              <button type="button" class="link-btn topbar-action" data-testid="clear-family" onClick={askClearFamily}>
                Remove family members
              </button>
            )}
            {!phone && !hasSelfie && !event.gallery_only && (
              <button type="button" class="link-btn topbar-action" data-testid="find-me" onClick={onRetake}>
                Find my photos
              </button>
            )}
            {(!phone || (!dockSelect && !selecting)) && select}
            {!phone && closedNote}
            {phone && hasSelfie && !event.gallery_only && (
              <button type="button" class="icon-button" aria-label="Album menu" aria-haspopup="dialog" aria-expanded={menu}
                onClick={(e) => { e.currentTarget.focus(); setMenu(true); }}>
                <Icon name="more" />
              </button>
            )}
          </div>
        </div>
        {!phone && tabList}
      </header>
      {phone && menu && <Dialog sheet title="Album menu" onClose={() => setMenu(false)}>
        {canAddMember && (
          <button type="button" class="sheet-action" data-testid="add-family" onClick={addMember}><Icon name="guests" />Add a family member</button>
        )}
        {hasFamily && (
          <button type="button" class="sheet-action" data-testid="clear-family" onClick={askClearFamily}><Icon name="close" />Remove family members</button>
        )}
        <button type="button" class="sheet-action" data-testid="retake" onClick={onRetake}><Icon name="camera" />Retake selfie</button>
      </Dialog>}
      {confirmClear && (
        <Dialog title="Remove all family members?" onClose={() => setConfirmClear(false)}>
          <p>You will need to take their photos again.</p>
          <div class="confirm-actions">
            <button type="button" class="btn btn-ghost" data-testid="clear-family-cancel" data-autofocus onClick={() => setConfirmClear(false)}>
              Cancel
            </button>
            <button type="button" class="btn btn-primary" data-testid="clear-family-confirm" onClick={() => void clearFamily()}>
              Remove
            </button>
          </div>
        </Dialog>
      )}
      {adding && <UploadSheet closed={!uploadsOpen} api={api} holder={uploadQueue} onClose={() => setAdding(false)} onSessionError={uploadError} />}

      <section class="toolbar">
        {(api.folder || single || phone) && (
          <div class="gallery-title-row">
            <h1 class="gallery-heading" data-testid={single ? `${current}-heading` : undefined}>
              {api.folder && current === 'link' ? (event.session?.link_label ?? linkLabel) : tabLabel(current)}
            </h1>
            {phone && countLabel}
          </div>
        )}
        {options.length > 1 && current === 'mine' && (
          <div class="who-switch" role="group" aria-label="Whose photos">
            {options.map(([id, label]) => (
              <button key={id} type="button" class="chip who-option" data-testid={`who-${id}`} aria-pressed={scope === id}
                onClick={() => switchWho(id)}>
                {label}
              </button>
            ))}
          </div>
        )}
        <div class="toolbar-row">
          {!phone && countLabel}
          {phone && closedNote}
          {!api.folder && scope !== 'highlights' && scope !== 'family_album' && <button type="button" class="chip best-shots" aria-pressed={best} onClick={() => {
            setBest(!best);
            resetList();
          }}>
            Best shots
          </button>}
          {best && <span class="best-explanation">Highest quality first, one photo per burst.</span>}
          {!best && list.allCount !== undefined && (
            <button type="button" class="chip group-similar" aria-pressed={!ungrouped} onClick={toggleGrouping}>
              Group similar photos
            </button>
          )}
          {!best && leadsOnly(scope) && (list.hiddenCount ?? 0) > 0 && (
            <button type="button" class="chip show-hidden" data-testid="show-hidden" aria-pressed={showHidden} onClick={toggleHidden}>
              Show hidden ({list.hiddenCount})
            </button>
          )}
          {current === 'mine' && (
            <div class="adjust" role="group" aria-label="How many matches to show">
              <button
                type="button"
                class="chip"
                data-testid="show-fewer"
                onClick={() => changeAdjust(-1)}
                disabled={adjust <= -ADJUST_MAX}
              >
                {phone && <span aria-hidden="true">&minus; </span>}Show fewer
              </button>
              <button
                type="button"
                class="chip"
                data-testid="show-more"
                onClick={() => changeAdjust(1)}
                disabled={adjust >= ADJUST_MAX}
              >
                {phone && <span aria-hidden="true">+ </span>}Show more
              </button>
            </div>
          )}
        </div>
        {!phone && !event.gallery_only && current === 'mine' && (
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
          <p>{emptyText(scope)}</p>
          {uploadsOpen && (
            <button type="button" class="btn btn-primary" data-testid="empty-upload" onClick={openUploads}>
              Add photos
            </button>
          )}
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

      {dock && !selecting && viewer === null && (
        <nav class="dock" aria-label="Gallery">
          {tabList}
          {uploadsOpen && (
            <button type="button" class="dock-item upload-action" aria-haspopup="dialog" aria-expanded={adding}
              data-testid="add-photos" onClick={openUploads}><Icon name="sharing" /><span>Upload</span></button>
          )}
          {dockSelect && select}
        </nav>
      )}
      {selecting && (
        <SelectBar ids={selection.ids} downloadSize={api.downloadSize} busy={selectingAll} onSelectAll={selectAll} onDownload={download} compact={phone} />
      )}

      {canDownload && individual.length > 0 && (
        <Dialog sheet title="Separate downloads" onClose={() => setIndividual([])}>
          <p>Check Downloads for {individual.length} photos. If your browser skipped any, tap them below.</p>
          <div class="separate-files">
            {individual.map((id, i) => (
              <div key={id}>
                <a download href={api.downloadUrl(id)} aria-label={'Download photo ' + (i + 1)}>
                  {store ? <Thumb id={id} store={store} eager alt="" /> : <img alt="" src={api.thumbUrl(id)} />}
                  <Icon name="download" />
                </a>
                <button class="view-expand" type="button" aria-haspopup="dialog" aria-label={'View photo ' + (i + 1)}
                  onClick={e => { e.currentTarget.focus(); setRetryPreview(i); }}><Icon name="eye" /></button>
              </div>
            ))}
          </div>
          <button type="button" class="btn btn-primary btn-block" onClick={() => setIndividual([])}>Done</button>
          {retryPreview !== null && <PhotoDialog name={'Photo ' + (retryPreview + 1)} count={individual.length}
            start={retryPreview} close={() => setRetryPreview(null)}
            source={(i, small) => small ? api.thumbUrl(individual[i]) : api.previewUrl(individual[i])} />}
        </Dialog>
      )}

      {/* While the viewer is open the toast sits inside it, where its Undo can be reached. */}
      {!viewerOpen && toastEl}

      {viewerOpen && (
        <Viewer
          items={shown}
          index={viewer}
          total={list.total + shown.length - list.items.length}
          hasMore={list.next !== null}
          thumbUrl={api.thumbUrl}
          store={store}
          previewUrl={api.previewUrl}
          downloadSize={api.downloadSize}
          downloadUrl={canDownload ? api.downloadUrl : null}
          onIndex={setViewer}
          onClose={() => setViewer(null)}
          onNeedMore={loadMore}
          onNotMe={own(scope) ? (id) => void notMe(id) : undefined}
          notMeRef={notMeButton}
          toast={toastEl}
        />
      )}
    </div>
  );
}

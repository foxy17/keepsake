import { DownloadHelp } from './DownloadHelp';
import type { GuestApi } from '../api';
import type { PhotoItem } from '@photofinder/shared';
import type { ComponentChildren, Ref } from 'preact';
import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import type { ThumbStore } from '../lib/thumbStore';
import { RetryImg } from './RetryImg';
import { Thumb } from './Thumb';
import './Viewer.css';

export const SWIPE_PX = 50;

interface Props {
  items: PhotoItem[];
  index: number;
  total: number;
  hasMore: boolean;
  thumbUrl(id: number): string;
  /** Where the grid's thumbnails are kept; the placeholder reuses the tile's. */
  store?: ThumbStore | null;
  previewUrl(id: number): string;
  downloadSize?: GuestApi['downloadSize'];
  /** Null when downloads are disabled. */
  downloadUrl: ((id: number) => string) | null;
  onIndex(index: number): void;
  onClose(): void;
  onNeedMore(): void;
  /** Takes the shown photo out of the guest's own matches. Given only for the guest's own lists. */
  onNotMe?: (id: number) => void;
  /** The Not me button, for focus after an Undo. */
  notMeRef?: Ref<HTMLButtonElement>;
  /** A message shown over the photo (with its own controls, such as Undo), inside the viewer so it can be reached. */
  toast?: ComponentChildren;
}

function Icon({ d, size = 22 }: { d: string; size?: number }) {
  return (
    <svg viewBox="0 0 24 24" width={size} height={size} aria-hidden="true">
      <path d={d} fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" />
    </svg>
  );
}

const FOCUSABLE = 'button:not(:disabled), a[href], [tabindex]:not([tabindex="-1"])';

/**
 * Makes everything outside `el` inert (each sibling of `el` and of its ancestors up to body).
 * Returns what it changed, so only those are restored.
 */
function inertOutside(el: HTMLElement | null): Element[] {
  const changed: Element[] = [];
  for (let node = el; node && node !== document.body && node.parentElement; node = node.parentElement) {
    for (const sibling of Array.from(node.parentElement.children)) {
      if (sibling === node || sibling.hasAttribute('inert') || sibling.tagName === 'SCRIPT') continue;
      sibling.setAttribute('inert', '');
      changed.push(sibling);
    }
  }
  return changed;
}

/**
 * Keeps Tab inside `root`: from the last control (or from outside) to the first, and Shift+Tab
 * the other way. Returns true when it moved focus itself and the browser should not.
 */
function trapTab(root: HTMLElement | null, back: boolean): boolean {
  if (!root) return false;
  // Sorted, since not every engine returns a selector list in document order.
  const items = Array.from(root.querySelectorAll<HTMLElement>(FOCUSABLE)).sort((a, b) =>
    a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING ? -1 : 1,
  );
  if (items.length === 0) return true;
  const first = items[0];
  const last = items[items.length - 1];
  const active = document.activeElement;
  const inside = active instanceof Node && root.contains(active);
  if (back && (!inside || active === first)) {
    last.focus();
    return true;
  }
  if (!back && (!inside || active === last)) {
    first.focus();
    return true;
  }
  return false;
}

export function Viewer(props: Props) {
  const { items, index, total, hasMore, thumbUrl, store, previewUrl, downloadUrl, onClose, onNeedMore, onNotMe, notMeRef, toast } = props;
  const photo = items[index];
  const hasPrev = index > 0;
  const hasNext = index < items.length - 1;
  // Each time a different photo is shown is a new visit, numbered here during render, so a
  // revisited photo counts as loaded only once its new preview element has loaded. Set from
  // `onLoad` alone (never reset in an effect): a cached preview can fire load before any effect runs.
  const visit = useRef({ id: photo?.id, n: 0 });
  if (visit.current.id !== photo?.id) visit.current = { id: photo?.id, n: visit.current.n + 1 };
  const shownVisit = visit.current.n;
  const [loadedVisit, setLoadedVisit] = useState<number | null>(null);
  const loaded = loadedVisit === shownVisit;
  const [zoomVisit, setZoomVisit] = useState<number | null>(null);
  const zoomed = zoomVisit === shownVisit;
  const slide = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = slide.current;
    if (el && zoomed) {
      el.scrollLeft = (el.scrollWidth - el.clientWidth) / 2;
      el.scrollTop = (el.scrollHeight - el.clientHeight) / 2;
    }
  }, [zoomed]);
  const [dragX, setDragX] = useState(0);
  const touch = useRef<{ x: number; y: number } | null>(null);
  const closeBtn = useRef<HTMLButtonElement>(null);
  const dialog = useRef<HTMLDivElement>(null);
  const latest = useRef(props);
  latest.current = props;
  // The next photo's preview, loading in the background.
  const prefetch = useRef<{ id: number; img: HTMLImageElement } | null>(null);

  /** Stops the prefetch: an `Image` without a source drops its load. */
  const cancelPrefetch = () => {
    if (prefetch.current) prefetch.current.img.src = '';
    prefetch.current = null;
  };

  const go = (delta: number) => {
    const { index: i, items: list, onIndex: set } = latest.current;
    const next = i + delta;
    if (next >= 0 && next < list.length) set(next);
  };

  // Keyboard, focus and page scroll are owned by the viewer while it is open: Tab stays inside,
  // the page behind is inert, and focus goes back to whatever opened it.
  useEffect(() => {
    const opener = document.activeElement as HTMLElement | null;
    const inerted = inertOutside(dialog.current);
    closeBtn.current?.focus();
    const overflow = document.body.style.overflow;
    document.body.style.overflow = 'hidden';
    const onKey = (e: KeyboardEvent) => {
      if (e.target instanceof Element && e.target.closest('dialog')) return;
      if (e.key === 'Tab') {
        if (!trapTab(dialog.current, e.shiftKey)) return;
      } else if (e.key === 'ArrowRight') go(1);
      else if (e.key === 'ArrowLeft') go(-1);
      else if (e.key === 'Escape') latest.current.onClose();
      else return;
      e.preventDefault();
    };
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('keydown', onKey);
      document.body.style.overflow = overflow;
      inerted.forEach((el) => el.removeAttribute('inert'));
      if (opener?.isConnected) opener.focus?.();
    };
  }, []);

  // One preview at a time: the next one is fetched only once the shown one has loaded, and
  // dropped as soon as the guest goes anywhere but to it, or closes the viewer.
  useEffect(() => {
    if (prefetch.current?.id !== photo?.id) cancelPrefetch();
    if (hasMore && index >= items.length - 3) onNeedMore();
  }, [index, photo?.id]);

  const nextId = items[index + 1]?.id;
  useEffect(() => {
    if (!photo || !loaded || nextId === undefined || prefetch.current?.id === nextId) return;
    // A prefetch for the shown photo has done its job; any other is no longer wanted.
    if (prefetch.current?.id !== photo.id) cancelPrefetch();
    const img = new Image();
    img.src = previewUrl(nextId);
    prefetch.current = { id: nextId, img };
  }, [loaded, photo?.id, nextId]);

  useEffect(() => cancelPrefetch, []);

  if (!photo) return null;

  function onTouchStart(e: TouchEvent) {
    if (zoomed || e.touches.length !== 1) {
      touch.current = null;
      setDragX(0);
      return;
    }
    touch.current = { x: e.touches[0].clientX, y: e.touches[0].clientY };
  }

  function onTouchMove(e: TouchEvent) {
    const start = touch.current;
    if (!start || e.touches.length !== 1) return;
    const dx = e.touches[0].clientX - start.x;
    const dy = e.touches[0].clientY - start.y;
    if (Math.abs(dx) > Math.abs(dy)) setDragX((!hasPrev && dx > 0) || (!hasNext && dx < 0) ? dx / 4 : dx);
  }

  function onTouchEnd(e: TouchEvent) {
    const start = touch.current;
    touch.current = null;
    setDragX(0);
    if (!start) return;
    const t = e.changedTouches[0];
    const dx = t.clientX - start.x;
    const dy = t.clientY - start.y;
    if (Math.abs(dx) < SWIPE_PX || Math.abs(dx) < Math.abs(dy)) return;
    go(dx < 0 ? 1 : -1);
  }

  return (
    <div ref={dialog} class="viewer" role="dialog" aria-modal="true" aria-label="Photo viewer" data-testid="viewer">
      <div class="viewer-bar">
        <button type="button" ref={closeBtn} class="icon-btn" data-testid="viewer-close" aria-label="Close" onClick={onClose}>
          <Icon d="M6 6l12 12M18 6L6 18" />
        </button>
        <span class="viewer-count">
          {index + 1} of {total}
        </span>
        <div class="viewer-actions">
          {onNotMe && (
            <button type="button" ref={notMeRef} class="viewer-not-me" data-testid="not-me" onClick={() => onNotMe(photo.id)}>
              Not me
            </button>
          )}
          {/* Plain navigation on purpose: in-app browsers (WhatsApp, Instagram) handle it where
              fetch+blob downloads fail, and the server answers a refused one with an HTML page. */}
          {downloadUrl && <DownloadHelp ids={[photo.id]} estimate={props.downloadSize} />}
          {downloadUrl ? (
            <a class="icon-btn viewer-dl" data-testid="viewer-download" href={downloadUrl(photo.id)} download aria-label="Download">
              <Icon d="M12 4v11m0 0l-4.5-4.5M12 15l4.5-4.5M5 19.5h14" />
            </a>
          ) : (
            <span class="icon-btn" aria-hidden="true" />
          )}
        </div>
      </div>
      <div
        class={`viewer-stage${zoomed ? ' is-zoomed' : ''}`}
        onTouchStart={onTouchStart}
        onTouchMove={onTouchMove}
        onTouchEnd={onTouchEnd}
        onTouchCancel={() => {
          touch.current = null;
          setDragX(0);
        }}
      >
        <div ref={slide} class={`viewer-slide${dragX ? ' is-dragging' : ''}`}
          style={{ transform: `translateX(${dragX}px)`, '--photo-ratio': photo.width / photo.height }}>
          {!loaded &&
            (store ? (
              <Thumb key={`t${photo.id}`} eager class="viewer-thumb" id={photo.id} store={store} alt="" aria-hidden="true" />
            ) : (
              <RetryImg key={`t${photo.id}`} class="viewer-thumb" src={thumbUrl(photo.id)} alt="" aria-hidden="true" />
            ))}
          <RetryImg
            key={photo.id}
            class={`viewer-img${loaded ? ' is-loaded' : ''}`}
            src={previewUrl(photo.id)}
            alt={`Photo ${index + 1} of ${total}`}
            onLoad={() => setLoadedVisit(shownVisit)}
          />
        </div>
        <button type="button" class="viewer-zoom" data-testid="viewer-zoom" disabled={!loaded}
          onClick={() => setZoomVisit(zoomed ? null : shownVisit)}>
          {zoomed ? 'Fit' : 'Zoom'}
        </button>
        <button
          type="button"
          class="viewer-nav viewer-prev"
          data-testid="viewer-prev"
          aria-label="Previous photo"
          onClick={() => go(-1)}
          disabled={!hasPrev}
        >
          <Icon d="M15 5l-7 7 7 7" />
        </button>
        <button
          type="button"
          class="viewer-nav viewer-next"
          data-testid="viewer-next"
          aria-label="Next photo"
          onClick={() => go(1)}
          disabled={!hasNext}
        >
          <Icon d="M9 5l7 7-7 7" />
        </button>
      </div>
      {toast}
    </div>
  );
}

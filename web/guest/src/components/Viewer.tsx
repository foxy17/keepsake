import type { PhotoItem } from '@photofinder/shared';
import { useEffect, useRef, useState } from 'preact/hooks';
import { fetchDownload } from '../api';

export const SWIPE_PX = 50;

interface Props {
  items: PhotoItem[];
  index: number;
  total: number;
  hasMore: boolean;
  thumbUrl(id: number): string;
  previewUrl(id: number): string;
  /** Null when downloads are disabled. */
  downloadUrl: ((id: number) => string) | null;
  onIndex(index: number): void;
  onClose(): void;
  onNeedMore(): void;
  /** A refused or failed single download (downloads_disabled, file_missing, 401, network). */
  onDownloadError(e: unknown): void;
}

/** Hand a fetched blob to the browser as a download. */
function saveBlob(blob: Blob, filename: string) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  a.hidden = true;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 60_000);
}

function Icon({ d, size = 22 }: { d: string; size?: number }) {
  return (
    <svg viewBox="0 0 24 24" width={size} height={size} aria-hidden="true">
      <path d={d} fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" />
    </svg>
  );
}

export function Viewer(props: Props) {
  const { items, index, total, hasMore, thumbUrl, previewUrl, downloadUrl, onClose, onNeedMore, onDownloadError } = props;
  const photo = items[index];
  const hasPrev = index > 0;
  const hasNext = index < items.length - 1;
  // Keyed by id: a cached preview can fire load before any effect runs.
  const [loadedId, setLoadedId] = useState<number | null>(null);
  const [dragX, setDragX] = useState(0);
  const [downloading, setDownloading] = useState(false);
  const touch = useRef<{ x: number; y: number } | null>(null);
  const closeBtn = useRef<HTMLButtonElement>(null);
  const latest = useRef(props);
  latest.current = props;

  const go = (delta: number) => {
    const { index: i, items: list, onIndex: set } = latest.current;
    const next = i + delta;
    if (next >= 0 && next < list.length) set(next);
  };

  // Keyboard, focus and page scroll are owned by the viewer while it is open.
  useEffect(() => {
    const opener = document.activeElement as HTMLElement | null;
    closeBtn.current?.focus();
    const overflow = document.body.style.overflow;
    document.body.style.overflow = 'hidden';
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'ArrowRight') go(1);
      else if (e.key === 'ArrowLeft') go(-1);
      else if (e.key === 'Escape') latest.current.onClose();
      else return;
      e.preventDefault();
    };
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('keydown', onKey);
      document.body.style.overflow = overflow;
      opener?.focus?.();
    };
  }, []);

  useEffect(() => {
    const next = items[index + 1];
    if (next) new Image().src = previewUrl(next.id);
    if (hasMore && index >= items.length - 3) onNeedMore();
  }, [index, photo?.id]);

  if (!photo) return null;

  // Fetched rather than followed, so a refusal (downloads turned off, original moved) shows a
  // message here instead of a failed or JSON download in the browser.
  async function download(e: MouseEvent) {
    e.preventDefault();
    if (!downloadUrl || downloading) return;
    const id = photo.id;
    setDownloading(true);
    try {
      const { blob, filename } = await fetchDownload(downloadUrl(id));
      saveBlob(blob, filename ?? `photo-${id}.jpg`);
    } catch (err) {
      onDownloadError(err);
    } finally {
      setDownloading(false);
    }
  }

  function onTouchStart(e: TouchEvent) {
    if (e.touches.length !== 1) {
      touch.current = null;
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
    <div class="viewer" role="dialog" aria-modal="true" aria-label="Photo viewer" data-testid="viewer">
      <div class="viewer-bar">
        <button type="button" ref={closeBtn} class="icon-btn" data-testid="viewer-close" aria-label="Close" onClick={onClose}>
          <Icon d="M6 6l12 12M18 6L6 18" />
        </button>
        <span class="viewer-count">
          {index + 1} of {total}
        </span>
        {downloadUrl ? (
          <a
            class="icon-btn viewer-dl"
            data-testid="viewer-download"
            href={downloadUrl(photo.id)}
            download
            aria-label="Download"
            aria-busy={downloading}
            onClick={download}
          >
            {downloading ? (
              <span class="spinner spinner-sm" aria-hidden="true" />
            ) : (
              <Icon d="M12 4v11m0 0l-4.5-4.5M12 15l4.5-4.5M5 19.5h14" />
            )}
          </a>
        ) : (
          <span class="icon-btn" aria-hidden="true" />
        )}
      </div>
      <div
        class="viewer-stage"
        onTouchStart={onTouchStart}
        onTouchMove={onTouchMove}
        onTouchEnd={onTouchEnd}
        onTouchCancel={() => {
          touch.current = null;
          setDragX(0);
        }}
      >
        <div class={`viewer-slide${dragX ? ' is-dragging' : ''}`} style={{ transform: `translateX(${dragX}px)` }}>
          {loadedId !== photo.id && <img class="viewer-thumb" src={thumbUrl(photo.id)} alt="" aria-hidden="true" />}
          <img
            key={photo.id}
            class={`viewer-img${loadedId === photo.id ? ' is-loaded' : ''}`}
            src={previewUrl(photo.id)}
            alt={`Photo ${index + 1} of ${total}`}
            onLoad={() => setLoadedId(photo.id)}
          />
        </div>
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
    </div>
  );
}

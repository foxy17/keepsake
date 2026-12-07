import type { PhotoItem } from '@photofinder/shared';
import { useEffect, useRef } from 'preact/hooks';
import { thumbQueue } from '../lib/loadQueue';
import type { Selection } from '../lib/selection';
import type { ThumbStore } from '../lib/thumbStore';
import { RetryImg } from './RetryImg';
import { Thumb } from './Thumb';

interface Props {
  items: PhotoItem[];
  thumbUrl(id: number): string;
  /** Loads thumbnails in batches; without one, each tile loads `thumbUrl` itself. */
  store?: ThumbStore | null;
  selecting: boolean;
  selection: Selection;
  hasMore: boolean;
  onOpen(index: number): void;
  onToggle(id: number): void;
  onLoadMore(): void;
}

function markLoaded(e: Event) {
  (e.currentTarget as HTMLImageElement).classList.add('is-loaded');
}

export function PhotoGrid({ items, thumbUrl, store, selecting, selection, hasMore, onOpen, onToggle, onLoadMore }: Props) {
  const sentinel = useRef<HTMLDivElement>(null);
  const loadMore = useRef(onLoadMore);
  loadMore.current = onLoadMore;

  // A fresh observer after every page reports the sentinel's current state, so a
  // short page that leaves the sentinel on screen still pulls the next one.
  useEffect(() => {
    const el = sentinel.current;
    if (!el || !hasMore || typeof IntersectionObserver === 'undefined') return;
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) loadMore.current();
      },
      { rootMargin: '600px 0px' },
    );
    io.observe(el);
    return () => io.disconnect();
  }, [hasMore, items.length]);

  return (
    <>
      <div class={`grid${selecting ? ' is-selecting' : ''}`}>
        {items.map((p, i) => {
          const picked = selecting && selection.has(p.id);
          return (
            <button
              key={p.id}
              type="button"
              class={`tile${picked ? ' is-picked' : ''}`}
              data-testid="photo-tile"
              data-photo-id={p.id}
              aria-pressed={selecting ? picked : undefined}
              aria-label={`Photo ${i + 1}`}
              onClick={() => (selecting ? onToggle(p.id) : onOpen(i))}
            >
              {store ? (
                <Thumb id={p.id} store={store} alt="" onLoad={markLoaded} />
              ) : (
                // Queued, not loading="lazy": a few at a time, so a page of tiles stays under the tunnel's request cap.
                <RetryImg src={thumbUrl(p.id)} queue={thumbQueue} alt="" decoding="async" onLoad={markLoaded} />
              )}
              {selecting && (
                <span class="tile-check" aria-hidden="true">
                  <svg viewBox="0 0 24 24" width="16" height="16">
                    <path d="M5 12.5l4.5 4.5L19 7.5" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round" />
                  </svg>
                </span>
              )}
            </button>
          );
        })}
      </div>
      {hasMore && (
        <div ref={sentinel} class="sentinel" aria-hidden="true">
          <span class="spinner" />
        </div>
      )}
    </>
  );
}

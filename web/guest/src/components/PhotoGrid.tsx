import type { PhotoItem } from '@photofinder/shared';
import { Icon } from '@photofinder/shared/navigation';
import { useEffect, useRef } from 'preact/hooks';
import { thumbQueue } from '../lib/loadQueue';
import { flatten, type Selection } from '../lib/selection';
import type { ThumbStore } from '../lib/thumbStore';
import { RetryImg } from './RetryImg';
import { SimilarStack } from './SimilarStack';
import { Thumb } from './Thumb';
import './PhotoGrid.css';

interface Props {
  /** The list's tiles; a collapsed burst's other frames ride in its `similar`. */
  items: PhotoItem[];
  /** Ids of the tiles whose burst is open: their other frames are shown right after them. */
  open?: ReadonlySet<number>;
  /** Opens or closes the burst of the tile with this id. */
  onToggleBurst?: (id: number) => void;
  thumbUrl(id: number): string;
  /** Loads thumbnails in batches; without one, each tile loads `thumbUrl` itself. */
  store?: ThumbStore | null;
  selecting: boolean;
  selection: Selection;
  hasMore: boolean;
  /** Opens the viewer at this place in the shown photos (tiles plus the frames of open bursts). */
  onOpen(index: number): void;
  onToggle(id: number): void;
  onLoadMore(): void;
}

function markLoaded(e: Event) {
  (e.currentTarget as HTMLImageElement).classList.add('is-loaded');
}

const NONE: ReadonlySet<number> = new Set();

export function PhotoGrid(props: Props) {
  const { items, open = NONE, onToggleBurst, thumbUrl, store, selecting, selection, hasMore, onOpen, onToggle, onLoadMore } = props;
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
        {flatten(items, open).map((p, i) => {
          const picked = selecting && selection.has(p.id);
          const tile = (
            <button
              type="button"
              class={`tile${picked ? ' is-picked' : ''}`}
              data-testid="photo-tile"
              data-photo-id={p.id}
              aria-pressed={selecting ? picked : undefined}
              aria-label={`Photo ${i + 1}${p.hidden ? ', hidden' : ''}`}
              onClick={() => (selecting ? onToggle(p.id) : onOpen(i))}
            >
              {store ? (
                <Thumb id={p.id} store={store} alt="" onLoad={markLoaded} />
              ) : (
                // Queued, not loading="lazy": a few at a time, so a page of tiles stays under the tunnel's request cap.
                <RetryImg src={thumbUrl(p.id)} queue={thumbQueue} alt="" decoding="async" onLoad={markLoaded} />
              )}
              {p.hidden && (
                <span class="tile-hidden" aria-hidden="true">
                  Hidden
                </span>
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
          const similar = p.similar?.length ?? 0;
          return (
            <div key={p.id} class="tile-cell">
              {tile}
              {selecting ? (
                <button type="button" class="tile-preview" data-testid="photo-preview" aria-label={`View photo ${i + 1}`}
                  aria-haspopup="dialog" onClick={(e) => { e.currentTarget.focus(); onOpen(i); }}>
                  <Icon name="eye" />
                </button>
              ) : (
                <span class="tile-preview" aria-hidden="true"><Icon name="eye" /></span>
              )}
              {similar > 0 && onToggleBurst && (
                <SimilarStack count={similar} open={open.has(p.id)} label={`Photo ${i + 1}`} onToggle={() => onToggleBurst(p.id)} />
              )}
            </div>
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

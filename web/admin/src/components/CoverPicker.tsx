import type { EventAdmin } from '@photofinder/shared';
import { useState } from 'preact/hooks';
import { errorText, useApi, usePoll } from '../api';

const PAGE = 24;

/** A paged grid of the event's shared thumbnails (a photo guests can't see can't be the cover); clicking one makes it the cover. */
export function CoverPicker({ event, onPick }: { event: EventAdmin; onPick: (photoId: number | null) => void }) {
  const api = useApi();
  const [offset, setOffset] = useState(0);
  const page = usePoll(() => api.eventPhotos(event.id, { offset, limit: PAGE, filter: 'shared' }), () => null, [api, event.id, offset]);
  const cover = event.cover_photo_id;

  return (
    <div class="cover-picker" data-testid="cover-picker">
      <div class="row space">
        <div class="row">
          {cover !== null ? (
            <>
              <img class="cover-current" src={api.eventPhotoThumbUrl(event.id, cover)} alt="Current cover" />
              <button type="button" class="btn small" data-testid="cover-remove" onClick={() => onPick(null)}>
                Remove cover
              </button>
            </>
          ) : (
            <span class="muted small">No cover yet. Click a photo below to use it.</span>
          )}
        </div>
        {page.data && page.data.total > PAGE && (
          <div class="row pager">
            <button type="button" class="btn small ghost" data-testid="cover-prev" disabled={offset === 0} onClick={() => setOffset(Math.max(0, offset - PAGE))}>
              ← Previous
            </button>
            <span class="muted small">
              {offset + 1}–{Math.min(offset + PAGE, page.data.total)} of {page.data.total}
            </span>
            <button
              type="button"
              class="btn small ghost"
              data-testid="cover-next"
              disabled={page.data.next_offset === null}
              onClick={() => page.data?.next_offset != null && setOffset(page.data.next_offset)}
            >
              Next →
            </button>
          </div>
        )}
      </div>
      {page.error && !page.data ? (
        <p class="error">{errorText(page.error)}</p>
      ) : !page.data ? (
        <p class="muted small">Loading photos…</p>
      ) : page.data.total === 0 ? (
        <p class="muted small">
          {event.photo_count > 0
            ? 'Every photo is marked "Not shared". Share one again on the Photos tab to use it as the cover.'
            : 'Index the photos first, then pick a cover here.'}
        </p>
      ) : (
        <div class="thumb-grid">
          {page.data.items.map((p) => (
            <button
              key={p.id}
              type="button"
              class={p.id === cover ? 'thumb selected' : 'thumb'}
              data-testid="cover-option"
              data-photo-id={p.id}
              title={p.rel_path}
              aria-pressed={p.id === cover}
              onClick={() => onPick(p.id)}
            >
              <img src={api.eventPhotoThumbUrl(event.id, p.id)} alt={p.rel_path} loading="lazy" />
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

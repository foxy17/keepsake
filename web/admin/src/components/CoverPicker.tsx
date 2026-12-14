import type { EventAdmin } from '@photofinder/shared';
import { useState } from 'preact/hooks';
import { errorText, useApi, usePoll } from '../api';
import './CoverPicker.css';

const PAGE = 24;
/** Narrower covers are shown to guests as a centred picture instead of edge to edge. */
const SHARP_WIDTH = 1200;
/** The screen widths the two preview frames stand for. */
const COMPUTER_WIDTH = 1440;

/**
 * The current cover as guests will see it (from the same image the guest page loads), plus
 * a collapsible, paged grid of the event's shared thumbnails to pick a different one (a photo
 * guests can't see can't be the cover).
 */
export function CoverPicker({ event, onPick }: { event: EventAdmin; onPick: (photoId: number | null) => Promise<boolean> }) {
  const [open, setOpen] = useState(false);
  const cover = event.cover_photo_id;

  async function pick(id: number | null) {
    if ((await onPick(id)) && id !== null) setOpen(false);
  }

  return (
    <div class="cover-picker" data-testid="cover-picker">
      {cover !== null ? (
        <CoverPreview key={cover} event={event} cover={cover} />
      ) : (
        <p class="muted small">No cover yet. Guests see the event name on a plain background.</p>
      )}
      <small class="hint">Choose a landscape photo at least 1,200 pixels wide for a sharp cover.</small>
      <div class="row cover-actions">
        <button
          type="button"
          class="btn small"
          data-testid="cover-choose"
          aria-expanded={open}
          aria-controls={`cover-options-${event.id}`}
          onClick={() => setOpen(!open)}
        >
          {open ? 'Hide photos' : cover !== null ? 'Change cover' : 'Choose cover'}
        </button>
        {cover !== null && (
          <button type="button" class="btn small ghost" data-testid="cover-remove" onClick={() => void pick(null)}>
            Remove cover
          </button>
        )}
      </div>
      <div id={`cover-options-${event.id}`} hidden={!open}>
        {open && <PhotoOptions event={event} selected={(id) => id === cover} onPick={(id) => void pick(id)} />}
      </div>
    </div>
  );
}

/** Two frames, computer and phone, cropped the way the guest landing page crops the cover. */
export function CoverPreview({ event, cover }: { event: EventAdmin; cover: number }) {
  const api = useApi();
  // The guest page's own cover image, served on this origin too; `v` skips a cached older cover.
  const guestUrl = `/e/${encodeURIComponent(event.slug)}/api/cover?v=${cover}`;
  const [src, setSrc] = useState(guestUrl);
  const [width, setWidth] = useState<number | null>(null);
  const fallback = src !== guestUrl;
  // Sizes only mean something for the guest image; the thumbnail is always small.
  const small = !fallback && width !== null && width < SHARP_WIDTH;

  const img = (frameWidth: number) => (
    <img
      src={src}
      alt=""
      style={small && width ? { maxWidth: `${Math.min(100, (width / frameWidth) * 100)}%` } : undefined}
      onLoad={(e) => !fallback && setWidth(e.currentTarget.naturalWidth)}
      onError={() => !fallback && setSrc(api.eventPhotoThumbUrl(event.id, cover))}
    />
  );

  return (
    <div class="cover-preview" data-testid="cover-preview">
      <div class="cover-frames">
        <figure>
          <div class={small ? 'cover-frame computer inset' : 'cover-frame computer'}>{img(COMPUTER_WIDTH)}</div>
          <figcaption>On a computer</figcaption>
        </figure>
        <figure>
          <div class={small ? 'cover-frame phone inset' : 'cover-frame phone'}>{img(390)}</div>
          <figcaption>On a phone</figcaption>
        </figure>
      </div>
      {small && (
        <p class="muted small" data-testid="cover-small">
          This photo is {width!.toLocaleString('en')} pixels wide, so guests see it as a smaller picture in the middle of the page.
        </p>
      )}
    </div>
  );
}

function PhotoOptions({ event, selected, onPick, multiple = false }: { event: EventAdmin; selected(id: number): boolean; multiple?: boolean; onPick: (id: number) => void }) {
  const api = useApi();
  const [offset, setOffset] = useState(0);
  const page = usePoll(() => api.eventPhotos(event.id, { offset, limit: PAGE, filter: 'shared' }), () => null, [api, event.id, offset]);

  if (page.error && !page.data) return <p class="error">{errorText(page.error)}</p>;
  if (!page.data) return <p class="muted small">Loading photos…</p>;
  if (page.data.total === 0)
    return (
      <p class="muted small">
        {event.photo_count > 0
          ? 'Every photo is marked "Not shared". Share one again on the Photos tab to choose it here.'
          : 'Index the photos first, then choose photos here.'}
      </p>
    );
  const data = page.data;
  return (
    <>
      {data.total > PAGE && (
        <div class="row pager">
          <button type="button" class="btn small ghost" data-testid="cover-prev" disabled={offset === 0} onClick={() => setOffset(Math.max(0, offset - PAGE))}>
            ← Previous
          </button>
          <span class="muted small">
            {offset + 1}–{Math.min(offset + PAGE, data.total)} of {data.total}
          </span>
          <button
            type="button"
            class="btn small ghost"
            data-testid="cover-next"
            disabled={data.next_offset === null}
            onClick={() => data.next_offset != null && setOffset(data.next_offset)}
          >
            Next →
          </button>
        </div>
      )}
      <div class="thumb-grid">
        {data.items.map((p) => (
          <button
            key={p.id}
            type="button"
            class={selected(p.id) ? 'thumb selected' : 'thumb'}
            data-testid={multiple ? 'highlight-option' : 'cover-option'}
            data-photo-id={p.id}
            disabled={p.all_hidden}
            title={p.all_hidden ? 'Restore to All photos before choosing this photo.' : p.rel_path}
            aria-pressed={selected(p.id)}
            onClick={() => onPick(p.id)}
          >
            <img src={api.eventPhotoThumbUrl(event.id, p.id)} alt={p.rel_path} loading="lazy" />
          </button>
        ))}
      </div>
    </>
  );
}

export function HighlightsPicker({ event, onPublish }: { event: EventAdmin; onPublish(enabled: boolean): void }) {
  const api = useApi();
  const saved = usePoll(() => api.highlights(event.id), () => null, [api, event.id]);
  const [draft, setDraft] = useState<Set<number> | null>(null);
  const [pending, setPending] = useState<boolean | null>(null);
  const [error, setError] = useState('');
  const picks = saved.data;

  async function save(enabled: boolean, ids: number[]) {
    setPending(enabled);
    setError('');
    try {
      const result = await api.saveHighlights(event.id, { enabled, ids });
      saved.set(result);
      onPublish(result.enabled && result.ids.length > 0);
      setDraft(null);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setPending(null);
    }
  }

  function toggle(id: number) {
    const next = new Set(draft);
    if (!next.delete(id)) next.add(id);
    setDraft(next);
  }

  return (
    <section class="card" aria-labelledby="highlights-title">
      <h2 id="highlights-title">Highlights</h2>
      <p class="muted small">Guests can see your picks even when All photos is off.</p>
      {saved.error && <button type="button" class="btn small" onClick={saved.reload}>Retry loading highlights</button>}
      {picks && (
        <fieldset disabled={pending !== null} class="highlight-controls">
          <label class="row">
            <input type="checkbox" checked={pending ?? picks.enabled} disabled={draft !== null}
              onChange={() => {
                if (!picks.enabled && !picks.ids.length) setDraft(new Set());
                else void save(!picks.enabled, picks.ids);
              }} />
            Show highlights
          </label>
          {draft ? (
            <>
              <div class="row cover-actions">
                <span role="status">{draft.size} selected</span>
                <button type="button" class="btn small" disabled={!draft.size} onClick={() => void save(true, [...draft])}>
                  {picks.enabled ? 'Save changes' : 'Save and enable'}
                </button>
                <button type="button" class="btn small ghost" onClick={() => { setDraft(null); setError(''); }}>Cancel</button>
              </div>
              <PhotoOptions multiple event={event} selected={(id) => draft.has(id)} onPick={toggle} />
            </>
          ) : (
            <button type="button" class="btn small" onClick={() => setDraft(new Set(picks.ids))}>
              {picks.ids.length ? 'Edit highlights (' + picks.ids.length + ')' : 'Choose photos'}
            </button>
          )}
        </fieldset>
      )}
      {error && <p role="alert" class="error">{error}</p>}
    </section>
  );
}

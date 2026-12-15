import type { EventAdmin, Highlights, HighlightPhoto, HighlightSearch } from '@photofinder/shared';
import { Dialog, Icon } from '@photofinder/shared/navigation';
import { useEffect, useRef, useState } from 'preact/hooks';
import { errorText, useApi, usePoll } from '../api';
import { takenLine } from './AnalysisPanel';
import './HighlightsPicker.css';

interface PickerProps {
  event: EventAdmin;
  shortcut?: boolean;
  addIds?: number[];
  onPublish(enabled: boolean): void;
}

export function HighlightsPicker({ event, onPublish, shortcut = false, addIds }: PickerProps) {
  const api = useApi();
  const [picks, setPicks] = useState<Highlights>();
  const adding = addIds !== undefined;
  const [opening, setOpening] = useState(false);
  const [draft, setDraft] = useState<Set<number> | null>(null);
  const [pending, setPending] = useState<boolean | null>(null);
  const [error, setError] = useState('');
  useEffect(() => {
    if (!shortcut) void load(false);
  }, [api, event.id, shortcut]);

  async function load(open: boolean) {
    setOpening(true);
    setError('');
    try {
      const latest = await api.highlights(event.id);
      setPicks(latest);
      if (open) setDraft(new Set([...latest.ids, ...(addIds ?? [])]));
    } catch (e) {
      setError(errorText(e));
    } finally {
      setOpening(false);
    }
  }

  async function save(enabled: boolean, ids: number[]) {
    setPending(enabled);
    setError('');
    try {
      const result = await api.saveHighlights(event.id, { enabled, ids });
      setPicks(result);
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

  const editor = draft && picks && (
    <HighlightBrowser startInReview={adding} event={event} draft={draft} enabled={picks.enabled} busy={pending !== null} error={error}
      toggle={toggle} save={() => void save(true, [...draft])} cancel={() => { setDraft(null); setError(''); }} />
  );

  if (shortcut) return (
    <div class="highlight-shortcut">
      <button type="button" class={adding ? 'btn small primary' : 'btn primary'} data-testid={adding ? 'add-highlights' : 'edit-highlights'}
        aria-haspopup="dialog" aria-disabled={opening} onClick={e => {
          if (opening) return;
          e.currentTarget.focus();
          void load(true);
        }}>
        <Icon name="star" />{opening ? 'Loading…' : adding ? 'Add to highlights' : 'Edit highlights'}
      </button>
      {editor}
      {!draft && error && <p role="alert" class="error">{error}</p>}
    </div>
  );

  return (
    <section class="card highlight-settings" aria-labelledby="highlights-title">
      <h2 id="highlights-title">Highlights</h2>
      <p class="muted small">Guests can see your picks even when All photos is off.</p>
      {!picks && error && <button type="button" class="btn small" onClick={() => load(false)}>Retry loading highlights</button>}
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
          <button type="button" class="btn primary" aria-haspopup="dialog" onClick={() => setDraft(new Set(picks.ids))}>
            <Icon name="star" />
            {picks.ids.length ? 'Edit highlights (' + picks.ids.length + ')' : 'Choose photos'}
          </button>
        </fieldset>
      )}
      {editor}
      {!draft && error && <p role="alert" class="error">{error}</p>}
    </section>
  );
}

interface BrowserProps {
  startInReview: boolean;
  event: EventAdmin;
  draft: Set<number>;
  enabled: boolean;
  busy: boolean;
  error: string;
  toggle(id: number): void;
  cancel(): void;
  save(): void;
}

const PAGE = 24;
const emptyFilters = { search: '', from: '', through: '' };

function boundary(input: string, camera: boolean, end = false) {
  if (!input) return null;
  const seconds = Date.parse(input + (camera ? 'Z' : '')) / 1000;
  return seconds + (end ? 60 : 0);
}

function photoTime(photo: HighlightPhoto) {
  if (photo.taken_at === null) return 'Time unknown';
  const stamp = new Date(photo.taken_at * 1000).toLocaleString(undefined, {
    day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit',
    hourCycle: 'h23', timeZone: photo.taken_exif ? 'UTC' : undefined,
  });
  return stamp + (photo.taken_exif ? ' · Camera' : ' · File');
}

function HighlightBrowser({ startInReview, event, draft, enabled, busy, error, toggle, cancel, save }: BrowserProps) {
  const api = useApi();
  const [filters, setFilters] = useState(emptyFilters);
  const [term, setTerm] = useState('');
  const [timeOpen, setTimeOpen] = useState(false);
  const [offset, setOffset] = useState(0);
  const [review, setReview] = useState(startInReview);
  const [index, setIndex] = useState<number | null>(null);
  const grid = useRef<HTMLDivElement>(null);
  const back = useRef<HTMLButtonElement>(null);
  const { search, from, through } = filters;
  const reversed = !!from && !!through && from > through;
  const query: HighlightSearch = {
    search: term, offset, limit: PAGE,
    camera_from: boundary(from, true), camera_until: boundary(through, true, true),
    file_from: boundary(from, false), file_until: boundary(through, false, true),
    selected: review ? [...draft] : null,
  };
  const page = usePoll(() => api.highlightPhotos(event.id, query), () => null,
    [api, event.id, term, from, through, offset, review, review ? draft : null]);
  const data = term === search.trim() ? page.data : undefined;
  const photo = index === null ? null : data?.items[index];
  const isFiltered = !!(search || from || through);

  useEffect(() => {
    if (term === search.trim()) return;
    const timer = setTimeout(() => {
      setOffset(0);
      setTerm(search.trim());
    }, 220);
    return () => clearTimeout(timer);
  }, [search, term]);

  useEffect(() => {
    if (data && grid.current) grid.current.scrollTop = 0;
    if (data && offset && !data.items.length) setOffset(Math.max(0, Math.ceil(data.total / PAGE) - 1) * PAGE);
  }, [data]);

  useEffect(() => {
    if (index !== null) back.current?.focus();
  }, [index !== null]);

  function reset(selected = false) {
    setTerm('');
    setFilters(emptyFilters);
    setReview(selected);
    setOffset(0);
    setTimeOpen(false);
  }

  function leavePhoto() {
    setIndex(null);
    requestAnimationFrame(() => {
      const opener = grid.current?.querySelectorAll<HTMLButtonElement>('.highlight-enlarge')[index ?? 0];
      opener?.focus({ preventScroll: true });
      opener?.scrollIntoView({ block: 'nearest' });
    });
  }

  function step(delta: number) {
    if (index === null || !data) return;
    const next = index + delta;
    if (next >= 0 && next < data.items.length) setIndex(next);
    else if (offset + next >= 0 && offset + next < data.total) {
      setIndex(delta < 0 ? PAGE - 1 : 0);
      setOffset(offset + delta * PAGE);
    }
  }

  function changePick(id: number) {
    if (review && draft.has(id)) {
      if (index !== null) setIndex(null);
      if (draft.size === 1) reset();
    }
    toggle(id);
  }

  return (
    <Dialog title="Choose highlights" onClose={() => {
      if (busy) return;
      if (index === null) cancel();
      else leavePhoto();
    }}>
      <div class="highlight-browser" onKeyDown={(e) => {
        if (!photo || busy) return;
        if (e.key === 'ArrowLeft') step(-1);
        if (e.key === 'ArrowRight') step(1);
      }}>
        <button class="btn small ghost highlight-close" disabled={busy} onClick={cancel}>Cancel</button>
        <div class="highlight-controls-row" hidden={index !== null}>
          <div class="highlight-search">
            <input data-autofocus type="search" aria-label="Search photos" maxLength={256} value={search}
              placeholder={event.features.people_enabled ? 'Filename, folder or person' : 'Filename or folder'}
              onInput={(e) => setFilters({ ...filters, search: e.currentTarget.value })} />
            <button class="btn small" aria-expanded={timeOpen} onClick={() => setTimeOpen(!timeOpen)}>
              {from || through ? 'Time range ✓' : 'Time range'}
            </button>
            <button class="btn small" aria-pressed={review} disabled={!draft.size && !review} onClick={() => reset(!review)}>
              {review ? 'All photos' : 'Selected (' + draft.size + ')'}
            </button>
          </div>
          {timeOpen && (
            <div class="highlight-time">
              <label>From<input type="datetime-local" value={from} onInput={(e) => {
                setOffset(0); setFilters({ ...filters, from: e.currentTarget.value });
              }} /></label>
              <label>Through<input type="datetime-local" value={through} onInput={(e) => {
                setOffset(0); setFilters({ ...filters, through: e.currentTarget.value });
              }} /></label>
              <small class={reversed ? 'error' : 'muted'}>{reversed ? 'End time must follow the start.' : 'Camera time when available. File dates use your local time.'}</small>
            </div>
          )}
        </div>
        <div class="highlight-results" ref={grid} hidden={index !== null}>
          {data && !reversed && data.items.map((item, position) => (
            <div key={item.id} class="highlight-cell">
              <button data-testid="highlight-option" data-photo-id={item.id} class="highlight-pick"
                aria-pressed={draft.has(item.id)} disabled={busy} title={item.rel_path} onClick={() => changePick(item.id)}>
                <img src={api.eventPhotoThumbUrl(event.id, item.id)} alt={item.rel_path} loading="lazy" />
                <span class="highlight-mark" aria-hidden="true">{draft.has(item.id) ? '✓' : ''}</span>
                <strong>{item.rel_path.split('/').pop()}</strong>
                <small>{photoTime(item)}</small>
              </button>
              <button class="highlight-enlarge view-expand" aria-label={'Enlarge ' + item.rel_path}
                onClick={() => setIndex(position)}>
                <Icon name="eye" />
              </button>
            </div>
          ))}
          {data && !data.total && !reversed && <p class="muted">{isFiltered ? 'No matches. Try another name or time range.' : 'No shared photos to choose yet.'}</p>}
        </div>
        {index !== null && (
          <div class="highlight-view">
            <div class="row">
              <button class="btn small" ref={back} onClick={leavePhoto}>Back to grid</button>
              {photo && <span>{offset + index + 1} of {data?.total}</span>}
            </div>
            {photo && <>
              <img key={photo.id} src={api.photoPreviewUrl(event.id, photo.id)} alt={photo.rel_path} />
              <div class="highlight-caption">
                <strong>{photo.rel_path}</strong>
                <small>{takenLine(photo.taken_at, photo.taken_exif)}</small>
              </div>
              <div class="highlight-switch">
                <button class="btn" aria-label="Previous photo" disabled={offset + index === 0} onClick={() => step(-1)}>←</button>
                <button class="btn" aria-pressed={draft.has(photo.id)} disabled={busy} onClick={() => changePick(photo.id)}>
                  {draft.has(photo.id) ? '✓ Selected' : 'Select photo'}
                </button>
                <button class="btn" aria-label="Next photo" disabled={offset + index + 1 >= (data?.total ?? 0)} onClick={() => step(1)}>→</button>
              </div>
            </>}
          </div>
        )}
        {!data && !page.error && <span class="muted" role="status">Loading photos…</span>}
        {page.error && <div role="alert" class="error">{errorText(page.error)} <button class="btn small" onClick={page.reload}>Retry</button></div>}
        {error && <p role="alert" class="error">{error}</p>}
        <div class="highlight-footer">
          <div class="highlight-options">
            <strong role="status">{draft.size} selected</strong>
            {index === null && isFiltered && <button class="btn small ghost" onClick={() => reset(review)}>Clear filters</button>}
          </div>
          {index === null && data && !reversed && data.total > PAGE && (
            <div class="highlight-pages">
              <button class="btn small" disabled={!offset} onClick={() => setOffset(offset - PAGE)}>Previous</button>
              <span>{offset + 1}–{offset + data.items.length} of {data.total}</span>
              <button class="btn small" disabled={offset + PAGE >= data.total} onClick={() => setOffset(offset + PAGE)}>Next</button>
            </div>
          )}
          <button class="btn primary" disabled={busy || !draft.size} onClick={save}>
            {busy ? 'Saving…' : enabled ? 'Save changes' : 'Save and enable'}
          </button>
        </div>
      </div>
    </Dialog>
  );
}

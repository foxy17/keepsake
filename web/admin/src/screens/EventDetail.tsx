import type { EventAdmin } from '@photofinder/shared';
import { useEffect, useRef, useState } from 'preact/hooks';
import { ApiError, errorText, useApi, usePoll } from '../api';
import { EventSettings } from '../components/EventSettings';
import { GuestsTable } from '../components/GuestsTable';
import { IndexPanel } from '../components/IndexPanel';
import { PhotosPanel } from '../components/PhotosPanel';
import { SharePanel } from '../components/SharePanel';
import { plural } from '../lib/format';
import { STATUS_LABEL } from './Events';
import './EventDetail.css';

type Tab = 'indexing' | 'photos' | 'sharing' | 'settings' | 'guests';
const TABS: { id: Tab; label: string }[] = [
  { id: 'indexing', label: 'Indexing' },
  { id: 'photos', label: 'Photos' },
  { id: 'sharing', label: 'Sharing' },
  { id: 'settings', label: 'Event settings' },
  { id: 'guests', label: 'Guests' },
];

/** The last part of a folder path (Windows or POSIX separators), or the whole path if it has none. */
export function folderName(path: string): string {
  const parts = path.split(/[\\/]+/).filter(Boolean);
  return parts[parts.length - 1] ?? path;
}

/** `#/events/:id`: one event, with tabs Indexing · Photos · Sharing · Event settings · Guests. */
export function EventDetail({ id }: { id: number }) {
  const api = useApi();
  const ev = usePoll(() => api.event(id), () => null, [api, id]);
  const [tab, setTab] = useState<Tab>('indexing');
  const tabsRef = useRef<HTMLDivElement>(null);
  const loaded = !!ev.data;

  // On a phone the tab strip scrolls sideways: fade the side that has more tabs, and keep the
  // active tab in view (scrolling only the strip, never the page).
  useEffect(() => {
    const strip = tabsRef.current;
    if (!strip) return;
    const active = strip.querySelector<HTMLElement>('[aria-selected="true"]');
    if (active) {
      const pad = 16;
      if (active.offsetLeft - pad < strip.scrollLeft) strip.scrollLeft = active.offsetLeft - pad;
      else if (active.offsetLeft + active.offsetWidth + pad > strip.scrollLeft + strip.clientWidth)
        strip.scrollLeft = active.offsetLeft + active.offsetWidth + pad - strip.clientWidth;
    }
    const update = () => {
      const max = strip.scrollWidth - strip.clientWidth;
      strip.classList.toggle('more-left', strip.scrollLeft > 1);
      strip.classList.toggle('more-right', strip.scrollLeft < max - 1);
    };
    update();
    strip.addEventListener('scroll', update, { passive: true });
    const ro = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(update) : null;
    ro?.observe(strip);
    return () => {
      strip.removeEventListener('scroll', update);
      ro?.disconnect();
    };
  }, [tab, loaded]);

  if (ev.error && !ev.data) {
    const gone = ev.error instanceof ApiError && ev.error.status === 404;
    return (
      <div class="card empty">
        <h1>{gone ? 'This event no longer exists' : "Couldn't load this event"}</h1>
        {!gone && <p class="error">{errorText(ev.error)}</p>}
        <a class="btn" href="#/events">
          Back to events
        </a>
      </div>
    );
  }
  if (!ev.data) return <p class="muted">Loading…</p>;
  const event: EventAdmin = ev.data;

  return (
    <div>
      <a class="back" href="#/events">
        ← All events
      </a>
      <div class="page-head event-masthead">
        <div class="event-head">
          <h1>
            {event.name}
            {event.status !== 'open' && <span class={`badge ${event.status}`}>{STATUS_LABEL[event.status]}</span>}
          </h1>
          <p class="muted" data-testid="event-counts">
            {plural(event.photo_count, 'photo')} · {plural(event.face_count, 'face')} · {plural(event.guest_count, 'guest')}
            {event.excluded_count > 0 && ` · ${event.excluded_count.toLocaleString('en')} not shared`}
          </p>
          <details class="event-folder" data-testid="event-folder">
            <summary>
              Folder: <strong>{folderName(event.photo_dir)}</strong>
              <span class="event-folder-more"> (show full path)</span>
            </summary>
            <span class="mono">{event.photo_dir}</span>
          </details>
        </div>
      </div>
      <div class="tabs" role="tablist" aria-label="Event sections" ref={tabsRef}>
        {TABS.map((t) => (
          <button
            key={t.id}
            id={`tab-${t.id}`}
            role="tab"
            type="button"
            aria-selected={tab === t.id}
            aria-controls="event-tabpanel"
            class={tab === t.id ? 'tab active' : 'tab'}
            data-testid={`tab-${t.id}`}
            onClick={() => setTab(t.id)}
            // On a phone the tab strip scrolls sideways: keep the focused tab in view.
            onFocus={(e) => e.currentTarget.scrollIntoView?.({ block: 'nearest', inline: 'nearest' })}
          >
            {t.label}
          </button>
        ))}
      </div>
      <div class="tab-panel" role="tabpanel" id="event-tabpanel" aria-labelledby={`tab-${tab}`}>
        {tab === 'indexing' && <IndexPanel event={event} onFinished={() => ev.reload()} />}
        {tab === 'photos' && <PhotosPanel event={event} onChange={() => ev.reload()} />}
        {tab === 'sharing' && <SharePanel event={event} />}
        {tab === 'settings' && <EventSettings event={event} onChange={(e) => ev.set(e)} />}
        {tab === 'guests' && <GuestsTable eventId={event.id} />}
      </div>
    </div>
  );
}

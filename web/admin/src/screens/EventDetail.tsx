import type { EventAdmin } from '@photofinder/shared';
import { useState } from 'preact/hooks';
import { ApiError, errorText, useApi, usePoll } from '../api';
import { EventSettings } from '../components/EventSettings';
import { GuestsTable } from '../components/GuestsTable';
import { IndexPanel } from '../components/IndexPanel';
import { PhotosPanel } from '../components/PhotosPanel';
import { SharePanel } from '../components/SharePanel';
import { plural } from '../lib/format';
import { STATUS_LABEL } from './Events';

type Tab = 'indexing' | 'photos' | 'sharing' | 'settings' | 'guests';
const TABS: { id: Tab; label: string }[] = [
  { id: 'indexing', label: 'Indexing' },
  { id: 'photos', label: 'Photos' },
  { id: 'sharing', label: 'Sharing' },
  { id: 'settings', label: 'Settings' },
  { id: 'guests', label: 'Guests' },
];

/** `#/events/:id`: one event, with tabs Indexing · Photos · Sharing · Settings · Guests. */
export function EventDetail({ id }: { id: number }) {
  const api = useApi();
  const ev = usePoll(() => api.event(id), () => null, [api, id]);
  const [tab, setTab] = useState<Tab>('indexing');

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
      <div class="page-head row">
        <div>
          <h1>
            {event.name}
            {event.status !== 'open' && <span class={`badge ${event.status}`}>{STATUS_LABEL[event.status]}</span>}
          </h1>
          <p class="muted">
            <span class="mono">{event.photo_dir}</span>
            {' · '}
            {plural(event.photo_count, 'photo')} · {plural(event.face_count, 'face')} · {plural(event.guest_count, 'guest')}
            {event.excluded_count > 0 && ` · ${event.excluded_count.toLocaleString('en')} not shared`}
          </p>
        </div>
      </div>
      <div class="tabs" role="tablist">
        {TABS.map((t) => (
          <button
            key={t.id}
            role="tab"
            type="button"
            aria-selected={tab === t.id}
            class={tab === t.id ? 'tab active' : 'tab'}
            data-testid={`tab-${t.id}`}
            onClick={() => setTab(t.id)}
          >
            {t.label}
          </button>
        ))}
      </div>
      <div class="tab-panel" role="tabpanel">
        {tab === 'indexing' && <IndexPanel event={event} onFinished={() => ev.reload()} />}
        {tab === 'photos' && <PhotosPanel event={event} onChange={() => ev.reload()} />}
        {tab === 'sharing' && <SharePanel event={event} />}
        {tab === 'settings' && <EventSettings event={event} onChange={(e) => ev.set(e)} />}
        {tab === 'guests' && <GuestsTable eventId={event.id} />}
      </div>
    </div>
  );
}

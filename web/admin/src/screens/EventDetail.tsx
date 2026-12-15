import type { EventAdmin } from '@photofinder/shared';
import { Icon } from '@photofinder/shared/navigation';
import { useContext, useEffect, useRef, useState } from 'preact/hooks';
import { ApiError, errorText, ModelsContext, useApi, usePoll } from '../api';
import { EventSettings } from '../components/EventSettings';
import { HighlightsPicker } from '../components/HighlightsPicker';
import { GuestsTable } from '../components/GuestsTable';
import { IndexPanel } from '../components/IndexPanel';
import { PeoplePanel } from '../components/PeoplePanel';
import { PhotosPanel } from '../components/PhotosPanel';
import { SharePanel } from '../components/SharePanel';
import { UploadsPanel } from '../components/UploadsPanel';
import { plural } from '../lib/format';
import { STATUS_LABEL } from './Events';
import './EventDetail.css';

type Tab = 'indexing' | 'photos' | 'uploads' | 'people' | 'sharing' | 'settings' | 'guests';
/** People is shown only while the event's People feature is on. Uploads stays right after Photos. */
const TABS: { id: Tab; label: string }[] = [
  { id: 'indexing', label: 'Indexing' },
  { id: 'photos', label: 'Photos' },
  { id: 'uploads', label: 'Uploads' },
  { id: 'people', label: 'People' },
  { id: 'sharing', label: 'Sharing' },
  { id: 'settings', label: 'Event settings' },
  { id: 'guests', label: 'Guests' },
];

/** The last part of a folder path (Windows or POSIX separators), or the whole path if it has none. */
export function folderName(path: string): string {
  const parts = path.split(/[\\/]+/).filter(Boolean);
  return parts[parts.length - 1] ?? path;
}

/** `#/events/:id`: one event, with tabs Indexing · Photos · Uploads · People · Sharing · Event settings · Guests. */
export function EventDetail({ id, phone, onTitle }: { id: number; phone: boolean; onTitle: (title: string) => void }) {
  const api = useApi();
  const ev = usePoll(() => api.event(id), () => null, [api, id]);
  const [picked, setTab] = useState<Tab>('indexing');
  const tabsRef = useRef<HTMLDivElement>(null);
  const loaded = !!ev.data;
  const peopleOn = ev.data?.features.people_enabled ?? false;
  const galleryOnly = useContext(ModelsContext)?.state === 'gallery_only';
  const tabs = TABS.filter((t) => (t.id !== 'people' || peopleOn) && (t.id !== 'indexing' || !galleryOnly));
  // The People tab goes away when the feature is switched off while it is open.
  const tab: Tab = tabs.some((t) => t.id === picked) ? picked : tabs[0].id;
  useEffect(() => onTitle(ev.data?.name ?? ''), [onTitle, ev.data?.name]);

  // Keep the active tab in view when the strip (desktop, larger text) or the phone dock (seven
  // sections at 320 px) scrolls sideways, and fade the desktop strip's edges while it overflows.
  useEffect(() => {
    const strip = tabsRef.current;
    if (!strip) return;
    const active = strip.querySelector<HTMLElement>('[aria-selected="true"]');
    if (active) {
      const pad = phone ? 24 : 16;
      if (active.offsetLeft - pad < strip.scrollLeft) strip.scrollLeft = active.offsetLeft - pad;
      else if (active.offsetLeft + active.offsetWidth + pad > strip.scrollLeft + strip.clientWidth)
        strip.scrollLeft = active.offsetLeft + active.offsetWidth + pad - strip.clientWidth;
    }
    if (phone) return;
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
  }, [tab, loaded, phone, peopleOn]);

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
  const status = event.status !== 'open' && <span class={`badge ${event.status}`}>{STATUS_LABEL[event.status]}</span>;
  const pending = event.pending_uploads ?? 0;

  return (
    <div class="event-workspace">
      {(!phone || tab === 'photos') && <header class="event-titlebar">
        {!phone && <div class="event-breadcrumb">
          <a class="back" href="#/events">← All events</a>
          <h1>{event.name}{status}</h1>
        </div>}
        {tab !== 'settings' && <HighlightsPicker key={event.id} event={event} shortcut onPublish={() => ev.reload()} />}
      </header>}
      <nav aria-label="Event navigation">
        <div class={phone ? 'dock event-dock' : 'tabs'} role="tablist" aria-label="Event sections" ref={tabsRef}>
          {tabs.map((t) => (
            <button
              key={t.id}
              id={`tab-${t.id}`}
              role="tab"
              type="button"
              aria-selected={tab === t.id}
              aria-current={tab === t.id ? 'page' : undefined}
              aria-label={t.id === 'uploads' && pending > 0 ? `${t.label}, ${pending.toLocaleString('en')} waiting` : t.label}
              aria-controls="event-tabpanel"
              class={phone ? 'dock-item' : tab === t.id ? 'tab active' : 'tab'}
              data-testid={`tab-${t.id}`}
              onClick={() => { setTab(t.id); if (phone) document.documentElement.scrollTop = 0; }}
              onFocus={(e) => { if (!phone) e.currentTarget.scrollIntoView?.({ block: 'nearest', inline: 'nearest' }); }}
            >
              {phone && <Icon name={t.id === 'uploads' ? 'photos' : t.id} />}
              {phone && t.id === 'settings' ? 'Settings' : t.label}
              {t.id === 'uploads' && pending > 0 && (
                <span class="uploads-badge" data-testid="uploads-badge" aria-hidden="true">
                  {pending > 99 ? '99+' : pending.toLocaleString('en')}
                </span>
              )}
            </button>
          ))}
        </div>
      </nav>
      <div class="tab-panel" role="tabpanel" id="event-tabpanel" aria-labelledby={`tab-${tab}`}>
        {tab === 'indexing' ? (
          <div class="page-head event-masthead">
            <div class="event-head">
              {phone && status}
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
            <button class="btn small" type="button" onClick={() => {
              setTab('settings');
              requestAnimationFrame(() => {
                const name = document.querySelector<HTMLInputElement>('#event-name');
                name?.focus();
                name?.select();
              });
            }}>Rename event</button>
          </div>
        ) : phone && status}
        {tab === 'indexing' && <IndexPanel event={event} onFinished={() => ev.reload()} />}
        {tab === 'photos' && <PhotosPanel event={event} onChange={() => ev.reload()} />}
        {tab === 'people' && <PeoplePanel event={event} />}
        {tab === 'uploads' && <UploadsPanel event={event} onChange={(e) => ev.set(e)} />}
        {tab === 'sharing' && <SharePanel event={event} />}
        {tab === 'settings' && <EventSettings event={event} onChange={(e) => ev.set(e)} />}
        {tab === 'guests' && <GuestsTable eventId={event.id} />}
      </div>
    </div>
  );
}

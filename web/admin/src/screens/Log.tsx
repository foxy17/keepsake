import type { LogEntry } from '@photofinder/shared';
import { useEffect, useState } from 'preact/hooks';
import { errorText, useApi, usePoll } from '../api';
import { formatTime, plural } from '../lib/format';
import { Where } from '../components/Where';

const PAGE = 100;

const num = (v: unknown): number | null => (typeof v === 'number' ? v : null);
const str = (v: unknown): string | null => (typeof v === 'string' && v ? v : null);
const field = (e: LogEntry, key: string): unknown =>
  e.detail && typeof e.detail === 'object' && !Array.isArray(e.detail) ? e.detail[key] : undefined;

/**
 * The photo a view or download names: its filename (the delivered `.jpg` for converted
 * downloads), else `photo #id` for entries logged before names were recorded.
 */
function photoLabel(e: LogEntry): string {
  const name = str(field(e, 'name'));
  if (name) return name;
  const id = num(field(e, 'photo_id'));
  return id === null ? 'a photo' : `photo #${id}`;
}

/** What happened, in plain words. */
export function describeEntry(e: LogEntry): string {
  const smaller = field(e, 'mode') === 'previews' ? ' (smaller copy)' : '';
  switch (e.kind) {
    case 'enter':
      return 'Entered the event';
    case 'enter_failed': {
      const name = field(e, 'name');
      return typeof name === 'string' && name ? `Wrong password (typed name: ${name})` : 'Wrong password';
    }
    case 'search': {
      const n = num(field(e, 'matches'));
      return n === null ? 'Searched with a selfie' : `Searched with a selfie · ${plural(n, 'match', 'matches')}`;
    }
    case 'view':
      return `Viewed ${photoLabel(e)}`;
    case 'download':
      return `Downloaded ${photoLabel(e)}` + smaller;
    case 'zip': {
      const n = num(field(e, 'count'));
      return (n === null ? 'Downloaded a zip' : `Downloaded ${plural(n, 'photo')} as a zip`) + smaller;
    }
    case 'upload': {
      const name = str(field(e, 'name'));
      return name ? `Added a photo: ${name}` : 'Added a photo';
    }
    default:
      return e.kind;
  }
}

/** `#/log`: every guest action, filterable by event and guest, with CSV export. */
export function Log() {
  const api = useApi();
  const [eventId, setEventId] = useState<number | undefined>(undefined);
  const [guestId, setGuestId] = useState<number | undefined>(undefined);
  const events = usePoll(() => api.events(), () => null, [api]);
  const guests = usePoll(() => api.guests(eventId), () => null, [api, eventId]);

  const [items, setItems] = useState<LogEntry[] | null>(null);
  const [next, setNext] = useState<number | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [loadingMore, setLoadingMore] = useState(false);

  const load = (offset: number) => api.log({ event_id: eventId, guest_id: guestId, offset, limit: PAGE });

  useEffect(() => {
    let live = true;
    setItems(null);
    setError(null);
    load(0).then(
      (page) => {
        if (!live) return;
        setItems(page.items);
        setNext(page.next_offset);
      },
      (e) => live && setError(e),
    );
    return () => {
      live = false;
    };
  }, [api, eventId, guestId]);

  async function more() {
    if (next === null || loadingMore) return;
    setLoadingMore(true);
    try {
      const page = await load(next);
      setItems([...(items ?? []), ...page.items]);
      setNext(page.next_offset);
    } catch (e) {
      setError(e);
    } finally {
      setLoadingMore(false);
    }
  }

  const toNum = (v: string) => (v === '' ? undefined : Number(v));

  return (
    <div>
      <div class="page-head row space">
        <div>
          <h1>Access log</h1>
          <p class="muted">Every entry, search, view and download by your guests.</p>
        </div>
        <a class="btn" data-testid="log-export" href={api.logCsvUrl({ event_id: eventId, guest_id: guestId })} download>
          Export CSV
        </a>
      </div>
      <div class="card filters">
        <label class="field inline">
          <span>Event</span>
          <select
            data-testid="log-filter-event"
            value={eventId === undefined ? '' : String(eventId)}
            onChange={(e) => {
              setEventId(toNum(e.currentTarget.value));
              setGuestId(undefined);
            }}
          >
            <option value="">All events</option>
            {(events.data ?? []).map((ev) => (
              <option key={ev.id} value={String(ev.id)}>
                {ev.name}
              </option>
            ))}
          </select>
        </label>
        <label class="field inline">
          <span>Guest</span>
          <select
            data-testid="log-filter-guest"
            value={guestId === undefined ? '' : String(guestId)}
            onChange={(e) => setGuestId(toNum(e.currentTarget.value))}
          >
            <option value="">All guests</option>
            {(guests.data ?? []).map((g) => (
              <option key={g.id} value={String(g.id)}>
                {g.name}
                {g.contact ? ` (${g.contact})` : ''}
              </option>
            ))}
          </select>
        </label>
      </div>
      {error ? (
        <p class="error" role="alert">
          {errorText(error)}
        </p>
      ) : null}
      <div class="card">
        {items === null ? (
          !error && <p class="muted">Loading…</p>
        ) : items.length === 0 ? (
          <p class="muted">Nothing here yet.</p>
        ) : (
          <div class="table-scroll" role="region" aria-label="Access log entries" tabindex={0}>
            <table class="table">
              <thead>
                <tr>
                  <th>Time</th>
                  <th>Event</th>
                  <th>Guest</th>
                  <th>What happened</th>
                  <th>Device</th>
                  <th>Where</th>
                </tr>
              </thead>
              <tbody>
                {items.map((e) => (
                  <tr key={e.id} data-testid="log-row" data-kind={e.kind} data-guest-id={e.guest_id ?? ''}>
                    <td class="nowrap">{formatTime(e.ts)}</td>
                    <td>{e.event_name}</td>
                    <td>
                      {e.guest_name ?? '—'}
                      {e.contact && <div class="muted small">{e.contact}</div>}
                    </td>
                    <td class={e.kind === 'enter_failed' ? 'warn' : undefined}>{describeEntry(e)}</td>
                    <td>{e.device}</td>
                    <td class="nowrap">
                      <Where country={e.country} ip={e.ip} />
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
        {next !== null && items && (
          <button class="btn wide ghost" onClick={more} disabled={loadingMore}>
            {loadingMore ? 'Loading…' : 'Show more'}
          </button>
        )}
      </div>
    </div>
  );
}

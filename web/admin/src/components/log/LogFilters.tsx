import type { EventAdmin, LogKind } from '@photofinder/shared';
import { useEffect, useState } from 'preact/hooks';
import type { LogFilter } from '../../api';

const SEARCH_DELAY_MS = 250;

const KINDS: Record<LogKind, string> = {
  enter: 'Entered',
  enter_failed: 'Failed password',
  search: 'Selfie search',
  view: 'Viewed a photo',
  download: 'Downloaded a photo',
  zip: 'Downloaded a zip',
  upload: 'Added a photo',
};

/** The access log's filters. Typing in the search applies after a short pause. */
export function LogFilters({ events, filter, onChange }: {
  events: EventAdmin[];
  filter: LogFilter;
  onChange: (change: LogFilter) => void;
}) {
  const [text, setText] = useState(filter.q ?? '');
  useEffect(() => {
    const q = text.trim() || undefined;
    if (q === filter.q) return;
    const timer = setTimeout(() => onChange({ q }), SEARCH_DELAY_MS);
    return () => clearTimeout(timer);
  }, [text, filter.q, onChange]);

  return (
    <div class="card filters" role="search">
      <label class="field inline">
        <span>Search guests</span>
        <input type="search" data-testid="log-search" placeholder="Name, phone or email" value={text} onInput={(e) => setText(e.currentTarget.value)} />
      </label>
      <label class="field inline">
        <span>Event</span>
        <select
          data-testid="log-filter-event"
          value={filter.event_id ?? ''}
          onChange={(e) => onChange({ event_id: e.currentTarget.value ? Number(e.currentTarget.value) : undefined })}
        >
          <option value="">All events</option>
          {events.map((ev) => (
            <option key={ev.id} value={ev.id}>
              {ev.name}
            </option>
          ))}
        </select>
      </label>
      <label class="field inline">
        <span>Action</span>
        <select
          data-testid="log-filter-kind"
          value={filter.kind ?? ''}
          onChange={(e) => onChange({ kind: (e.currentTarget.value || undefined) as LogKind | undefined })}
        >
          <option value="">All actions</option>
          {Object.entries(KINDS).map(([kind, label]) => (
            <option key={kind} value={kind}>
              {label}
            </option>
          ))}
        </select>
      </label>
      {/* Choosing an action already decides whether failed passwords show. */}
      <label class="check">
        <input
          type="checkbox"
          data-testid="log-hide-failed"
          disabled={filter.kind !== undefined}
          checked={filter.hide_failed ?? false}
          onChange={(e) => onChange({ hide_failed: e.currentTarget.checked || undefined })}
        />
        <span>Hide failed passwords</span>
      </label>
    </div>
  );
}

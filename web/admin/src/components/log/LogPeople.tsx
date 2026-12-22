import type { LogPerson } from '@photofinder/shared';
import { useId, useState } from 'preact/hooks';
import { type LogFilter, type LogQuery, useApi } from '../../api';
import { contactLine } from '../../lib/contact';
import { formatAgo, plural } from '../../lib/format';
import { usePages } from '../../lib/usePages';
import { LogEntries } from './LogEntries';
import './LogPeople.css';
import { PagedList } from './PagedList';

const PAGE = 50;

/** The matching entries of one person, or of an event's failed passwords. */
function entriesOf(p: LogPerson, filter: LogFilter): LogQuery {
  return p.guest_id === null
    ? { ...filter, event_id: p.event_id, kind: 'enter_failed' }
    : { ...filter, person: p.guest_id };
}

function PersonRow({ person, filter }: { person: LogPerson; filter: LogFilter }) {
  const [open, setOpen] = useState(false);
  const panel = useId();
  const contact = contactLine(person);
  return (
    <li data-testid="log-person">
      <button type="button" class="log-person" aria-expanded={open} aria-controls={panel} onClick={() => setOpen(!open)}>
        <span class="log-person-name">
          <strong class={person.name === null ? 'warn' : undefined}>{person.name ?? 'Failed passwords'}</strong>
          {contact && <span class="muted small">{contact}</span>}
        </span>
        <span class="muted small">{person.event_name}</span>
        <span class="muted small">
          {plural(person.entries, 'entry', 'entries')} · {formatAgo(person.last_ts)}
        </span>
      </button>
      <div id={panel} hidden={!open}>
        {open && <LogEntries query={entriesOf(person, filter)} ofPerson />}
      </div>
    </li>
  );
}

/** Who the matching entries belong to, most recently active first; a row opens to their entries. */
export function LogPeople({ filter }: { filter: LogFilter }) {
  const api = useApi();
  const pages = usePages<LogPerson>((offset) => api.logPeople({ ...filter, offset, limit: PAGE }), [api, JSON.stringify(filter)]);
  return (
    <PagedList pages={pages} empty="Nobody here yet.">
      {(items) => (
        <ul class="log-people">
          {items.map((p) => (
            <PersonRow key={`${p.event_id}:${p.guest_id}`} person={p} filter={filter} />
          ))}
        </ul>
      )}
    </PagedList>
  );
}

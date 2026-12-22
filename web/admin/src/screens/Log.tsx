import { useCallback, useState } from 'preact/hooks';
import { type LogFilter, useApi, usePoll } from '../api';
import { LogEntries } from '../components/log/LogEntries';
import { LogFilters } from '../components/log/LogFilters';
import { LogPeople } from '../components/log/LogPeople';

const VIEWS = { people: 'People', timeline: 'Timeline' } as const;
type View = keyof typeof VIEWS;

/** `#/log`: who visited and what they did, by person or as a timeline, with CSV export. */
export function Log() {
  const api = useApi();
  const [view, setView] = useState<View>('people');
  const [chosen, setChosen] = useState<LogFilter>({});
  const change = useCallback((c: LogFilter) => setChosen((f) => ({ ...f, ...c })), []);
  // An action filter already decides whether failed passwords show.
  const filter: LogFilter = chosen.kind ? { ...chosen, hide_failed: undefined } : chosen;
  const events = usePoll(() => api.events(), () => null, [api]);

  return (
    <div>
      <div class="page-head row space">
        <div>
          <h1>Access log</h1>
          <p class="muted">Who visited, and every search, view and download. Names are as typed by guests.</p>
        </div>
        <a class="btn" data-testid="log-export" href={api.logCsvUrl(filter)} download>
          Export CSV
        </a>
      </div>
      <LogFilters events={events.data ?? []} filter={filter} onChange={change} />
      <div class="card">
        <div class="row" role="group" aria-label="Show the log by">
          {(Object.keys(VIEWS) as View[]).map((v) => (
            <button key={v} type="button" class={v === view ? 'btn small primary' : 'btn small'} data-testid={`log-view-${v}`} aria-pressed={v === view} onClick={() => setView(v)}>
              {VIEWS[v]}
            </button>
          ))}
        </div>
        {view === 'people' ? <LogPeople filter={filter} /> : <LogEntries query={filter} />}
      </div>
    </div>
  );
}

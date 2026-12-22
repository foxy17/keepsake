import type { LogEntry } from '@photofinder/shared';
import { type LogQuery, useApi } from '../../api';
import { contactLine } from '../../lib/contact';
import { formatTime } from '../../lib/format';
import { describeEntry } from '../../lib/logEntry';
import { usePages } from '../../lib/usePages';
import { Where } from '../Where';
import { PagedList } from './PagedList';

const PAGE = 100;

/**
 * Log entries as a table, newest first. `ofPerson` names whose they are, and leaves out the event
 * and guest columns, which are the same in every row there.
 */
export function LogEntries({ query, ofPerson }: { query: LogQuery; ofPerson?: string }) {
  const api = useApi();
  const pages = usePages<LogEntry>((offset) => api.log({ ...query, offset, limit: PAGE }), (e) => e.id, [api, JSON.stringify(query)]);
  return (
    <PagedList pages={pages} empty="Nothing here yet.">
      {(items) => (
        <div class="table-scroll" role="region" aria-label={ofPerson ? `Log entries: ${ofPerson}` : 'Access log entries'} tabindex={0}>
          <table class="table">
            <thead>
              <tr>
                <th>Time</th>
                {!ofPerson && <th>Event</th>}
                {!ofPerson && <th>Guest</th>}
                <th>What happened</th>
                <th>Device</th>
                <th>Where</th>
              </tr>
            </thead>
            <tbody>
              {items.map((e) => (
                <tr key={e.id} data-testid="log-row" data-kind={e.kind} data-guest-id={e.guest_id ?? ''}>
                  <td class="nowrap">{formatTime(e.ts)}</td>
                  {!ofPerson && <td>{e.event_name}</td>}
                  {!ofPerson && (
                    <td>
                      {e.guest_name ?? '—'}
                      {contactLine(e) && <div class="muted small">{contactLine(e)}</div>}
                    </td>
                  )}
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
    </PagedList>
  );
}

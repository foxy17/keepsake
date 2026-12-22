import type { GuestAdmin } from '@photofinder/shared';
import { useState } from 'preact/hooks';
import { errorText, useApi, usePoll } from '../api';
import { contactLine } from '../lib/contact';
import { formatAgo, formatTime } from '../lib/format';
import { Where } from './Where';

/** Guests tab: everyone who entered this event, with a sign-out button per guest. */
export function GuestsTable({ eventId }: { eventId: number }) {
  const api = useApi();
  const list = usePoll(() => api.guests(eventId), () => null, [api, eventId]);
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState<number | null>(null);

  async function revoke(g: GuestAdmin) {
    setPending(g.id);
    setError(null);
    try {
      await api.revokeGuest(g.id);
      list.set((list.data ?? []).map((x) => (x.id === g.id ? { ...x, revoked: true } : x)));
    } catch (e) {
      setError(errorText(e));
    } finally {
      setPending(null);
    }
  }

  if (!list.data) return <div class="card">{list.error ? <p class="error">{errorText(list.error)}</p> : <p class="muted">Loading…</p>}</div>;
  const now = Date.now() / 1000;

  return (
    <div class="card">
      <div class="row space">
        <div>
          <h2>Guests</h2>
          <p class="muted small">
            Everyone who entered this event. Signing someone out does not prevent them from entering again.
          </p>
        </div>
        <button class="btn ghost small" onClick={() => list.reload()}>
          Refresh
        </button>
      </div>
      {error && (
        <p class="error" role="alert">
          {error}
        </p>
      )}
      {list.data.length === 0 ? (
        <p class="muted">No guests yet. Share the link from the Sharing tab.</p>
      ) : (
        <div class="table-scroll" role="region" aria-label="Guests" tabIndex={0}>
          <table class="table">
            <thead>
              <tr>
                <th>Guest</th>
                <th>Device</th>
                <th>Where</th>
                <th>First seen</th>
                <th>Last seen</th>
                <th class="num">Searches</th>
                <th class="num">Views</th>
                <th class="num">Downloads</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {list.data.map((g) => (
                <tr key={g.id} data-testid="guest-row" data-guest-id={g.id} data-revoked={String(g.revoked)} class={g.revoked ? 'dim' : undefined}>
                  <td>
                    <strong>{g.name}</strong>
                    {contactLine(g) && <div class="muted small">{contactLine(g)}</div>}
                  </td>
                  <td>{g.device}</td>
                  <td class="nowrap">
                    <Where country={g.country} ip={g.ip} />
                  </td>
                  <td class="nowrap">{formatTime(g.first_seen)}</td>
                  <td class="nowrap">{formatAgo(g.last_seen, now)}</td>
                  <td class="num">{g.searches}</td>
                  <td class="num">{g.views}</td>
                  <td class="num">{g.downloads}</td>
                  <td class="right">
                    {g.revoked ? (
                      <span class="badge closed">Signed out</span>
                    ) : (
                      <button class="btn small" data-testid="guest-revoke" disabled={pending === g.id} onClick={() => revoke(g)}>
                        Sign out guest
                      </button>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}

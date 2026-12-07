import type { GuestPage } from '@photofinder/shared';
import { errorText, useApi, usePoll } from '../api';
import { formatAgo, formatRate } from '../lib/format';
import { Where } from '../components/Where';

export const PAGE_LABEL: Record<GuestPage, string> = {
  landing: 'Entering the password',
  selfie: 'Taking a selfie',
  mine: 'Their photos',
  all: 'All photos',
  viewer: 'Looking at a photo',
};

/**
 * `#/live`: guests active in the last minute, upload speed, the selfie queue and, while the free
 * link runs, how many of its requests this PC is answering now (counted here, not Cloudflare's
 * own count). Refreshes every 5 s.
 */
export function Live() {
  const api = useApi();
  const live = usePoll(() => api.live(), () => 5000, [api]);
  const d = live.data;
  const now = Date.now() / 1000;

  return (
    <div>
      <div class="page-head">
        <h1>Live now</h1>
        <p class="muted">Guests using the gallery right now. Updates every few seconds.</p>
      </div>
      {live.error && (
        <p class="error" role="alert">
          {errorText(live.error)}
        </p>
      )}
      {!d ? (
        !live.error && <p class="muted">Loading…</p>
      ) : (
        <>
          <div class="stats">
            <div class="card stat">
              <span class="stat-label">Guests online</span>
              <span class="stat-value">{d.guests.length}</span>
            </div>
            <div class="card stat">
              <span class="stat-label">Upload speed in use</span>
              <span class="stat-value" data-testid="bandwidth">
                {formatRate(d.bandwidth_bps)}
              </span>
              <span class="muted small">If photos load slowly, set downloads to smaller copies.</span>
            </div>
            <div class="card stat">
              <span class="stat-label">Selfies waiting</span>
              <span class="stat-value">{d.selfie_queue}</span>
            </div>
            {d.tunnel_load && (
              <div class="card stat">
                <span class="stat-label">Requests your PC is answering</span>
                <span class="stat-value" data-testid="tunnel-load">
                  {d.tunnel_load.in_flight}
                  <span class="muted small nowrap"> right now</span>
                </span>
                <span class="muted small">
                  {d.tunnel_load.peak >= d.tunnel_load.soft_limit
                    ? 'Busy: photos are waiting a moment before they load.'
                    : `Highest in the last minute: ${d.tunnel_load.peak}.`}
                </span>
              </div>
            )}
          </div>
          <div class="card">
            {d.guests.length === 0 ? (
              <p class="muted">Nobody is looking at photos right now.</p>
            ) : (
              <div class="table-scroll" role="region" aria-label="Guests online now" tabIndex={0}>
                <table class="table">
                  <thead>
                    <tr>
                      <th>Guest</th>
                      <th>Event</th>
                      <th>Device</th>
                      <th>Where</th>
                      <th>Doing</th>
                      <th>Last seen</th>
                    </tr>
                  </thead>
                  <tbody>
                    {d.guests.map((g) => (
                      <tr key={g.guest_id} data-testid="live-row" data-guest-id={g.guest_id}>
                        <td>
                          <span class="dot live" aria-hidden="true" /> <strong>{g.name}</strong>
                        </td>
                        <td>{g.event_name}</td>
                        <td>{g.device}</td>
                        <td class="nowrap">
                          <Where country={g.country} />
                        </td>
                        <td>{PAGE_LABEL[g.page] ?? g.page}</td>
                        <td class="nowrap">{formatAgo(g.last_seen, now)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </div>
        </>
      )}
    </div>
  );
}

import { GuestPreview } from './GuestPreview';
import { APP_NAME, type EventAdmin, type TunnelAction, type TunnelStatus } from '@photofinder/shared';
import { useEffect, useRef, useState } from 'preact/hooks';
import { errorText, useApi, usePoll } from '../api';
import { guestLink, guestOrigin, inviteMessage } from '../lib/invite';
import { QrCode, qrCanvas } from './QrCode';
import { ShareFolders } from './ShareFolders';
import './SharePanel.css';

const settling = (t: TunnelStatus | undefined) => t?.state === 'downloading' || t?.state === 'starting';

/** One message per link state (review S1). The connector is shared by every event, so the running text says so. */
function stateMessage(t: TunnelStatus): string {
  switch (t.state) {
    case 'stopped':
      return 'Start a public link so guests can open their invitations.';
    case 'downloading':
      return 'Downloading the connector for the first time.';
    case 'starting':
      return 'Starting the public link. This can take up to 30 seconds.';
    case 'running':
      return `Keep this computer awake and ${APP_NAME} open. Stopping the public link disconnects all events from this link.`;
    case 'error':
      return 'The public link is unavailable. Check your internet connection and try again.';
  }
}

/** Puts text on the clipboard; falls back to a hidden textarea where the async API is missing or refused. */
async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const ta = document.createElement('textarea');
    ta.value = text;
    ta.setAttribute('readonly', '');
    ta.style.position = 'fixed';
    ta.style.opacity = '0';
    document.body.appendChild(ta);
    ta.select();
    let ok = false;
    try {
      ok = document.execCommand('copy');
    } catch {
      ok = false;
    }
    ta.remove();
    return ok;
  }
}

/** Sharing tab: start/stop the public link, the event's link, QR code and invite message. */
export function SharePanel({ event }: { event: EventAdmin }) {
  const api = useApi();
  const tunnel = usePoll(() => api.tunnel(), (t) => (settling(t) ? 2000 : 10_000), [api]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [draft, setDraft] = useState<string>();
  const [password, setPassword] = useState('');
  const [copied, setCopied] = useState<'link' | 'invite' | 'failed' | null>(null);
  const copiedTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(copiedTimer.current), []);

  async function command(action: TunnelAction | { origin: string }) {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      tunnel.set(await (typeof action === 'string' ? api.tunnelCommand(action) : api.setOrigin(action.origin)));
      setDraft(undefined);
      setCopied(null);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  async function copy(what: 'link' | 'invite', text: string) {
    const ok = await copyText(text);
    clearTimeout(copiedTimer.current);
    setCopied(ok ? what : 'failed');
    copiedTimer.current = setTimeout(() => setCopied(null), 2500);
    // A failed copy shared nothing, so keep any changed-link notice in place.
    if (ok) await acknowledge();
  }

  async function acknowledge() {
    try {
      await api.tunnelAck();
      if (tunnel.data) tunnel.set({ ...tunnel.data, url_changed: false });
    } catch {
      // Not worth bothering the owner; the notice just stays.
    }
  }

  const t = tunnel.data;
  if (!t) {
    return <div class="card">{tunnel.error ? <p class="error">{errorText(tunnel.error)}</p> : <p class="muted">Loading…</p>}</div>;
  }

  const origin = guestOrigin(t);
  const domain = draft ?? t.permanent_url ?? '';
  const link = origin ? guestLink(origin, event.slug) : '';
  const guestPassword = event.passwordless ? '' : password;
  const qrLink = origin ? guestLink(origin, event.slug, guestPassword) : '';
  const invite = origin ? inviteMessage(event.name, link, guestPassword || undefined) : '';

  const fileName = `${event.slug}-qr.png`;
  async function exportQr(share: boolean) {
    setError(null);
    try {
      const canvas = qrCanvas(qrLink);
      if (share) {
        const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve));
        if (!blob) throw new Error();
        const files = [new File([blob], fileName, { type: 'image/png' })];
        await navigator.share({ files, title: event.name, text: link });
      } else {
        const a = document.createElement('a');
        a.href = canvas.toDataURL('image/png');
        a.download = fileName;
        a.click();
      }
      await acknowledge();
    } catch (e) {
      if (e instanceof DOMException && e.name === 'AbortError') return;
      setError(share ? 'Could not share the QR image. Download it to share it manually.' : 'Could not download the QR image.');
    }
  }

  const message = t.permanent_url
    ? 'Guest links use your permanent domain. Keep this computer, Keepsake and your routing service running.'
    : stateMessage(t);
  const action =
    t.permanent_url && (t.state === 'stopped' || t.state === 'error') ? null :
    t.state === 'stopped' || t.state === 'error' ? (
      <button class="btn primary" data-testid="tunnel-start" disabled={busy} onClick={() => command('start')}>
        {t.state === 'error' ? 'Try again' : 'Start public link'}
      </button>
    ) : (
      // The server has no separate cancel: stopping also ends a download or start in progress.
      <button class="btn" data-testid="tunnel-stop" disabled={busy} onClick={() => command('stop')}>
        {t.permanent_url ? 'Stop temporary tunnel' : t.state === 'running' ? 'Stop public link' : 'Cancel'}
      </button>
    );

  return (
    <div class="share">
      <div class="card">
        <div class="row space">
          <div>
            <h2>Public link</h2>
            {/* Polite live region: the text changes only when the state does, so each change (a failure included) is announced once. */}
            <p
              class={t.state === 'error' ? 'error share-status' : settling(t) ? 'status-line share-status' : 'muted share-status'}
              data-testid="tunnel-status"
              role="status"
              aria-live="polite"
            >
              {settling(t) && <span class="spinner" aria-hidden="true" />}
              {message}
            </p>
          </div>
          <div class="actions">{action}</div>
        </div>

        <details class="share-details">
          <summary>Permanent domain for all events</summary>
          <p>
            Route your HTTPS domain to the guest server at <code>http://127.0.0.1:{t.public_port}</code> using a named tunnel
            or reverse proxy. Keep the admin port private. Quick Tunnel addresses change after a restart.
          </p>
          <p>Saving changes the links Keepsake generates. Set up routing separately and test your link before sending it.</p>
          <label class="field">
            <span>Permanent HTTPS domain</span>
            <input type="url" value={domain} placeholder="https://photos.example.com" onInput={(e) => setDraft(e.currentTarget.value)} />
          </label>
          <div class="actions">
            <button class="btn" disabled={busy || !domain.trim() || domain === t.permanent_url}
              onClick={() => command({ origin: domain.trim() })}>Save domain</button>
            {t.permanent_url && <button class="btn" disabled={busy} onClick={() => command({ origin: '' })}>Clear domain</button>}
          </div>
        </details>
        {t.state === 'error' && t.error && !t.permanent_url && (
          <details class="share-details" data-testid="tunnel-error-details">
            <summary>Technical details</summary>
            <pre>{t.error}</pre>
          </details>
        )}
        {error && (
          <p class="error" role="alert">
            {error}
          </p>
        )}
        {event.status === 'closed' && (
          <p class="note">This event is closed, so guests who open the link will see that it's closed. Change it in Event settings.</p>
        )}

        {origin && (
          <>
            {t.url_changed && (
              <p class="notice" data-testid="link-changed-notice" role="status">
                Your public link changed since you last shared it. Re-share the new link.
              </p>
            )}
            <div class="link-row">
              <a class="share-link mono" data-testid="share-link" href={link} target="_blank" rel="noreferrer">
                {link}
              </a>
              <button class="btn primary" data-testid="share-copy-link" onClick={() => copy('link', link)}>
                {copied === 'link' ? 'Copied!' : 'Copy link'}
              </button>
            </div>
            {copied === 'failed' && <p class="error small">Couldn't copy automatically. Select the text and copy it by hand.</p>}
          </>
        )}
      </div>

      {!origin && <div class="card"><GuestPreview event={event} kind="event" tunnel={t} href={guestLink('', event.slug)} /></div>}
      <ShareFolders key={event.id} event={event} tunnel={t} />
      {origin && (
        <div class="share-grid">
          <div class="card">
            <h2>QR code</h2>
            <GuestPreview event={event} kind="event" tunnel={t} href={qrLink} embedded={!!guestPassword} />
            <p class="muted small">Print it or show it on a screen. Guests scan it with their phone camera.</p>
            <div class="qr-box" data-testid="share-qr" data-value={qrLink}>
              <QrCode value={qrLink} label={`QR code for ${qrLink}`} />
            </div>
            <div class="actions">
              {navigator.canShare?.({ files: [new File(['png'], fileName, { type: 'image/png' })] }) && (
                <button class="btn primary" onClick={() => exportQr(true)}>Share QR image</button>
              )}
              <button class="btn" onClick={() => exportQr(false)}>Download QR image</button>
            </div>
          </div>
          <div class="card">
            <h2>Invite guests</h2>
            {!event.passwordless && (
              <div class="field">
                <label>
                  <span>Optional guest password</span>
                  <input
                    data-testid="share-password"
                    placeholder="Leave empty to keep the password out"
                    autocomplete="off"
                    spellcheck={false}
                    aria-describedby="share-password-hint"
                    value={password}
                    onInput={(e) => setPassword(e.currentTarget.value)}
                  />
                </label>
                <small class="hint" id="share-password-hint">
                  The QR code fills in this password. The invite message includes it as text. Copy link shares only the link.
                </small>
              </div>
            )}
            <p class="invite-text" data-testid="share-invite-text">
              {invite}
            </p>
            <button class="btn primary wide" data-testid="share-copy-invite" onClick={() => copy('invite', invite)}>
              {copied === 'invite' ? 'Copied!' : 'Copy invite message'}
            </button>
          </div>
        </div>
      )}
    </div>
  );
}

import { APP_NAME, type EventAdmin, type TunnelAction, type TunnelStatus } from '@photofinder/shared';
import { useEffect, useRef, useState } from 'preact/hooks';
import { errorText, useApi, usePoll } from '../api';
import { guestLink, inviteMessage } from '../lib/invite';
import { QrCode, qrPngDataUrl } from './QrCode';

const settling = (t: TunnelStatus | undefined) => t?.state === 'downloading' || t?.state === 'starting';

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
  const [password, setPassword] = useState('');
  const [copied, setCopied] = useState<'link' | 'invite' | 'failed' | null>(null);
  const copiedTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(copiedTimer.current), []);

  async function command(action: TunnelAction) {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      tunnel.set(await api.tunnelCommand(action));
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
    // Copying means the owner is sharing this link: remember it so a later change gets flagged.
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

  const running = t.state === 'running' && !!t.url;
  const link = running ? guestLink(t.url!, event.slug) : '';
  const qrLink = running ? guestLink(t.url!, event.slug, password) : '';
  const invite = running ? inviteMessage(event.name, link, password || undefined) : '';

  return (
    <div class="share">
      <div class="card">
        <div class="row space">
          <div>
            <h2>Public link</h2>
            <p class="muted">
              {running
                ? `Guests can open this link on their phones from anywhere. It stays up while ${APP_NAME} and the link are running.`
                : 'Start a public link so guests can open the photos on their phones from anywhere. It is free and needs no account.'}
            </p>
          </div>
          <div class="actions">
            {t.state === 'stopped' || t.state === 'error' ? (
              <button class="btn primary" data-testid="tunnel-start" disabled={busy} onClick={() => command('start')}>
                Start public link
              </button>
            ) : (
              <button class="btn" data-testid="tunnel-stop" disabled={busy} onClick={() => command('stop')}>
                Stop public link
              </button>
            )}
          </div>
        </div>

        {t.state === 'downloading' && (
          <p class="status-line">
            <span class="spinner" aria-hidden="true" /> Getting ready (first time only: downloading the Cloudflare connector)…
          </p>
        )}
        {t.state === 'starting' && (
          <p class="status-line">
            <span class="spinner" aria-hidden="true" /> Starting the public link… this can take up to 30 seconds.
          </p>
        )}
        {t.state === 'error' && (
          <p class="error" role="alert">
            The public link stopped: {t.error ?? 'unknown error'}. Check the internet connection and start it again.
          </p>
        )}
        {error && (
          <p class="error" role="alert">
            {error}
          </p>
        )}
        {event.status === 'closed' && (
          <p class="note">This event is closed, so guests who open the link will see that it's closed. Change it under Settings.</p>
        )}

        {running && (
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

      {running && (
        <div class="share-grid">
          <div class="card">
            <h2>QR code</h2>
            <p class="muted small">Print it or show it on a screen. Guests scan it with their phone camera.</p>
            <div class="qr-box" data-testid="share-qr" data-value={qrLink}>
              <QrCode value={qrLink} label={`QR code for ${qrLink}`} />
            </div>
            <button
              class="btn wide"
              onClick={() => {
                const a = document.createElement('a');
                a.href = qrPngDataUrl(qrLink);
                a.download = `${event.slug}-qr.png`;
                a.click();
              }}
            >
              Download QR image
            </button>
          </div>
          <div class="card">
            <h2>Invite guests</h2>
            <div class="field">
              <label>
                <span>Include password in QR and invite (type it here)</span>
                <input
                  data-testid="share-password"
                  placeholder="Leave empty to keep the password out"
                  value={password}
                  onInput={(e) => setPassword(e.currentTarget.value)}
                />
              </label>
              <small class="hint">
                {APP_NAME} can't show the event password (it's stored safely scrambled), so type it here if you want guests to get in
                with one tap.
              </small>
            </div>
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

import type { EventAdmin, LinkKind, ShareLink, TunnelStatus } from '@photofinder/shared';
import { Dialog } from '@photofinder/shared/navigation';
import { useEffect, useRef, useState } from 'preact/hooks';
import { errorText, useApi, usePoll } from '../api';
import { plural } from '../lib/format';
import './People.css';

export interface LinkListProps {
  event: EventAdmin;
  /** Whose links: a person's or an accepted family's. */
  kind: LinkKind;
  targetId: number;
}

const settling = (t: TunnelStatus | undefined) => t?.state === 'downloading' || t?.state === 'starting';

/**
 * The public address of a link: the tunnel's address joined with the link's path (the same
 * trimming as `guestLink` in `lib/invite.ts`). Null while the public link is off.
 */
export function linkAddress(t: TunnelStatus | undefined, path: string): string | null {
  if (t?.state !== 'running' || !t.url) return null;
  return `${t.url.replace(/\/+$/, '')}${path}`;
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

/** A person's or a family's share links: create, copy, see visits, revoke. */
export function LinkList({ event, kind, targetId }: LinkListProps) {
  const api = useApi();
  const on = event.features.person_links;
  const tunnel = usePoll(() => api.tunnel(), (t) => (settling(t) ? 2000 : 10_000), [api]);
  const all = usePoll(() => api.links(event.id), () => null, [api, event.id]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [revoking, setRevoking] = useState<ShareLink | null>(null);
  const [copied, setCopied] = useState<{ id: number; ok: boolean } | null>(null);
  const copiedTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(copiedTimer.current), []);

  if (!on) {
    return (
      <div class="people-links">
        <h3>Share link</h3>
        <p class="muted small" data-testid="links-off">
          Person links are turned off in Event settings.
        </p>
      </div>
    );
  }

  const links = (all.data ?? []).filter((l) => l.kind === kind && l.target_id === targetId);
  const t = tunnel.data;
  const tunnelOn = t?.state === 'running' && !!t.url;

  async function run(work: () => Promise<void>) {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await work();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  const create = () =>
    run(async () => {
      const l = await api.createLink(event.id, { kind, target_id: targetId });
      all.set([...(all.data ?? []), l]);
    });

  const revoke = (link: ShareLink) =>
    run(async () => {
      const l = await api.revokeLink(event.id, link.id);
      all.set((all.data ?? []).map((x) => (x.id === l.id ? l : x)));
    });

  async function copy(link: ShareLink, address: string) {
    const ok = await copyText(address);
    clearTimeout(copiedTimer.current);
    setCopied({ id: link.id, ok });
    copiedTimer.current = setTimeout(() => setCopied(null), 2500);
  }

  return (
    <div class="people-links">
      <h3>Share link</h3>
      <p class="muted small">
        Guests who open a share link see these photos after the event password, with no selfie needed.
      </p>
      {all.error && !all.data && <p class="error">{errorText(all.error)}</p>}
      {links.length > 0 && (
        <ul class="link-list">
          {links.map((l) => {
            const address = linkAddress(t, l.path);
            return (
              <li key={l.id} class={'link-item' + (l.revoked ? ' revoked' : '')} data-testid="link-row">
                <span class="link-address mono" data-testid="link-address">
                  {address ?? l.path}
                </span>
                <span class="link-meta">
                  <span class="muted small" data-testid="link-visits">
                    {plural(l.visits, 'visit')}
                  </span>
                  {l.revoked ? (
                    <span class="badge">No longer works</span>
                  ) : (
                    <>
                      <button
                        type="button"
                        class="btn small"
                        data-testid="link-copy"
                        disabled={!address}
                        onClick={() => address && void copy(l, address)}
                      >
                        {copied?.id === l.id && copied.ok ? 'Copied!' : 'Copy'}
                      </button>
                      <button type="button" class="btn small danger" data-testid="link-revoke" disabled={busy} onClick={() => setRevoking(l)}>
                        Revoke
                      </button>
                    </>
                  )}
                </span>
                {copied?.id === l.id && !copied.ok && (
                  <span class="error small">Couldn't copy automatically. Select the text and copy it by hand.</span>
                )}
              </li>
            );
          })}
        </ul>
      )}
      {t && !tunnelOn && links.some((l) => !l.revoked) && (
        <p class="note small" data-testid="links-tunnel-off">
          Start the public link in the Sharing tab to get the full address.
        </p>
      )}
      <button type="button" class="btn small" data-testid="link-create" disabled={busy || !all.data} onClick={() => void create()}>
        Create link
      </button>
      {error && (
        <p class="error" role="alert">
          {error}
        </p>
      )}
      {revoking && (
        <Dialog title="Revoke this link?" onClose={() => setRevoking(null)}>
          <p>Guests with this link will no longer see these photos.</p>
          <div class="dialog-actions">
            <button type="button" class="btn ghost" data-testid="dialog-cancel" onClick={() => setRevoking(null)}>
              Cancel
            </button>
            <button
              type="button"
              class="btn danger"
              data-testid="dialog-confirm"
              onClick={() => {
                const l = revoking;
                setRevoking(null);
                void revoke(l);
              }}
            >
              Revoke
            </button>
          </div>
        </Dialog>
      )}
    </div>
  );
}

import { GuestPreview } from './GuestPreview';
import type { EventAdmin, LinkKind, ShareLink, TunnelStatus } from '@photofinder/shared';
import { Dialog } from '@photofinder/shared/navigation';
import { useEffect, useRef, useState } from 'preact/hooks';
import { errorText, useApi, usePoll } from '../api';
import { guestOrigin } from '../lib/invite';
import { plural } from '../lib/format';
import './People.css';

/**
 * The tunnel and the event's links, read once for every LinkList on a page (a person page, or
 * the families list) and passed down. Undefined until the first answer.
 */
export interface ShareData {
  tunnel: TunnelStatus | undefined;
  links: ShareLink[] | undefined;
  error: unknown;
  /** Puts a created or revoked link into the list. */
  update: (link: ShareLink) => void;
}

export interface LinkListProps {
  event: EventAdmin;
  /** Whose links: a person's or an accepted family's. */
  kind: LinkKind;
  targetId: number;
  share: ShareData;
}

const settling = (t: TunnelStatus | undefined) => t?.state === 'downloading' || t?.state === 'starting';

/**
 * One poll for a page's share links: the tunnel (like SharePanel: every 2 s while it settles,
 * else every 10 s) and the links with it, so visit counts stay current. Nothing is asked while
 * person links are off.
 */
export function useShareData(event: EventAdmin): ShareData {
  const api = useApi();
  const on = event.features.person_links;
  const poll = usePoll(
    async () => {
      if (!on) return null;
      // A tunnel failure still lists the links, with their paths alone.
      const [tunnel, links] = await Promise.all([api.tunnel().catch(() => undefined), api.links(event.id)]);
      return { tunnel, links };
    },
    (v) => (on ? (settling(v?.tunnel) ? 2000 : 10_000) : null),
    [api, event.id, on],
  );
  const d = poll.data;
  return {
    tunnel: d?.tunnel,
    links: d?.links,
    error: poll.error,
    update: (link) => {
      if (!d) return;
      const known = d.links.some((x) => x.id === link.id);
      poll.set({ ...d, links: known ? d.links.map((x) => (x.id === link.id ? link : x)) : [...d.links, link] });
    },
  };
}

/**
 * The public address of a link: the tunnel's address joined with the link's path (the same
 * trimming as `guestLink` in `lib/invite.ts`). Null while the public link is off.
 */
export function linkAddress(t: TunnelStatus | undefined, path: string): string | null {
  const origin = guestOrigin(t);
  if (!origin) return null;
  return `${origin.replace(/\/+$/, '')}${path}`;
}

/** Puts text on the clipboard; falls back to a hidden textarea where the async API is missing or refused. */
export async function copyText(text: string): Promise<boolean> {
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
export function LinkList({ event, kind, targetId, share }: LinkListProps) {
  const api = useApi();
  const on = event.features.person_links;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [revoking, setRevoking] = useState<ShareLink | null>(null);
  const [copied, setCopied] = useState<{ id: number; ok: boolean } | null>(null);
  const copiedTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(copiedTimer.current), []);
  // After a revoke its buttons are gone: focus goes to "Create link", which always stays.
  const createRef = useRef<HTMLButtonElement>(null);
  const [focusTick, setFocusTick] = useState(0);
  useEffect(() => {
    if (focusTick > 0) createRef.current?.focus();
  }, [focusTick]);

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

  const links = (share.links ?? []).filter((l) => l.kind === kind && l.target_id === targetId);
  const t = share.tunnel;
  const tunnelOn = !!guestOrigin(t);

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
      share.update(l);
    });

  async function revoke(link: ShareLink) {
    let done = false;
    await run(async () => {
      share.update(await api.revokeLink(event.id, link.id));
      done = true;
    });
    // Once "Create link" is enabled again (after `busy` clears).
    if (done) setFocusTick((n) => n + 1);
  }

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
        Guests who open a share link see these photos after signing in, with no selfie needed.
      </p>
      {!!share.error && !share.links && <p class="error">{errorText(share.error)}</p>}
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
                {!l.revoked && <GuestPreview event={event} kind={kind} href={address ?? l.path} tunnel={t} />}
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
      <p class="muted small" data-testid="link-name-note">
        Guests who open this link see the name you gave.
      </p>
      <button type="button" class="btn small" data-testid="link-create" ref={createRef} disabled={busy || !share.links} onClick={() => void create()}>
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

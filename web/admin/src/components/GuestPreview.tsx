import type { EventAdmin, FieldRule, LinkKind, TunnelStatus } from '@photofinder/shared';
import { useContext } from 'preact/hooks';
import { ModelsContext } from '../api';
import './GuestPreview.css';

type Invite = 'event' | LinkKind | 'folder';

export function invitationState(event: EventAdmin, kind: Invite, galleryOnly: boolean, now: number) {
  const f = event.features;
  const expired = f.expires_at !== null && now >= f.expires_at;
  const requiresLink = kind === 'event' && galleryOnly && !event.allow_all_photos && !event.highlights;
  const blocked = expired ? 'This invitation has expired.'
    : event.status === 'closed' ? 'This event is closed.'
    : event.status === 'locked' ? 'This event is locked to new guests.'
    : requiresLink ? 'New guests need a personal, family or folder link.' : null;
  const uploads = !blocked && f.uploads_enabled && (!f.uploads_until || now < f.uploads_until);
  return { blocked, uploads };
}

export function GuestPreview({ event, tunnel, kind, href, embedded = false }: {
  event: EventAdmin;
  tunnel?: TunnelStatus;
  kind: Invite;
  href: string;
  embedded?: boolean;
}) {
  const galleryOnly = useContext(ModelsContext)?.state === 'gallery_only';
  const f = event.features;
  const now = Date.now() / 1000;
  const folder = kind === 'folder';
  const { blocked, uploads } = invitationState(event, kind, galleryOnly, now);
  const asks = (rule: FieldRule, label: string) => rule !== 'hidden' && (rule === 'optional' ? `${label} (optional)` : label);
  const access = [
    'Name', asks(event.entry_fields.phone, 'phone'), asks(event.entry_fields.email, 'email'),
    !folder && !event.passwordless && 'guest password',
  ].filter(Boolean).join(', ');
  const photos = folder ? ['Selected photos', event.highlights && 'Event highlights', !galleryOnly && 'Event-wide selfie matches'].filter(Boolean).join(' · ') : [
    kind === 'person' && 'Personal collection', kind === 'family' && 'Family collection',
    event.allow_all_photos && 'All photos', event.highlights && 'Highlights', !galleryOnly && 'Selfie matches',
  ].filter(Boolean).join(' · ');
  const downloads = blocked || event.download_mode === 'none' || (f.downloads_until && now >= f.downloads_until)
    ? 'Off' : event.download_mode === 'previews' ? 'Previews only' : 'Originals';
  const target = new URL(href, location.origin);
  if (href.startsWith('/') && tunnel?.public_port && location.protocol === 'http:' && Number(location.port) + 1 === tunnel.public_port) {
    target.port = String(tunnel.public_port);
  }
  const temporary = !tunnel?.permanent_url && tunnel?.state === 'running';
  const label = { event: 'Event invitation', folder: 'Share folder', person: 'Personal link', family: 'Family link' }[kind];
  return (
    <details class="guest-check" open={kind === 'event'}>
      <summary>{label} · Check access</summary>
      {blocked && <p role="status" class="error">{blocked}</p>}
      <dl>
        <dt>Entry</dt><dd>{blocked ? 'Unavailable' : access}</dd>
        <dt>Photos</dt><dd>{blocked ? 'Unavailable' : photos}</dd>
        <dt>Uploads</dt><dd>{uploads ? 'On' : 'Off'}</dd>
        <dt>Downloads</dt><dd>{downloads}</dd>
        <dt>Expires</dt><dd>{f.expires_at ? new Date(f.expires_at * 1000).toLocaleString() : 'No deadline'}</dd>
      </dl>
      {temporary && <p class="note">Temporary address. Restarting the tunnel changes this link. Set a permanent domain before printing.</p>}
      {tunnel?.permanent_url && <p class="muted small">Permanent address. Keep the same domain and route after a restart.</p>}
      {embedded && <p class="note">Anyone who scans this QR code gets the password.</p>}
      {!blocked && <a class="btn small" href={target.href} target="_blank" rel="noreferrer">Try as a guest</a>}
      <p class="muted small">{href.startsWith('/') ? 'Local preview only. Set up a public address to test from another network.' : 'Public access unverified. Open the invitation in a private tab on mobile data to check it without an existing session.'}</p>
    </details>
  );
}

import type { EventAdmin, TunnelStatus } from '@photofinder/shared';
import { useContext, useState } from 'preact/hooks';
import { ModelsContext, useApi } from '../api';
import { guestLink, guestOrigin } from '../lib/invite';
import { invitationState } from './GuestPreview';
import { copyText } from './LinkList';

function reminder(event: EventAdmin, tunnel: TunnelStatus, galleryOnly: boolean) {
  const origin = guestOrigin(tunnel);
  const { uploads, blocked } = invitationState(event, 'event', galleryOnly, Date.now() / 1000);
  const link = origin ? guestLink(origin, event.slug) : '';
  const f = event.features;
  const end = Math.min(f.uploads_until ?? Infinity, f.expires_at ?? Infinity);
  let text = 'Thanks for joining us at ' + event.name + '! See the photos here\n' + link;
  if (uploads) {
    const until = Number.isFinite(end)
      ? ' until ' + new Date(end * 1000).toLocaleString(undefined, { timeZoneName: 'short' }) : '';
    text += '\nYou can add your photos' + until + '.';
  }
  return { text, link, blocked: blocked || (!origin && 'Set up a public link first.') };
}

export function Reminder({ event, tunnel }: { event: EventAdmin; tunnel: TunnelStatus }) {
  const api = useApi();
  const galleryOnly = useContext(ModelsContext)?.state === 'gallery_only';
  const current = reminder(event, tunnel, galleryOnly);
  const [draft, setDraft] = useState<{ base: string; text: string }>();
  const [notice, setNotice] = useState('');
  const [busy, setBusy] = useState(false);
  const stale = draft && draft.base !== current.text;
  const text = draft?.text ?? current.text;
  const missing = current.link && !text.includes(current.link);

  async function copy() {
    setBusy(true);
    setNotice('');
    try {
      const [latest, address] = await Promise.all([api.event(event.id), api.tunnel()]);
      const fresh = reminder(latest, address, galleryOnly);
      if (fresh.blocked || fresh.text !== current.text) {
        setNotice((fresh.blocked || 'The link or event details changed.') + ' Reload Sharing before copying.');
        return;
      }
      setNotice(await copyText(text) ? 'Reminder copied.' : 'Select the reminder and copy it manually.');
    } catch {
      setNotice('Could not check the invitation. Reconnect and try again.');
    } finally {
      setBusy(false);
    }
  }

  return (
    <details class="guest-check share-tool">
      <summary>After-event reminder</summary>
      {current.blocked && <p class="error">{current.blocked}</p>}
      {current.link && !tunnel.permanent_url && <p class="note">This temporary link changes when the tunnel restarts.</p>}
      {(!current.blocked || draft) && <>
        <textarea rows={5} aria-label="Reminder message" value={text} disabled={busy}
          onInput={(e) => {
            setDraft({ base: draft?.base ?? current.text, text: e.currentTarget.value });
            setNotice('');
          }} />
        <p class="muted">Send this yourself. Share any passwords separately.</p>
        {stale ? <p class="error" role="alert">The link or deadline changed. Reset the draft before copying.</p>
          : missing && <p class="error">Keep the current event link in the message.</p>}
        <div class="actions">
          <button class="btn primary" disabled={busy || !!current.blocked || stale || !!missing} onClick={copy}>
            {busy ? 'Checking…' : 'Copy reminder'}
          </button>
          {draft && <button class="btn" disabled={busy} onClick={() => { setDraft(undefined); setNotice(''); }}>Reset draft</button>}
          <span role="status">{notice}</span>
        </div>
      </>}
    </details>
  );
}

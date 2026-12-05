import type { DownloadMode, EventAdmin, EventPatch, EventStatus } from '@photofinder/shared';
import type { ComponentChildren } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { errorText, useApi } from '../api';
import { navigate } from '../router';
import { cleanPath } from '../screens/Events';
import { CoverPicker } from './CoverPicker';

const THRESHOLD_MIN = 0.25;
const THRESHOLD_MAX = 0.6;

/** Settings tab: details, who can get in, matching strictness, guest options, cover, password, delete. */
export function EventSettings({ event, onChange }: { event: EventAdmin; onChange: (ev: EventAdmin) => void }) {
  const api = useApi();
  const [saved, setSaved] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [threshold, setThreshold] = useState(event.match_threshold);
  const [dialog, setDialog] = useState<'password' | 'delete' | null>(null);
  const savedTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(savedTimer.current), []);
  useEffect(() => setThreshold(event.match_threshold), [event.match_threshold]);

  async function patch(p: EventPatch, what = 'Saved'): Promise<boolean> {
    setError(null);
    try {
      onChange(await api.patchEvent(event.id, p));
      clearTimeout(savedTimer.current);
      setSaved(what);
      savedTimer.current = setTimeout(() => setSaved(null), 2500);
      return true;
    } catch (e) {
      setError(errorText(e));
      return false;
    }
  }

  return (
    <div class="settings">
      <div class={`toast ${saved || error ? 'show' : ''} ${error ? 'error' : ''}`} role="status" data-testid="setting-saved">
        {error ?? saved ?? ''}
      </div>

      <Details event={event} patch={patch} />

      <section class="card">
        <h2>Who can get in</h2>
        <label class="field">
          <span>Event status</span>
          <select
            data-testid="setting-status"
            value={event.status}
            onChange={(e) => patch({ status: e.currentTarget.value as EventStatus })}
          >
            <option value="open">Open: guests with the password can get in</option>
            <option value="locked">Locked: no new guests, people already in can stay</option>
            <option value="closed">Closed: nobody can see the photos</option>
          </select>
        </label>
        <label class="check">
          <input
            type="checkbox"
            data-testid="setting-require-contact"
            checked={event.require_contact}
            onChange={(e) => patch({ require_contact: e.currentTarget.checked })}
          />
          <span>
            Ask guests for a phone number or email
            <small class="hint">Shown next to their name in the guest list and access log.</small>
          </span>
        </label>
      </section>

      <section class="card">
        <h2>Matching strictness</h2>
        <p class="muted small">
          If guests see photos of other people, move it right. If they miss photos they're in, move it left. Guests can also nudge
          it a little themselves.
        </p>
        <div class="slider">
          <input
            type="range"
            data-testid="setting-threshold"
            aria-label="Matching strictness"
            min={THRESHOLD_MIN}
            max={THRESHOLD_MAX}
            step={0.01}
            value={threshold}
            onInput={(e) => setThreshold(Number(e.currentTarget.value))}
            onChange={(e) => patch({ match_threshold: Math.round(Number(e.currentTarget.value) * 100) / 100 })}
          />
          <div class="slider-ends">
            <span>Looser (more photos)</span>
            <span class="mono faint">{threshold.toFixed(2)}</span>
            <span>Stricter (fewer wrong matches)</span>
          </div>
        </div>
      </section>

      <section class="card">
        <h2>What guests can do</h2>
        <label class="check">
          <input
            type="checkbox"
            data-testid="setting-allow-all"
            checked={event.allow_all_photos}
            onChange={(e) => patch({ allow_all_photos: e.currentTarget.checked })}
          />
          <span>
            Show the "All photos" tab
            <small class="hint">Lets guests browse every photo, not only the ones they're in.</small>
          </span>
        </label>
        <label class="field">
          <span>Downloads</span>
          <select
            data-testid="setting-download-mode"
            value={event.download_mode}
            onChange={(e) => patch({ download_mode: e.currentTarget.value as DownloadMode })}
          >
            <option value="originals">Original photos (full quality)</option>
            <option value="previews">Smaller copies (faster on a slow connection)</option>
            <option value="none">No downloads (view only)</option>
          </select>
        </label>
      </section>

      <section class="card">
        <h2>Cover photo</h2>
        <p class="muted small">Shown on the page guests see first.</p>
        <CoverPicker event={event} onPick={(id) => patch({ cover_photo_id: id }, id === null ? 'Cover removed' : 'Cover set')} />
      </section>

      <section class="card">
        <h2>Password and removal</h2>
        <div class="row space">
          <div>
            <strong>Guest password</strong>
            <p class="muted small">Changing it signs every guest out.</p>
          </div>
          <button class="btn" data-testid="event-password-change" onClick={() => setDialog('password')}>
            Change password
          </button>
        </div>
        <hr />
        <div class="row space">
          <div>
            <strong>Delete this event</strong>
            <p class="muted small">Your original photos stay where they are.</p>
          </div>
          <button class="btn danger" data-testid="event-delete" onClick={() => setDialog('delete')}>
            Delete event
          </button>
        </div>
      </section>

      {dialog === 'password' && (
        <PasswordDialog onClose={() => setDialog(null)} onSave={(pw) => patch({ password: pw }, 'Password changed')} />
      )}
      {dialog === 'delete' && <DeleteDialog event={event} onClose={() => setDialog(null)} />}
    </div>
  );
}

function Details({ event, patch }: { event: EventAdmin; patch: (p: EventPatch) => Promise<boolean> }) {
  const [name, setName] = useState(event.name);
  const [folder, setFolder] = useState(event.photo_dir);
  const [error, setError] = useState<string | null>(null);
  const dirty = name.trim() !== event.name || cleanPath(folder) !== event.photo_dir;

  async function save(e: Event) {
    e.preventDefault();
    setError(null);
    const p: EventPatch = {};
    if (!name.trim()) return setError('Give the event a name.');
    if (name.trim() !== event.name) p.name = name.trim();
    if (cleanPath(folder) !== event.photo_dir) p.photo_dir = cleanPath(folder);
    if (Object.keys(p).length) await patch(p);
  }

  return (
    <form class="card" onSubmit={save} noValidate>
      <h2>Event details</h2>
      <div class="two-col">
        <div class="field">
          <label>
            <span>Event name</span>
            <input data-testid="setting-name" value={name} onInput={(e) => setName(e.currentTarget.value)} />
          </label>
          <small class="hint">The link stays the same when you rename.</small>
        </div>
        <div class="field">
          <label>
            <span>Photo folder on this computer</span>
            <input
              data-testid="setting-folder"
              class="mono"
              spellcheck={false}
              value={folder}
              onInput={(e) => setFolder(e.currentTarget.value)}
            />
          </label>
          <small class="hint">After changing the folder, run Rescan folder on the Indexing tab.</small>
        </div>
      </div>
      {error && <p class="error">{error}</p>}
      <button class="btn primary" type="submit" data-testid="setting-details-save" disabled={!dirty}>
        Save details
      </button>
    </form>
  );
}

function Dialog(props: { title: string; children: ComponentChildren; onClose: () => void }) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && props.onClose();
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [props.onClose]);
  return (
    <div class="overlay" onClick={(e) => e.target === e.currentTarget && props.onClose()}>
      <div class="card dialog" role="dialog" aria-modal="true" aria-label={props.title}>
        <h2>{props.title}</h2>
        {props.children}
      </div>
    </div>
  );
}

function PasswordDialog({ onClose, onSave }: { onClose: () => void; onSave: (pw: string) => Promise<boolean> }) {
  const [pw, setPw] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  async function submit(e: Event) {
    e.preventDefault();
    if (!pw) return setError('Type the new password.');
    setBusy(true);
    if (await onSave(pw)) onClose();
    else setBusy(false);
  }
  return (
    <Dialog title="Change the guest password" onClose={onClose}>
      <form onSubmit={submit} noValidate>
        <p>Everyone will need the new password.</p>
        <p class="muted small">Guests who are signed in now will be asked for it again.</p>
        <label class="field">
          <span>New guest password</span>
          <input data-testid="event-password-new" autoFocus value={pw} onInput={(e) => setPw(e.currentTarget.value)} />
        </label>
        {error && <p class="error">{error}</p>}
        <div class="dialog-actions">
          <button type="button" class="btn ghost" data-testid="dialog-cancel" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" class="btn primary" data-testid="dialog-confirm" disabled={busy}>
            Change password
          </button>
        </div>
      </form>
    </Dialog>
  );
}

function DeleteDialog({ event, onClose }: { event: EventAdmin; onClose: () => void }) {
  const api = useApi();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  async function confirm() {
    setBusy(true);
    setError(null);
    try {
      await api.deleteEvent(event.id);
      navigate({ name: 'events' });
    } catch (e) {
      setError(errorText(e));
      setBusy(false);
    }
  }
  return (
    <Dialog title={`Delete "${event.name}"?`} onClose={onClose}>
      <p>This removes the index and guest history. Your original photos are not touched.</p>
      {error && <p class="error">{error}</p>}
      <div class="dialog-actions">
        <button type="button" class="btn ghost" data-testid="dialog-cancel" onClick={onClose}>
          Cancel
        </button>
        <button type="button" class="btn danger" data-testid="dialog-confirm" disabled={busy} onClick={confirm}>
          Delete event
        </button>
      </div>
    </Dialog>
  );
}

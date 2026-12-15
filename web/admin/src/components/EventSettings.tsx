import { APP_NAME, type DownloadMode, type EventAdmin, type EventPatch, type EventStatus } from '@photofinder/shared';
import { useEffect, useRef, useState } from 'preact/hooks';
import { errorText, useApi } from '../api';
import { navigate } from '../router';
import { BrowseFolder, cleanPath } from './FolderInput';
import { DrivePicker } from './DrivePicker';
import { Appearance } from './Appearance';
import { CoverPicker } from './CoverPicker';
import { HighlightsPicker } from './HighlightsPicker';
import { Dialog } from '@photofinder/shared/navigation';
import { SettingsNav } from './SettingsNav';
import { FeatureSettings } from './FeatureSettings';
import './EventSettings.css';

const THRESHOLD_MIN = 0.25;
const THRESHOLD_MAX = 0.6;
/** How long a success note stays beside its control. Errors stay until the next change. */
const SAVED_MS = 5000;

/** The outcome of the last save, shown beside the control it belongs to. */
export type SaveFeedback = { key: string; ok: boolean; text: string };

/**
 * Remembers the last save outcome for one settings screen. `show` puts a note beside the
 * control named by `key` (see `SaveNote`).
 */
export function useSaveFeedback() {
  const [fb, setFb] = useState<SaveFeedback | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  function show(next: SaveFeedback | null) {
    clearTimeout(timer.current);
    setFb(next);
    if (next?.ok) timer.current = setTimeout(() => setFb(null), SAVED_MS);
  }
  return { fb, show };
}

/**
 * The note beside one control. Only the control that last changed shows one. The live region
 * is always on the page, so screen readers announce the note when it appears.
 */
export function SaveNote({ fb, k }: { fb: SaveFeedback | null; k: string }) {
  const mine = fb && fb.key === k ? fb : null;
  return (
    <span class="save-slot" role="status">
      {mine && (
        <small class={mine.ok ? 'save-note ok' : 'save-note fail'} data-testid="setting-saved">
          {mine.text}
        </small>
      )}
    </span>
  );
}

/** Saves a patch and shows the outcome beside the control `key`; true when it was saved. */
export type Patch = (p: EventPatch, key: string, ok: string) => Promise<boolean>;

/**
 * Event settings tab: details, guest access, matching, cover, then access, photo analysis and
 * guest uploads (`FeatureSettings`), then password and delete.
 */
export function EventSettings({ event, onChange }: { event: EventAdmin; onChange: (ev: EventAdmin) => void }) {
  const api = useApi();
  const { fb, show } = useSaveFeedback();
  const [pendingTheme, setPendingTheme] = useState<EventAdmin['theme'] | null>(null);
  const [threshold, setThreshold] = useState(event.match_threshold);
  const [dialog, setDialog] = useState<'password' | 'clear' | 'delete' | null>(null);
  useEffect(() => setThreshold(event.match_threshold), [event.match_threshold]);

  const patch: Patch = async (p, key, ok) => {
    show(null);
    try {
      onChange(await api.patchEvent(event.id, p));
      show({ key, ok: true, text: ok });
      return true;
    } catch (e) {
      show({ key, ok: false, text: `Not saved. ${errorText(e)}` });
      return false;
    }
  };

  /**
   * Saves a select or checkbox; on failure puts the control back to the saved value. The event
   * shows the new value while it saves, so a re-render meanwhile (the note clearing, say) can't
   * flip the control back.
   */
  async function saveOrRestore(p: EventPatch, key: string, ok: string, restore: () => void) {
    onChange({ ...event, ...p, features: { ...event.features, ...p.features } });
    if (!(await patch(p, key, ok))) {
      onChange(event);
      restore();
    }
  }

  return (
    <div class="settings settings-layout">

      <SettingsNav sections={[
        ['event-gallery', 'Gallery', 'Highlights, cover and theme'],
        ['event-guests', 'Guest access', 'Downloads, deadlines and uploads'],
        ['event-processing', 'Photos and people', 'Matching, analysis and grouping'],
        ['event-details', 'Event details', 'Name, folder, password and removal'],
      ]} />
      <div class="settings-content">
        <div class="settings-group" id="event-gallery" tabIndex={-1}>
          <HighlightsPicker key={event.id} event={event} onPublish={(highlights) => onChange({ ...event, highlights })} />

          <section class="card" aria-labelledby="cover-heading">
            <h2 id="cover-heading">Cover photo</h2>
            <p class="muted small">Shown at the top of the page guests see first.</p>
            <CoverPicker event={event} onPick={(id) => patch({ cover_photo_id: id }, 'cover', id === null ? 'Cover removed.' : 'Cover set.')} />
            <SaveNote fb={fb} k="cover" />
          </section>

          <Appearance scope="event" value={pendingTheme ?? event.theme} disabled={pendingTheme !== null} onChange={async (theme) => {
            setPendingTheme(theme);
            await patch({ theme }, 'theme', 'Event theme saved.');
            setPendingTheme(null);
          }}>
            <SaveNote fb={fb} k="theme" />
          </Appearance>
        </div>
        <div class="settings-group" id="event-guests" tabIndex={-1}>
          <section class="card" aria-labelledby="guest-access-heading">
            <h2 id="guest-access-heading">Guest access</h2>
            <p class="muted small">Changes here apply as soon as they are saved.</p>
            <div class="field">
              <label>
                <span>Event status</span>
                <select
                  data-testid="setting-status"
                  value={event.status}
                  onChange={(e) => {
                    const el = e.currentTarget;
                    void saveOrRestore({ status: el.value as EventStatus }, 'status', 'Event status saved.', () => (el.value = event.status));
                  }}
                >
                  <option value="open">Open: {event.passwordless ? 'anyone with the link can enter' : 'guests with the password can get in'}</option>
                  <option value="locked">Locked: no new guests, people already in can stay</option>
                  <option value="closed">Closed: nobody can see the photos</option>
                </select>
              </label>
              <SaveNote fb={fb} k="status" />
            </div>
            <div class="field">
              <label class="check">
                <input
                  type="checkbox"
                  data-testid="setting-require-contact"
                  checked={event.require_contact}
                  onChange={(e) => {
                    const el = e.currentTarget;
                    void saveOrRestore({ require_contact: el.checked }, 'contact', 'Contact setting saved.', () => (el.checked = event.require_contact));
                  }}
                />
                <span>
                  Require a phone number or email to enter
                  <small class="hint">Shown next to their name in the guest list and access log.</small>
                </span>
              </label>
              <SaveNote fb={fb} k="contact" />
            </div>
            <div class="field">
              <label class="check">
                <input
                  type="checkbox"
                  data-testid="setting-allow-all"
                  checked={event.allow_all_photos}
                  onChange={(e) => {
                    const el = e.currentTarget;
                    void saveOrRestore({ allow_all_photos: el.checked }, 'browse', 'Browsing setting saved.', () => (el.checked = event.allow_all_photos));
                  }}
                />
                <span>
                  Show the "All photos" tab
                  <small class="hint">Turning this off keeps published Highlights available. Hide individual photos in Photos.</small>
                </span>
              </label>
              <SaveNote fb={fb} k="browse" />
            </div>
            <div class="field">
              <label>
                <span>Downloads</span>
                <select
                  data-testid="setting-download-mode"
                  value={event.download_mode}
                  onChange={(e) => {
                    const el = e.currentTarget;
                    void saveOrRestore({ download_mode: el.value as DownloadMode }, 'download', 'Download setting saved.', () => (el.value = event.download_mode));
                  }}
                >
                  <option value="originals">Full-size photos</option>
                  <option value="previews">Smaller copies (faster on a slow connection)</option>
                  <option value="none">No downloads (view only)</option>
                </select>
              </label>
              <small class="hint">
                {APP_NAME} makes JPEG copies of supported iPhone HEIC photos for guests. Your original files stay in the photo folder.
              </small>
              <SaveNote fb={fb} k="download" />
            </div>
          </section>

          <FeatureSettings group="guest" event={event} patch={patch} fb={fb} />
        </div>
        <div class="settings-group" id="event-processing" tabIndex={-1}>
          <section class="card" aria-labelledby="matching-heading">
            <h2 id="matching-heading">Matching strictness</h2>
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
                onChange={async (e) => {
                  const ok = await patch(
                    { match_threshold: Math.round(Number(e.currentTarget.value) * 100) / 100 },
                    'threshold',
                    'Matching setting saved.',
                  );
                  if (!ok) setThreshold(event.match_threshold);
                }}
              />
              <div class="slider-ends">
                <span>More possible matches</span>
                <span>Fewer, closer matches</span>
              </div>
              <small class="hint threshold-value">
                Current value: <span class="mono">{threshold.toFixed(2)}</span>
              </small>
            </div>
            <SaveNote fb={fb} k="threshold" />
          </section>

          <FeatureSettings group="processing" event={event} patch={patch} fb={fb} />
        </div>
        <div class="settings-group" id="event-details" tabIndex={-1}>
          <Details event={event} patch={patch} fb={fb} />

          <section class="card" aria-labelledby="removal-heading">
            <h2 id="removal-heading">Password and removal</h2>
            <div class="row space">
              <div>
                <strong>Guest password</strong>
                <p class="muted small">{event.passwordless ? 'Off. Anyone with the link can enter without a password.' : 'Changing it signs every guest out.'}</p>
                <SaveNote fb={fb} k="password" />
              </div>
              <button class="btn" data-testid="event-password-change" onClick={() => setDialog('password')}>
                {event.passwordless ? 'Set password' : 'Change password'}
              </button>
              {!event.passwordless && (
                <button class="btn danger" onClick={() => setDialog('clear')}>Clear password</button>
              )}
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
        </div>
      </div>

      {dialog === 'clear' && (
        <Dialog title="Clear the guest password?" onClose={() => setDialog(null)}>
          <p>Anyone with the existing link will be able to enter without a password. Current guests will be signed out.</p>
          <div class="dialog-actions">
            <button class="btn ghost" onClick={() => setDialog(null)}>Cancel</button>
            <button class="btn danger" onClick={() => {
              setDialog(null);
              void patch({ clear_password: true }, 'password', 'Guest password cleared.');
            }}>Clear guest password</button>
          </div>
        </Dialog>
      )}
      {dialog === 'password' && (
        <PasswordDialog onClose={() => setDialog(null)} onSave={(pw) => patch({ password: pw }, 'password', 'Guest password changed.')} />
      )}
      {dialog === 'delete' && <DeleteDialog event={event} onClose={() => setDialog(null)} />}
    </div>
  );
}

function Details({ event, patch, fb }: { event: EventAdmin; patch: Patch; fb: SaveFeedback | null }) {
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
    if (Object.keys(p).length) await patch(p, 'details', 'Details saved.');
  }

  return (
    <form class="card" onSubmit={save} noValidate aria-labelledby="details-heading">
      <h2 id="details-heading">Event details</h2>
      <div class="two-col">
        <div class="field">
          <label>
            <span>Event name</span>
            <input id="event-name" data-testid="setting-name" value={name} onInput={(e) => setName(e.currentTarget.value)} />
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
          <BrowseFolder value={folder} onPick={setFolder} />
          <DrivePicker value={folder} onPick={setFolder} />
          <small class="hint">After changing the folder, run Rescan folder on the Indexing tab.</small>
        </div>
      </div>
      {error && <p class="error">{error}</p>}
      <div class="row save-row">
        <button class="btn primary" type="submit" data-testid="setting-details-save" disabled={!dirty}>
          Save details
        </button>
        {dirty && <small class="muted">Unsaved changes</small>}
        <SaveNote fb={fb} k="details" />
      </div>
    </form>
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
    else {
      setError("The password wasn't changed. Try again.");
      setBusy(false);
    }
  }
  return (
    <Dialog title="Change the guest password" onClose={onClose}>
      <form onSubmit={submit} noValidate>
        <p>Everyone will need the new password.</p>
        <p class="muted small">Guests who are signed in now will be asked for it again.</p>
        <label class="field">
          <span>New guest password</span>
          <input data-testid="event-password-new" data-autofocus value={pw} onInput={(e) => setPw(e.currentTarget.value)} />
        </label>
        {error && (
          <p class="error" role="alert">
            {error}
          </p>
        )}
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
      {error && (
        <p class="error" role="alert">
          {error}
        </p>
      )}
      <div class="dialog-actions">
        <button type="button" class="btn ghost" data-testid="dialog-cancel" data-autofocus onClick={onClose}>
          Cancel
        </button>
        <button type="button" class="btn danger" data-testid="dialog-confirm" disabled={busy} onClick={confirm}>
          Delete event
        </button>
      </div>
    </Dialog>
  );
}

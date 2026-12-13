import type { EventAdmin } from '@photofinder/shared';
import { useState } from 'preact/hooks';
import { errorText, useApi, usePoll } from '../api';
import { closesIn, plural } from '../lib/format';
import { hrefFor } from '../router';

export const STATUS_LABEL: Record<EventAdmin['status'], string> = { open: 'Open', locked: 'Locked', closed: 'Closed' };

/** `#/events`: the list of events and the create form. */
export function Events() {
  const api = useApi();
  const list = usePoll(() => api.events(), () => null, [api]);

  return (
    <div class="events-layout">
      <header class="events-intro">
        <div>
          <h1>Events</h1>
          <p class="muted">One event per celebration. Each has its own photo folder, guest password and link.</p>
        </div>
      </header>
      <section aria-label="Event list">
        {list.error && !list.data ? (
          <p class="error" role="alert">
            {errorText(list.error)}
          </p>
        ) : !list.data ? (
          <p class="muted">Loading…</p>
        ) : list.data.length === 0 ? (
          <div class="card empty">
            <h2>No events yet</h2>
            <p class="muted">Use the form to create your first event. Your photos stay where they are.</p>
          </div>
        ) : (
          <div class="event-grid">
            {list.data.map((ev) => (
              <EventCard key={ev.id} ev={ev} />
            ))}
          </div>
        )}
      </section>
      <aside>
        <CreateEvent onCreated={(ev) => list.set([...(list.data ?? []), ev])} />
      </aside>
    </div>
  );
}

function EventCard({ ev }: { ev: EventAdmin }) {
  const api = useApi();
  // A Closed event is closed whatever its link time says; one badge is enough.
  const closes = ev.status === 'closed' ? null : closesIn(ev.features.expires_at, Date.now() / 1000);
  return (
    <a class="card event-card" href={hrefFor({ name: 'event', id: ev.id })} data-testid="event-card" data-event-id={ev.id}>
      <div class="event-cover">
        {ev.cover_photo_id !== null ? (
          <img src={api.eventPhotoThumbUrl(ev.id, ev.cover_photo_id)} alt="" loading="lazy" />
        ) : (
          <span class="event-initial" aria-hidden="true">
            {ev.name.trim().charAt(0).toUpperCase() || '?'}
          </span>
        )}
      </div>
      <div class="event-body">
        <div class="event-title">
          <h2>{ev.name}</h2>
          {ev.status !== 'open' && <span class={`badge ${ev.status}`}>{STATUS_LABEL[ev.status]}</span>}
          {closes && (
            <span class={closes === 'Closed' ? 'badge closed' : 'badge'} data-testid="event-closes">
              {closes}
            </span>
          )}
        </div>
        <p class="muted small">
          {ev.photo_count === 0
            ? 'Not indexed yet'
            : `${plural(ev.photo_count, 'photo')} · ${plural(ev.face_count, 'face')} · ${plural(ev.guest_count, 'guest')}`}
        </p>
        <p class="mono small faint">/e/{ev.slug}/</p>
      </div>
    </a>
  );
}

export function BrowseFolder({ onPick }: { onPick: (path: string) => void }) {
  const { pickFolder } = useApi();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  if (!pickFolder) return null;

  async function browse() {
    if (!pickFolder || busy) return;
    setBusy(true);
    setError(null);
    try {
      const path = await pickFolder();
      if (path) onPick(path);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div>
      <button class="btn" type="button" disabled={busy} onClick={browse}>
        {busy ? 'Choosing folder…' : 'Browse folders…'}
      </button>
      {error && <p class="error" role="alert">{error}</p>}
    </div>
  );
}

function CreateEvent({ onCreated }: { onCreated: (ev: EventAdmin) => void }) {
  const api = useApi();
  const [name, setName] = useState('');
  const [folder, setFolder] = useState('');
  const [password, setPassword] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(e: Event) {
    e.preventDefault();
    if (busy) return;
    setError(null);
    setDone(null);
    if (!name.trim()) return setError('Give the event a name.');
    const dir = cleanPath(folder);
    if (!dir) return setError('Paste the path of the folder that holds the photos.');
    if (!password) return setError('Choose a password for guests.');
    setBusy(true);
    try {
      const ev = await api.createEvent({ name: name.trim(), photo_dir: dir, password });
      onCreated(ev);
      setName('');
      setFolder('');
      setPassword('');
      setDone(`"${ev.name}" is ready. Open it to start indexing.`);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <form class="card" onSubmit={submit} noValidate>
      <h2>Create an event</h2>
      <label class="field">
        <span>Event name</span>
        <input
          data-testid="event-create-name"
          placeholder="Asha & Rohan's Engagement"
          value={name}
          onInput={(e) => setName(e.currentTarget.value)}
        />
      </label>
      <div class="field">
        <label>
          <span>Photo folder on this computer</span>
          <input
            data-testid="event-create-folder"
            class="mono"
            placeholder="C:\Users\you\Pictures\Engagement"
            spellcheck={false}
            value={folder}
            onInput={(e) => setFolder(e.currentTarget.value)}
          />
        </label>
        <BrowseFolder onPick={setFolder} />
        <small class="hint">You can paste a path from File Explorer using "Copy as path". Your photos are never moved or changed.</small>
      </div>
      <div class="field">
        <label>
          <span>Guest password</span>
          <input data-testid="event-create-password" value={password} onInput={(e) => setPassword(e.currentTarget.value)} />
        </label>
        <small class="hint">Guests type this to see the photos.</small>
      </div>
      {error && (
        <p class="error" role="alert" data-testid="event-create-error">
          {error}
        </p>
      )}
      {done && (
        <p class="success" role="status">
          {done}
        </p>
      )}
      <button class="btn primary wide" type="submit" data-testid="event-create-submit" disabled={busy}>
        {busy ? 'Creating…' : 'Create event'}
      </button>
    </form>
  );
}

/** Trims a pasted path and drops the quotes that Explorer's "Copy as path" adds. */
export function cleanPath(raw: string): string {
  return raw.trim().replace(/^"(.*)"$/, '$1').trim();
}

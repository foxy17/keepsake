import type { EventPublic, GuestPage } from '@photofinder/shared';
import { useCallback, useEffect, useRef, useState } from 'preact/hooks';
import { ApiError, errorMessage, type GuestApi } from './api';
import { Gallery, type PhotosRev } from './screens/Gallery';
import { Landing } from './screens/Landing';
import { Selfie } from './screens/Selfie';

export const HEARTBEAT_MS = 15_000;

const UNKNOWN_LINK = "This link doesn't match an event.";
const CLOSED = 'This event is closed.';
const SIGNED_OUT = 'Your session ended (the password may have changed). Please sign in again.';

type View =
  | { kind: 'loading' }
  | { kind: 'message'; text: string; retry?: boolean }
  | { kind: 'landing' }
  | { kind: 'selfie' }
  | { kind: 'gallery' };

/** Handles errors every session route can return. Returns true when the error was dealt with. */
export type SessionErrorHandler = (e: unknown) => boolean;

export function App({ api }: { api: GuestApi | null }) {
  const [event, setEvent] = useState<EventPublic | null>(null);
  const [view, setView] = useState<View>({ kind: 'loading' });
  const [hasSelfie, setHasSelfie] = useState(false);
  const [guestName, setGuestName] = useState('');
  // Set when a session ends mid-visit (revoked, or the event password changed).
  const [signedOut, setSignedOut] = useState(false);
  const page = useRef<GuestPage>('landing');
  // The event's exclusion revision from the last heartbeat; a change means the owner changed what is shared.
  // A new object every beat, so the gallery can retry a refresh that failed even when the revision repeats.
  const [photosRev, setPhotosRev] = useState<PhotosRev | null>(null);

  const load = useCallback(async () => {
    if (!api) {
      setView({ kind: 'message', text: UNKNOWN_LINK });
      return;
    }
    setView({ kind: 'loading' });
    try {
      const ev = await api.event();
      setEvent(ev);
      document.title = ev.name;
      setGuestName(ev.session?.name ?? '');
      setHasSelfie(ev.session?.has_selfie ?? false);
      if (ev.status === 'closed') setView({ kind: 'message', text: CLOSED });
      else if (ev.session) setView({ kind: ev.session.has_selfie ? 'gallery' : 'selfie' });
      else setView({ kind: 'landing' });
    } catch (e) {
      if (e instanceof ApiError && e.status === 404) setView({ kind: 'message', text: UNKNOWN_LINK });
      else setView({ kind: 'message', text: errorMessage(e), retry: true });
    }
  }, [api]);

  useEffect(() => {
    void load();
  }, [load]);

  const onSessionError: SessionErrorHandler = useCallback((e) => {
    if (!(e instanceof ApiError)) return false;
    if (e.status === 401) {
      setSignedOut(true);
      setView({ kind: 'landing' });
      return true;
    }
    if (e.code === 'event_closed') {
      setView({ kind: 'message', text: CLOSED });
      return true;
    }
    if (e.code === 'no_selfie') {
      setHasSelfie(false);
      setView({ kind: 'selfie' });
      return true;
    }
    return false;
  }, []);

  const inSession = view.kind === 'selfie' || view.kind === 'gallery';
  useEffect(() => {
    if (!api || !inSession) return;
    // Gallery always mounts on "Your photos"; it reports tab and viewer changes itself.
    page.current = view.kind === 'selfie' ? 'selfie' : 'mine';
    const beat = () => {
      api
        .heartbeat(page.current)
        .then((rev) => {
          if (rev !== null) setPhotosRev({ rev });
        })
        .catch(onSessionError);
    };
    beat();
    const timer = setInterval(beat, HEARTBEAT_MS);
    return () => clearInterval(timer);
  }, [api, inSession, view.kind, onSessionError]);

  const onPage = useCallback((p: GuestPage) => {
    page.current = p;
  }, []);

  if (view.kind === 'loading' || (!event && view.kind !== 'message')) {
    return (
      <main class="center-screen" aria-busy="true">
        <span class="spinner" aria-label="Loading" />
      </main>
    );
  }

  if (view.kind === 'message') {
    return (
      <main class="center-screen">
        <div class="notice">
          {event && <p class="notice-event">{event.name}</p>}
          <p class="notice-text">{view.text}</p>
          {view.retry && (
            <button type="button" class="btn btn-primary" onClick={() => void load()}>
              Try again
            </button>
          )}
        </div>
      </main>
    );
  }

  // Both are set once `event` is known; narrowed here for the screens below.
  const ev = event!;
  const guestApi = api!;

  if (view.kind === 'landing') {
    return (
      <Landing
        api={guestApi}
        event={ev}
        initialName={guestName}
        notice={signedOut ? SIGNED_OUT : null}
        onEntered={(s) => {
          setSignedOut(false);
          setSignedOut(false);
          setGuestName(s.name);
          setHasSelfie(s.has_selfie);
          setView({ kind: s.has_selfie ? 'gallery' : 'selfie' });
        }}
      />
    );
  }

  if (view.kind === 'selfie') {
    return (
      <Selfie
        api={guestApi}
        onSessionError={onSessionError}
        onBack={hasSelfie ? () => setView({ kind: 'gallery' }) : undefined}
        onDone={() => {
          setHasSelfie(true);
          setView({ kind: 'gallery' });
        }}
      />
    );
  }

  return (
    <Gallery
      api={guestApi}
      event={ev}
      onSessionError={onSessionError}
      onRetake={() => setView({ kind: 'selfie' })}
      onPage={onPage}
      photosRev={photosRev}
    />
  );
}

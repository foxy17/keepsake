import type { EventPublic, GuestPage, GuestSessionInfo, Scope } from '@photofinder/shared';
import { useCallback, useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { ApiError, errorMessage, LINK_GONE, type GuestApi } from './api';
import { closedText } from './lib/closed';
import { clearThumbCache, openThumbCache } from './lib/thumbCache';
import { createThumbStore, type ThumbStore } from './lib/thumbStore';
import { Gallery, type PhotosRev } from './screens/Gallery';
import { Landing } from './screens/Landing';
import { Selfie } from './screens/Selfie';

export const HEARTBEAT_MS = 15_000;
/** How often a closed or expired album checks whether the host opened it again. */
export const CLOSED_POLL_MS = 30_000;

const UNKNOWN_LINK = "This link doesn't match an event.";
const CLOSED = 'This event is closed.';
// Why a session ended mid-visit. The server only says why to a verified session of this event;
// anything else (an unknown session, another event's cookie) gets the plain sign-in prompt.
export const HOST_SIGNED_OUT = 'The host signed you out. Contact the host if you need access again.';
export const PASSWORD_CHANGED = 'The event password changed. Ask the host for the new password.';
export const SIGN_IN_AGAIN = 'Please sign in again.';

function signedOutNotice(e: ApiError): string {
  if (e.code === 'signed_out') return HOST_SIGNED_OUT;
  if (e.code === 'password_changed') return PASSWORD_CHANGED;
  return SIGN_IN_AGAIN;
}

type View =
  | { kind: 'loading' }
  // `closed`: the album is closed or its link expired; the page checks back in case the host reopens it.
  | { kind: 'message'; text: string; retry?: boolean; closed?: boolean }
  | { kind: 'landing' }
  // `member`: the photo is of a family member, not the guest.
  | { kind: 'selfie'; member?: boolean }
  | { kind: 'gallery' };

/**
 * The token of the person or family link the page was opened with (`/e/{slug}/?k=token`), or
 * undefined. Read once: the page keeps it for its whole life, whatever the address says later.
 */
export function readLinkToken(): string | undefined {
  try {
    return new URLSearchParams(window.location.search).get('k') || undefined;
  } catch {
    return undefined;
  }
}

/** A session can see a gallery without a selfie when it came in through a link. */
const galleryFirst = (s: GuestSessionInfo) => s.has_selfie || !!s.link_label;

/** Handles errors every session route can return. Returns true when the error was dealt with. */
export type SessionErrorHandler = (e: unknown) => boolean;

export function App({ api }: { api: GuestApi | null }) {
  const [event, setEvent] = useState<EventPublic | null>(null);
  const [view, setView] = useState<View>({ kind: 'loading' });
  const [hasSelfie, setHasSelfie] = useState(false);
  const [guestName, setGuestName] = useState('');
  const [linkToken] = useState(readLinkToken);
  // The only person name a guest ever sees: the title of the link they came in through.
  const [linkLabel, setLinkLabel] = useState<string | null>(null);
  // Family members the guest added (the server leaves the count out when it is 0).
  const [familyCount, setFamilyCount] = useState(0);
  // The list the next gallery opens on: a family view after adding a member, own photos after a selfie.
  const [startScope, setStartScope] = useState<Scope | undefined>(undefined);
  // Set when a session ends mid-visit: why, for the sign-in form.
  const [signedOut, setSignedOut] = useState<string | null>(null);
  const page = useRef<GuestPage>('landing');
  // The event's exclusion revision from the last heartbeat; a change means the owner changed what is shared.
  // A new object every beat, so the gallery can retry a refresh that failed even when the revision repeats.
  const [photosRev, setPhotosRev] = useState<PhotosRev | null>(null);

  // Thumbnails, loaded in batches and kept on the phone, when the API has a batch route. A store
  // is not used again after it is cleared (its cache was deleted with the rest): bumping
  // `thumbsGen` builds a fresh one, which opens its cache only once the clearing has finished.
  const [thumbsGen, setThumbsGen] = useState(0);
  const thumbsWiped = useRef<Promise<void>>(Promise.resolve());
  // The store reports fatal batch errors to the session handler, which clears the store: both through refs.
  const sessionError = useRef<SessionErrorHandler>(() => false);
  const slug = event?.slug;
  const derivativeRev = event?.derivative_rev ?? 0;
  const store = useMemo<ThumbStore | null>(() => {
    if (!api?.thumbs || slug === undefined) return null;
    const wiped = thumbsWiped.current;
    return createThumbStore({
      fetchBatch: api.thumbs,
      cache: wiped.then(() => openThumbCache(slug, derivativeRev)),
      key: api.thumbUrl,
      onFatal: (e) => {
        sessionError.current(e);
      },
    });
  }, [api, slug, derivativeRev, thumbsGen]);
  const storeRef = useRef(store);
  storeRef.current = store;
  useEffect(() => () => store?.dispose(), [store]);

  /** Forgets every stored thumbnail: on this phone, the next guest must not see the last one's. */
  const clearThumbs = useCallback(() => {
    const current = storeRef.current;
    current?.clear();
    thumbsWiped.current = clearThumbCache();
    if (current) setThumbsGen((n) => n + 1);
  }, []);

  /** Shows the screen an event answer calls for. */
  const showEvent = useCallback((ev: EventPublic) => {
    document.documentElement.dataset.theme = ev.theme;
    setEvent(ev);
    document.title = ev.name;
    setGuestName(ev.session?.name ?? '');
    setHasSelfie(ev.session?.has_selfie ?? false);
    setLinkLabel(ev.session?.link_label ?? null);
    setFamilyCount(ev.session?.family_count ?? 0);
    setStartScope(undefined);
    // Closed is checked first; an expired link (Open or Locked) then shows the date it closed.
    if (ev.status === 'closed') setView({ kind: 'message', text: CLOSED, closed: true });
    else if (ev.expired) setView({ kind: 'message', text: closedText(ev.expires_at), closed: true });
    // The person or family link in the address was revoked, or sharing by link was turned off.
    else if (ev.link_ok === false) setView({ kind: 'message', text: LINK_GONE });
    else if (ev.session) setView({ kind: galleryFirst(ev.session) ? 'gallery' : 'selfie' });
    else setView({ kind: 'landing' });
  }, []);

  const load = useCallback(async () => {
    if (!api) {
      setView({ kind: 'message', text: UNKNOWN_LINK });
      return;
    }
    setView({ kind: 'loading' });
    try {
      showEvent(await api.event(linkToken));
    } catch (e) {
      if (e instanceof ApiError && e.status === 404) setView({ kind: 'message', text: UNKNOWN_LINK });
      else setView({ kind: 'message', text: errorMessage(e), retry: true });
    }
  }, [api, linkToken, showEvent]);

  useEffect(() => {
    void load();
  }, [load]);

  // While the album is closed, read the event again now and then: when the host extends or
  // clears the expiry, or opens the event again, the guest gets back in without reloading.
  const closedView = view.kind === 'message' && view.closed === true;
  useEffect(() => {
    if (!api || !closedView) return;
    let stopped = false;
    const timer = setInterval(() => {
      api
        .event(linkToken)
        .then((ev) => {
          if (!stopped) showEvent(ev);
        })
        // A failed check changes nothing; the next one tries again.
        .catch(() => {});
    }, CLOSED_POLL_MS);
    return () => {
      stopped = true;
      clearInterval(timer);
    };
  }, [api, linkToken, closedView, showEvent]);

  const onSessionError: SessionErrorHandler = useCallback((e) => {
    if (!(e instanceof ApiError)) return false;
    if (e.status === 401) {
      clearThumbs();
      setSignedOut(signedOutNotice(e));
      setView({ kind: 'landing' });
      return true;
    }
    if (e.code === 'event_closed') {
      clearThumbs();
      setView({ kind: 'message', text: CLOSED, closed: true });
      return true;
    }
    if (e.code === 'event_expired') {
      // Read the event again, so the page shows the date the link stopped working.
      clearThumbs();
      void load();
      return true;
    }
    if (e.code === 'link_gone') {
      clearThumbs();
      setView({ kind: 'message', text: LINK_GONE });
      return true;
    }
    if (e.code === 'no_selfie') {
      setHasSelfie(false);
      setView({ kind: 'selfie' });
      return true;
    }
    return false;
  }, [clearThumbs, load]);
  sessionError.current = onSessionError;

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
        notice={signedOut}
        link={linkToken}
        onExpired={() => void load()}
        onLinkGone={() => setView({ kind: 'message', text: LINK_GONE })}
        onEntered={(s) => {
          clearThumbs();
          setSignedOut(null);
          setGuestName(s.name);
          setHasSelfie(s.has_selfie);
          setLinkLabel(s.link_label ?? null);
          setFamilyCount(s.family_count ?? 0);
          setStartScope(undefined);
          // A link visitor lands on the link's photos; anyone else takes a selfie first.
          setView({ kind: galleryFirst(s) ? 'gallery' : 'selfie' });
        }}
      />
    );
  }

  if (view.kind === 'selfie') {
    const member = view.member === true;
    return (
      <Selfie
        // A new screen for each kind of photo, so nothing carries over between them.
        key={member ? 'member' : 'me'}
        api={guestApi}
        eventName={ev.name}
        member={member}
        onSessionError={onSessionError}
        onBack={
          hasSelfie || linkLabel
            ? () => {
                setStartScope(undefined);
                setView({ kind: 'gallery' });
              }
            : undefined
        }
        onDone={() => {
          if (member) {
            // One more member; the server's count settles it (it may have refused one meanwhile).
            setFamilyCount((n) => n + 1);
            guestApi.family().then(
              (info) => setFamilyCount(info.count),
              (e) => void onSessionError(e),
            );
            setStartScope('family');
          } else {
            setHasSelfie(true);
            setStartScope('mine');
          }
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
      store={store}
      linkLabel={linkLabel}
      hasSelfie={hasSelfie}
      familyCount={familyCount}
      onAddMember={() => setView({ kind: 'selfie', member: true })}
      onFamilyCount={setFamilyCount}
      initialScope={startScope}
    />
  );
}

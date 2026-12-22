import type { EventPublic, GuestPage, GuestSessionInfo, Scope } from '@photofinder/shared';
import { useCallback, useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { ApiError, errorMessage, LINK_GONE, type GuestApi } from './api';
import { closedText } from './lib/closed';
import { clearThumbCache, openThumbCache } from './lib/thumbCache';
import { createThumbStore, type ThumbStore } from './lib/thumbStore';
import { Gallery, type PhotosRev } from './screens/Gallery';
import { Landing, LINK_REQUIRED } from './screens/Landing';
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
  // `continueLink`: a dead person link; the guest may go on to the album and enter as anyone does.
  | { kind: 'message'; text: string; retry?: boolean; closed?: boolean; continueLink?: boolean }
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

/**
 * Takes `k` out of the address, keeping the rest (a `#pw=` too), so a reload does not bring back a
 * link that is dead or already used. Only called once that is known, never when the token is read.
 */
export function stripLinkToken() {
  try {
    const url = new URL(window.location.href);
    if (!url.searchParams.has('k')) return;
    url.searchParams.delete('k');
    window.history.replaceState(window.history.state, '', `${url.pathname}${url.search}${url.hash}`);
  } catch {
    // No history API: the address keeps the token, and the page still forgets it.
  }
}

function sessionView(event: EventPublic, session: GuestSessionInfo): View {
  if (session.link_label || session.has_selfie) return { kind: 'gallery' };
  if (!event.allow_all_photos && event.highlights) return { kind: 'gallery' };
  if (!event.gallery_only) return { kind: 'selfie' };
  return event.allow_all_photos ? { kind: 'gallery' } : { kind: 'message', text: LINK_REQUIRED, retry: true };
}

/** Handles errors every session route can return. Returns true when the error was dealt with. */
export type SessionErrorHandler = (e: unknown) => boolean;

export function App({ api }: { api: GuestApi | null }) {
  const [event, setEvent] = useState<EventPublic | null>(null);
  const [view, setView] = useState<View>({ kind: 'loading' });
  const [hasSelfie, setHasSelfie] = useState(false);
  const [guestName, setGuestName] = useState('');
  // The link token from the address, kept in memory until the link turns out to be dead.
  const [initialLink] = useState(readLinkToken);
  const linkToken = useRef(initialLink);
  // A sentence for the next screen: a toast in the gallery, or a line on the selfie screen.
  const [notice, setNotice] = useState<string | null>(null);
  // Bumped to start the gallery afresh (first tab, empty list) after its link died.
  const [galleryKey, setGalleryKey] = useState(0);
  // A guest without a selfie who may browse anyway (their link died, All photos is on).
  const [browsing, setBrowsing] = useState(false);
  // How many family members the album allows, once the server said.
  const [familyMax, setFamilyMax] = useState<number | null>(null);
  // The server said family members are off for this album (until the event is read again).
  const [familyGone, setFamilyGone] = useState(false);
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
      cache: api.folder ? Promise.resolve(null) : wiped.then(() => openThumbCache(slug, derivativeRev)),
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

  /** The link is dead: forget it and take it out of the address. */
  const forgetLink = useCallback(() => {
    linkToken.current = undefined;
    stripLinkToken();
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
    setBrowsing(false);
    setFamilyGone(false);
    // Closed is checked first; an expired link (Open or Locked) then shows the date it closed.
    if (ev.status === 'closed') setView({ kind: 'message', text: CLOSED, closed: true });
    else if (ev.expired) setView({ kind: 'message', text: closedText(ev.expires_at), closed: true });
    // The person or family link in the address was revoked, or sharing by link was turned off.
    // Someone not yet in is told so, and may go on to the album as an ordinary guest.
    else if (ev.link_ok === false && !ev.session) setView({ kind: 'message', text: LINK_GONE, continueLink: true });
    else if (ev.session) {
      // Already in: the dead link is forgotten, said once, and the visit goes on.
      if (ev.link_ok === false) {
        forgetLink();
        setNotice(LINK_GONE);
      }
      setView(sessionView(ev, ev.session));
    } else setView({ kind: 'landing' });
  }, [forgetLink]);

  /**
   * A guest who is already in opened a live person or family link (the general link first, their
   * own later; or a shared tablet): the link becomes theirs, and the gallery opens on its photos.
   * A link that died in between is then treated like one that was dead from the start.
   */
  const takeLink = useCallback(
    async (ev: EventPublic): Promise<EventPublic> => {
      const token = linkToken.current;
      if (!api || !token || !ev.session || ev.link_ok !== true) return ev;
      try {
        const session = await api.attachLink(token);
        stripLinkToken();
        return { ...ev, session };
      } catch (e) {
        if (e instanceof ApiError && e.code === 'link_gone') return { ...ev, link_ok: false };
        return ev;
      }
    },
    [api],
  );

  const load = useCallback(async () => {
    if (!api) {
      setView({ kind: 'message', text: UNKNOWN_LINK });
      return;
    }
    setView({ kind: 'loading' });
    try {
      showEvent(await takeLink(await api.event(linkToken.current)));
    } catch (e) {
      if (e instanceof ApiError && e.status === 404) setView({ kind: 'message', text: UNKNOWN_LINK });
      else setView({ kind: 'message', text: errorMessage(e), retry: true });
    }
  }, [api, showEvent, takeLink]);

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
        .event(linkToken.current)
        .then(takeLink)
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
  }, [api, closedView, showEvent, takeLink]);

  /**
   * Reads the event again under an open entry form, which then asks for what the host wants now
   * and keeps what was typed. A failure changes nothing: the server checks the form anyway.
   */
  const refreshForm = useCallback(() => {
    api?.event(linkToken.current).then(setEvent, () => {});
  }, [api]);

  // Read by the session handler, which must not change identity with them.
  const now = useRef({ hasSelfie, event, linkLabel });
  now.current = { hasSelfie, event, linkLabel };

  const onSessionError: SessionErrorHandler = useCallback((e) => {
    if (!(e instanceof ApiError)) return false;
    if (e.code === 'folder_gone') {
      clearThumbs();
      setView({ kind: 'message', text: errorMessage(e) });
      return true;
    }
    if (e.status === 401) {
      clearThumbs();
      setSignedOut(signedOutNotice(e));
      if (e.code === 'password_changed') void load();
      else {
        setView({ kind: 'landing' });
        refreshForm();
      }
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
    if (e.code === 'gallery_only' || (e.code === 'no_selfie' && now.current.event?.gallery_only)) {
      void load();
      return true;
    }
    if (e.code === 'all_photos_disabled' && now.current.event?.gallery_only && !now.current.linkLabel) {
      void load();
      return true;
    }
    if (e.code === 'link_gone') {
      // Handled once: a second 410 from a request already on its way changes nothing more.
      if (now.current.linkLabel === null) return true;
      // The link died mid-visit: it is forgotten, and the guest goes on with what else they may see.
      now.current = { ...now.current, linkLabel: null };
      forgetLink();
      setLinkLabel(null);
      setNotice(LINK_GONE);
      setStartScope(undefined);
      const { hasSelfie: selfie, event: ev } = now.current;
      if (selfie || ev?.allow_all_photos || ev?.highlights) {
        setBrowsing(!selfie);
        setGalleryKey((k) => k + 1);
        setView({ kind: 'gallery' });
      } else if (ev?.gallery_only) {
        setView({ kind: 'message', text: LINK_REQUIRED, retry: true });
      } else {
        setView({ kind: 'selfie' });
      }
      return true;
    }
    if (e.code === 'no_selfie') {
      setHasSelfie(false);
      // The selfie screen then has no Back: back would only lead here again.
      setBrowsing(false);
      setView({ kind: 'selfie' });
      return true;
    }
    return false;
  }, [api, clearThumbs, load, forgetLink, refreshForm]);
  sessionError.current = onSessionError;

  const inSession = view.kind === 'selfie' || view.kind === 'gallery';
  useEffect(() => {
    if (!api || !inSession) return;
    // Gallery always mounts on "Your photos"; it reports tab and viewer changes itself.
    page.current = view.kind === 'selfie' ? 'selfie' : 'mine';
    let stopped = false;
    const beat = () => {
      api
        .heartbeat(page.current, view.kind === 'gallery' && hasSelfie, (open) => {
          if (!stopped) setEvent((ev) => ev && !!ev.uploads_open !== open ? { ...ev, uploads_open: open } : ev);
        })
        .then((rev) => {
          if (stopped) return;
          if (rev === 'selfie_expired') {
            // Re-read the session so a live personal link still works after a long sleep.
            clearThumbs();
            void load();
          } else if (rev !== null) setPhotosRev({ rev });
        })
        .catch((e) => { if (!stopped) onSessionError(e); });
    };
    beat();
    const timer = setInterval(beat, HEARTBEAT_MS);
    const resume = () => { if (document.visibilityState === 'visible') beat(); };
    document.addEventListener('visibilitychange', resume);
    return () => {
      stopped = true;
      clearInterval(timer);
      document.removeEventListener('visibilitychange', resume);
    };
  }, [api, inSession, view.kind, hasSelfie, clearThumbs, load, onSessionError]);

  const onPage = useCallback((p: GuestPage) => {
    page.current = p;
  }, []);

  /**
   * The owner turned family members off: remembered here, so every gallery after this knows. The
   * event object is left alone, so what a gallery read again about it (downloads, uploads) stays.
   */
  const familyOff = useCallback(() => setFamilyGone(true), []);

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
          {view.continueLink && event && (
            <button
              type="button"
              class="btn btn-primary"
              data-testid="continue"
              onClick={() => {
                forgetLink();
                setView({ kind: 'landing' });
              }}
            >
              Continue to the album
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
        notice={ev.passwordless && signedOut === PASSWORD_CHANGED ? SIGN_IN_AGAIN : signedOut}
        link={linkToken.current}
        onExpired={() => void load()}
        onRulesChanged={refreshForm}
        onLinkGone={() => setView({ kind: 'message', text: LINK_GONE, continueLink: true })}
        onEntered={(s) => {
          // In through the link: a reload needs it no more (the session remembers it).
          if (linkToken.current) stripLinkToken();
          clearThumbs();
          setSignedOut(null);
          setGuestName(s.name);
          setHasSelfie(s.has_selfie);
          setLinkLabel(s.link_label ?? null);
          setFamilyCount(s.family_count ?? 0);
          setStartScope(undefined);
          setBrowsing(false);
          setFamilyGone(false);
          // A link visitor lands on the link's photos; anyone else takes a selfie first.
          setView(sessionView(ev, s));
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
        notice={notice}
        onSessionError={onSessionError}
        onFamily={(info) => {
          setFamilyCount(info.count);
          setFamilyMax(info.max);
        }}
        onFamilyOff={familyOff}
        onBrowse={!member && ev.allow_all_photos && ev.uploads_open ? () => {
          setBrowsing(true);
          setStartScope('all');
          setView({ kind: 'gallery' });
        } : undefined}
        onBack={
          hasSelfie || linkLabel || browsing
            ? () => {
                setNotice(null);
                setStartScope(undefined);
                setView({ kind: 'gallery' });
              }
            : undefined
        }
        onDone={() => {
          setNotice(null);
          if (member) {
            // One more member; the server's count settles it (it may have refused one meanwhile).
            setFamilyCount((n) => n + 1);
            guestApi.family().then(
              (info) => {
                setFamilyCount(info.count);
                setFamilyMax(info.max);
              },
              (e) => void onSessionError(e),
            );
            setStartScope('family');
          } else {
            setHasSelfie(true);
            setBrowsing(false);
            setStartScope('mine');
          }
          setView({ kind: 'gallery' });
        }}
      />
    );
  }

  return (
    <Gallery
      key={galleryKey}
      api={guestApi}
      event={ev}
      onSessionError={onSessionError}
      onRetake={() => {
        setBrowsing(true);
        setView({ kind: 'selfie' });
      }}
      onPage={onPage}
      photosRev={photosRev}
      store={store}
      linkLabel={linkLabel}
      hasSelfie={hasSelfie}
      familyCount={familyCount}
      onAddMember={() => setView({ kind: 'selfie', member: true })}
      onFamilyCount={(count, max) => {
        setFamilyCount(count);
        if (max !== undefined) setFamilyMax(max);
      }}
      familyMax={familyMax}
      onFamilyOff={familyOff}
      familyGone={familyGone}
      initialScope={startScope}
      notice={notice}
      onNoticeShown={() => setNotice(null)}
    />
  );
}

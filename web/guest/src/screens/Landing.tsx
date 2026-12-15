import { Icon, PhotoDialog } from '@photofinder/shared/navigation';
import { APP_NAME } from '@photofinder/shared';
import type { EventPublic, GuestSessionInfo } from '@photofinder/shared';
// The Keepsake mark (stacked photos), shared with the admin app.
import markUrl from '@photofinder/shared/keepsake-mark.svg';
import { useRef, useState } from 'preact/hooks';
import './Landing.css';
import { ApiError, enterErrorMessage, type GuestApi } from '../api';
import { RetryImg } from '../components/RetryImg';
import { closedErrorMessage } from '../lib/closed';
import { passwordFromHash } from '../lib/password';

interface Props {
  api: GuestApi;
  event: EventPublic;
  initialName: string;
  /** Shown above the form, e.g. why the guest is back here. */
  notice?: string | null;
  onEntered(session: GuestSessionInfo): void;
  /** The link expired before the guest got in: the page shows the closed album instead. */
  onExpired?(): void;
  /** The token of the person or family link the page was opened with; sent with the entry. */
  link?: string;
  /** That link stopped working before the guest got in: the page says so instead. */
  onLinkGone?(): void;
}

type Field = 'name' | 'contact' | 'password';

// Same limits the server enforces (it answers 422 invalid beyond them).
export const NAME_MAX = 80;
export const CONTACT_MAX = 120;
export const LINK_REQUIRED = 'Selfie search is off for this album. Ask the host for a personal or family link.';

const BLOCKED: Partial<Record<EventPublic['status'], string>> = {
  locked: "This event isn't accepting new guests.",
  closed: 'This event is closed.',
};

export function Landing({ api, event, initialName, notice, onEntered, onExpired, link, onLinkGone }: Props) {
  const [name, setName] = useState(initialName);
  const [contact, setContact] = useState('');
  const [password, setPassword] = useState(() => passwordFromHash(location.hash) ?? '');
  const [invalid, setInvalid] = useState<Partial<Record<Field, string>>>({});
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const refs = {
    name: useRef<HTMLInputElement>(null),
    contact: useRef<HTMLInputElement>(null),
    password: useRef<HTMLInputElement>(null),
  };
  const [coverFailed, setCoverFailed] = useState(false);
  // Natural width of a cover narrower than the screen: shown inset at up to that width instead
  // of being enlarged edge to edge. Null until it loads, or when it is wide enough.
  const [insetWidth, setInsetWidth] = useState<number | null>(null);
  // Phones (the layout breakpoint in Landing.css) get the 720 px wide cover; decided once per mount.
  const [phone] = useState(
    () => typeof window.matchMedia === 'function' && window.matchMedia('(max-width: 700px)').matches,
  );
  const [viewCover, setViewCover] = useState(false);
  const showCover = event.has_cover && !coverFailed;
  const inset = showCover && insetWidth !== null;

  function coverLoaded(e: Event) {
    const img = e.currentTarget as HTMLImageElement;
    const width = img.naturalWidth;
    const viewport = typeof window !== 'undefined' ? window.innerWidth : 0;
    setInsetWidth(width > 0 && viewport > 0 && width < viewport ? width : null);
  }
  const blocked = BLOCKED[event.status] ?? (event.gallery_only && !event.allow_all_photos && !event.highlights && !link ? LINK_REQUIRED : null);

  async function submit(e: Event) {
    e.preventDefault();
    if (busy) return;
    const problems: Partial<Record<Field, string>> = {};
    if (!name.trim()) problems.name = 'Please enter your name.';
    else if (name.trim().length > NAME_MAX) problems.name = 'That name is too long.';
    if (event.require_contact && !contact.trim()) problems.contact = 'Please enter a phone number or email.';
    else if (contact.trim().length > CONTACT_MAX) problems.contact = 'That phone number or email is too long.';
    if (!event.passwordless && !password) problems.password = 'Please enter the event password.';
    setInvalid(problems);
    const first = (['name', 'contact', 'password'] as Field[]).find((f) => problems[f]);
    if (first) {
      refs[first].current?.focus();
      return;
    }
    setError(null);
    setBusy(true);
    try {
      // A link visitor fills in the same form; the link only rides along.
      const session = await api.enter({ name: name.trim(), contact: contact.trim() || null, password: event.passwordless ? '' : password, ...(link ? { link } : {}) });
      onEntered(session);
    } catch (err) {
      setBusy(false);
      if (onExpired && err instanceof ApiError && err.code === 'event_expired') {
        onExpired();
        return;
      }
      if (onLinkGone && err instanceof ApiError && err.code === 'link_gone') {
        onLinkGone();
        return;
      }
      setError(closedErrorMessage(err) ?? enterErrorMessage(err));
    }
  }

  function input(field: Field, set: (v: string) => void) {
    return (e: Event) => {
      set((e.currentTarget as HTMLInputElement).value);
      if (invalid[field]) setInvalid({ ...invalid, [field]: undefined });
    };
  }

  function fieldProps(field: Field) {
    return {
      id: `f-${field}`,
      ref: refs[field],
      'data-testid': `enter-${field}`,
      'aria-invalid': invalid[field] ? ('true' as const) : undefined,
      'aria-describedby': invalid[field] ? `f-${field}-err` : undefined,
    };
  }

  function fieldError(field: Field) {
    return invalid[field] ? (
      <p class="field-error" id={`f-${field}-err`}>
        {invalid[field]}
      </p>
    ) : null;
  }

  return (
    <main class="landing">
      <div class="album-spread">
        <header class="album-cover">
          <div class="ornament">
            <img class="ornament-mark" src={markUrl} alt="" width={30} height={30} />
            {APP_NAME}
          </div>
          {showCover ? (
            <div class={`cover${inset ? ' is-inset' : ''}`} data-testid="cover">
              <div class="cover-frame" style={inset ? { maxWidth: `${insetWidth}px` } : undefined}>
                <RetryImg src={api.coverUrl(phone ? 'phone' : undefined)} alt="" onLoad={coverLoaded} onGiveUp={() => setCoverFailed(true)} />
                <button class="view-expand" type="button" aria-label="View event cover" aria-haspopup="dialog"
                  onClick={(e) => { e.currentTarget.focus(); setViewCover(true); }}>
                  <Icon name="eye" />
                </button>
              </div>
            </div>
          ) : <div class="album-illustration" aria-hidden="true" />}
          <h1 class="event-name">{event.name}</h1>
        </header>
        <section class="landing-body">
          <h2 class="album-welcome">{blocked ? 'Guest access' : 'Open the album'}</h2>
          {!blocked && <p class="tagline">{event.gallery_only
            ? 'Browse the photos shared with you. Selfie search is off for this album.'
            : 'See the photos from the celebration. Yours are picked out for you.'}</p>}

          {blocked ? (
            <>
              {notice && (
                <p class="alert" role="status" data-testid="signed-out">
                  {notice}
                </p>
              )}
              <p class="alert" role="alert">
                {blocked}
              </p>
            </>
          ) : (
            <form class="enter-form" onSubmit={submit} noValidate>
              {notice && (
                <p class="alert" role="status" data-testid="signed-out">
                  {notice}
                </p>
              )}
              <div class="field">
                <label for="f-name">Your name</label>
                <input
                  {...fieldProps('name')}
                  type="text"
                  autoComplete="name"
                  maxLength={NAME_MAX}
                  autoCapitalize="words"
                  enterKeyHint="next"
                  value={name}
                  onInput={input('name', setName)}
                />
                {fieldError('name')}
              </div>
              <div class="field">
                <label for="f-contact">{event.require_contact ? 'Phone or email' : 'Phone or email (optional)'}</label>
                <input
                  {...fieldProps('contact')}
                  type="text"
                  autoComplete="email"
                  maxLength={CONTACT_MAX}
                  autoCapitalize="off"
                  enterKeyHint="next"
                  value={contact}
                  onInput={input('contact', setContact)}
                />
                {fieldError('contact')}
              </div>
              {!event.passwordless && <div class="field">
                <label for="f-password">Event password</label>
                <input
                  {...fieldProps('password')}
                  type="password"
                  autoComplete="current-password"
                  enterKeyHint="go"
                  value={password}
                  onInput={input('password', setPassword)}
                />
                {fieldError('password')}
              </div>}
              {error && (
                <p class="alert" role="alert" data-testid="enter-error">
                  {error}
                </p>
              )}
              <button type="submit" class="btn btn-primary btn-block" data-testid="enter-submit" aria-busy={busy}>
                {busy && <span class="spinner spinner-sm" aria-hidden="true" />}
                View photos
              </button>
            </form>
          )}
        </section>
      </div>
      {showCover && viewCover && <PhotoDialog name={event.name} source={() => api.coverUrl()} close={() => setViewCover(false)} />}
    </main>
  );
}

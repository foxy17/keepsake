import { Icon, PhotoDialog } from '@photofinder/shared/navigation';
import { APP_NAME } from '@photofinder/shared';
import type { EventPublic, GuestSessionInfo } from '@photofinder/shared';
// The Keepsake mark (stacked photos), shared with the admin app.
import markUrl from '@photofinder/shared/keepsake-mark.svg';
import type { JSX } from 'preact';
import { useRef, useState } from 'preact/hooks';
import './Landing.css';
import { ApiError, enterErrorMessage, type GuestApi } from '../api';
import { RetryImg } from '../components/RetryImg';
import { closedErrorMessage } from '../lib/closed';
import {
  CONTACT_MAX, ENTRY_FIELDS, NAME_MAX, entryProblems, entryRequest, entryRules,
  type EntryField, type EntryProblems, type EntryValues,
} from '../lib/entryForm';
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
  /** The host now requires a field this form did not: read the event again, keep what was typed. */
  onRulesChanged?(): void;
  /** The token of the person or family link the page was opened with; sent with the entry. */
  link?: string;
  /** That link stopped working before the guest got in: the page says so instead. */
  onLinkGone?(): void;
}

export const LINK_REQUIRED = 'Selfie search is off for this album. Ask the host for a personal or family link.';

const BLOCKED: Partial<Record<EventPublic['status'], string>> = {
  locked: "This event isn't accepting new guests.",
  closed: 'This event is closed.',
};

/** The boxes of the entry form; which ones show is up to the event. */
const INPUTS: Record<EntryField, { label: string } & JSX.IntrinsicElements['input']> = {
  name: { label: 'Your name', type: 'text', autoComplete: 'name', maxLength: NAME_MAX, autoCapitalize: 'words' },
  phone: { label: 'Phone number', type: 'tel', autoComplete: 'tel', maxLength: CONTACT_MAX },
  email: { label: 'Email address', type: 'email', autoComplete: 'email', maxLength: CONTACT_MAX, autoCapitalize: 'off' },
  password: { label: 'Event password', type: 'password', autoComplete: 'current-password' },
};

export function Landing({ api, event, initialName, notice, onEntered, onExpired, onRulesChanged, link, onLinkGone }: Props) {
  const [values, setValues] = useState<EntryValues>(() => ({
    name: initialName, phone: '', email: '', password: passwordFromHash(location.hash) ?? '',
  }));
  const [invalid, setInvalid] = useState<EntryProblems>({});
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const form = useRef<HTMLFormElement>(null);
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
  const rules = entryRules(event);
  const fields = ENTRY_FIELDS.filter((f) => rules[f] !== 'hidden');
  // A folder link shows its own photos, so it works where the album itself has nothing to browse.
  const blocked = BLOCKED[event.status] ?? (!api.folder && event.gallery_only && !event.allow_all_photos && !event.highlights && !link ? LINK_REQUIRED : null);

  async function submit(e: Event) {
    e.preventDefault();
    if (busy) return;
    const problems = entryProblems(values, rules);
    setInvalid(problems);
    const first = fields.find((f) => problems[f]);
    if (first) {
      form.current?.querySelector<HTMLInputElement>(`#f-${first}`)?.focus();
      return;
    }
    setError(null);
    setBusy(true);
    try {
      // A link visitor fills in the same form; the link only rides along.
      const session = await api.enter(entryRequest(values, rules, link));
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
      if (err instanceof ApiError && (err.code === 'phone_required' || err.code === 'email_required')) onRulesChanged?.();
      setError(closedErrorMessage(err) ?? enterErrorMessage(err));
    }
  }

  function entryInput(field: EntryField) {
    const { label, ...attrs } = INPUTS[field];
    const problem = invalid[field];
    return (
      <div class="field" key={field}>
        <label for={`f-${field}`}>{rules[field] === 'optional' ? `${label} (optional)` : label}</label>
        <input
          {...attrs}
          id={`f-${field}`}
          data-testid={`enter-${field}`}
          aria-invalid={problem ? 'true' : undefined}
          aria-describedby={problem ? `f-${field}-err` : undefined}
          enterKeyHint={field === fields[fields.length - 1] ? 'go' : 'next'}
          value={values[field]}
          onInput={(e) => {
            const value = e.currentTarget.value;
            setValues((v) => ({ ...v, [field]: value }));
            if (problem) setInvalid((all) => ({ ...all, [field]: undefined }));
          }}
        />
        {problem && (
          <p class="field-error" id={`f-${field}-err`}>
            {problem}
          </p>
        )}
      </div>
    );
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
          {!blocked && <p class="tagline">{api.folder || event.gallery_only
            ? `Browse the photos shared with you.${event.gallery_only ? ' Selfie search is off for this album.' : ''}`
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
            <form ref={form} class="enter-form" onSubmit={submit} noValidate>
              {notice && (
                <p class="alert" role="status" data-testid="signed-out">
                  {notice}
                </p>
              )}
              {fields.map(entryInput)}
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

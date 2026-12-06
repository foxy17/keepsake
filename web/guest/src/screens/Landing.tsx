import type { EventPublic, GuestSessionInfo } from '@photofinder/shared';
import { useRef, useState } from 'preact/hooks';
import { enterErrorMessage, type GuestApi } from '../api';
import { RetryImg } from '../components/RetryImg';
import { passwordFromHash } from '../lib/password';

interface Props {
  api: GuestApi;
  event: EventPublic;
  initialName: string;
  /** Shown above the form, e.g. why the guest is back here. */
  notice?: string | null;
  onEntered(session: GuestSessionInfo): void;
}

type Field = 'name' | 'contact' | 'password';

// Same limits the server enforces (it answers 422 invalid beyond them).
export const NAME_MAX = 80;
export const CONTACT_MAX = 120;

const BLOCKED: Partial<Record<EventPublic['status'], string>> = {
  locked: "This event isn't accepting new guests.",
  closed: 'This event is closed.',
};

export function Landing({ api, event, initialName, notice, onEntered }: Props) {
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
  const showCover = event.has_cover && !coverFailed;
  const blocked = BLOCKED[event.status];

  async function submit(e: Event) {
    e.preventDefault();
    if (busy) return;
    const problems: Partial<Record<Field, string>> = {};
    if (!name.trim()) problems.name = 'Please enter your name.';
    else if (name.trim().length > NAME_MAX) problems.name = 'That name is too long.';
    if (event.require_contact && !contact.trim()) problems.contact = 'Please enter a phone number or email.';
    else if (contact.trim().length > CONTACT_MAX) problems.contact = 'That phone number or email is too long.';
    if (!password) problems.password = 'Please enter the event password.';
    setInvalid(problems);
    const first = (['name', 'contact', 'password'] as Field[]).find((f) => problems[f]);
    if (first) {
      refs[first].current?.focus();
      return;
    }
    setError(null);
    setBusy(true);
    try {
      const session = await api.enter({ name: name.trim(), contact: contact.trim() || null, password });
      onEntered(session);
    } catch (err) {
      setError(enterErrorMessage(err));
      setBusy(false);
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
    <main class={`landing${showCover ? ' has-cover' : ''}`}>
      {showCover && (
        <div class="cover">
          <RetryImg src={api.coverUrl()} alt="" onGiveUp={() => setCoverFailed(true)} />
        </div>
      )}
      <div class="landing-body">
        <div class="ornament" aria-hidden="true">
          <span />
          <svg viewBox="0 0 24 24" width="14" height="14">
            <path d="M12 2l2.4 7.6L22 12l-7.6 2.4L12 22l-2.4-7.6L2 12l7.6-2.4z" fill="currentColor" />
          </svg>
          <span />
        </div>
        <h1 class="event-name">{event.name}</h1>
        <p class="tagline">See the photos from the celebration. Yours are picked out for you.</p>

        {blocked ? (
          <p class="alert" role="alert">
            {blocked}
          </p>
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
            <div class="field">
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
            </div>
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
      </div>
    </main>
  );
}

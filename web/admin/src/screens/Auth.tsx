import { APP_NAME, APP_TAGLINE } from '@photofinder/shared';
import { useState } from 'preact/hooks';
import { type AdminApi, errorText } from '../api';

/** First-run setup (password + confirm) or login. */
export function Auth({ api, needsSetup, onDone }: { api: AdminApi; needsSetup: boolean; onDone: () => void }) {
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(e: Event) {
    e.preventDefault();
    if (busy) return;
    setError(null);
    if (needsSetup) {
      if (password.length < 8) return setError('Use at least 8 characters.');
      if (password !== confirm) return setError("The passwords don't match.");
    } else if (!password) {
      return setError('Type your admin password.');
    }
    setBusy(true);
    try {
      await (needsSetup ? api.setup(password) : api.login(password));
      onDone();
    } catch (err) {
      setError(errorText(err));
      setBusy(false);
    }
  }

  return (
    <div class="center-screen">
      <div class="auth auth-spread">
        <div class="auth-cover">
          <div class="brand big">
            <span class="brand-mark" aria-hidden="true" />
            {APP_NAME}
          </div>
          {needsSetup && <p class="tagline">{APP_TAGLINE}</p>}
        </div>
        <form class="card narrow" onSubmit={submit} noValidate>
          <h1>{needsSetup ? 'Set an admin password' : 'Admin password'}</h1>
          <p class="muted">
            {needsSetup
              ? "You'll use this password to open this dashboard. Guests never see it. At least 8 characters."
              : `Type the password you chose when you set up ${APP_NAME}.`}
          </p>
          <label class="field">
            <span>Password</span>
            <input
              type="password"
              data-testid="auth-password"
              autoFocus
              autoComplete={needsSetup ? 'new-password' : 'current-password'}
              value={password}
              onInput={(e) => setPassword(e.currentTarget.value)}
            />
          </label>
          {needsSetup && (
            <label class="field">
              <span>Type it again</span>
              <input
                type="password"
                data-testid="auth-confirm"
                autoComplete="new-password"
                value={confirm}
                onInput={(e) => setConfirm(e.currentTarget.value)}
              />
            </label>
          )}
          {error && (
            <p class="error" role="alert" data-testid="auth-error">
              {error}
            </p>
          )}
          <button class="btn primary wide" type="submit" data-testid="auth-submit" disabled={busy}>
            {needsSetup ? 'Save and continue' : 'Log in'}
          </button>
        </form>
      </div>
    </div>
  );
}

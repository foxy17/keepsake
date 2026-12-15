import { useEffect, useRef, useState } from 'preact/hooks';
import { type AdminApi, errorText, useApi } from '../api';

const storageKey = 'keepsake.google.state';
const connected = 'keepsake.google.connected';
const failed = 'keepsake.google.failed';
export const redirectUri = location.origin + '/admin/';

export function readDriveCallback() {
  const params = new URLSearchParams(location.search);
  if (!params.has('code') && !params.has('error')) return null;
  history.replaceState(null, '', location.pathname + location.hash);
  const state = params.get('state');
  const code = params.get('code');
  try {
    const expected = sessionStorage.getItem(storageKey);
    sessionStorage.removeItem(storageKey);
    if (state && state === expected && code && !params.has('error')) return { code, state };
  } catch {
    // A blocked browser session cannot verify which sign-in started this request.
  }
  return { code: '', state: '' };
}

export function DriveCallback({ api, code, state }: { api: AdminApi; code: string; state: string }) {
  const [message, setMessage] = useState('Connecting to Google Drive…');
  useEffect(() => {
    async function finish() {
      try {
        if (!code) throw new Error('Sign-in cancelled or expired. Start again in the dashboard.');
        await api.driveFinish(code, state);
        setMessage('Connected. Return to the dashboard to choose your folder.');
        window.opener?.postMessage(connected, location.origin);
        if (window.opener) window.close();
      } catch (err) {
        setMessage(errorText(err));
        window.opener?.postMessage(failed, location.origin);
      }
    }
    void finish();
  }, [api, code, state]);
  return <main class="center-screen"><p role="status">{message}</p></main>;
}

export function DriveLogin({ reload }: { reload: () => void }) {
  const api = useApi();
  const popup = useRef<Window | null>(null);
  const [waiting, setWaiting] = useState(false);
  const [error, setError] = useState('');

  useEffect(() => {
    if (!waiting) return;
    function receive(e: MessageEvent) {
      if (!popup.current || e.source !== popup.current || e.origin !== location.origin) return;
      if (e.data !== connected && e.data !== failed) return;
      setWaiting(false);
      popup.current = null;
      if (e.data === failed) setError('Google sign-in did not finish. Try again.');
      reload();
    }
    window.addEventListener('message', receive);
    const timer = setInterval(() => {
      if (popup.current?.closed) {
        setWaiting(false);
        popup.current = null;
        reload();
      }
    }, 1000);
    return () => {
      window.removeEventListener('message', receive);
      clearInterval(timer);
    };
  }, [waiting, reload]);

  useEffect(() => () => popup.current?.close(), []);

  async function signIn() {
    const tab = window.open('about:blank', '_blank');
    if (!tab) return setError('Allow pop-ups for this dashboard to sign in.');
    popup.current = tab;
    setWaiting(true);
    setError('');
    try {
      const { url } = await api.driveStart(redirectUri);
      if (popup.current !== tab || tab.closed) return;
      const target = new URL(url);
      const state = target.searchParams.get('state');
      if (!state || target.origin !== 'https://accounts.google.com') throw new Error('Invalid Google sign-in address.');
      tab.sessionStorage.setItem(storageKey, state);
      tab.location.replace(target.href);
    } catch (err) {
      tab.close();
      popup.current = null;
      setWaiting(false);
      setError(errorText(err));
    }
  }

  return <>
    <p class="small">Google grants read access to your Drive. Keepsake copies only the folder you choose.</p>
    <button type="button" class="btn primary" onClick={signIn} disabled={waiting}>
      {waiting ? 'Waiting for Google…' : 'Sign in with Google'}
    </button>
    {error && <p role="alert" class="error">{error}</p>}
  </>;
}

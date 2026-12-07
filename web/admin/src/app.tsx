import { APP_NAME, type ModelsStatus } from '@photofinder/shared';
import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { type AdminApi, ApiContext, ModelsContext, errorText, guardApi, useApi, usePoll } from './api';
import { ModelsBanner } from './components/ModelsBanner';
import { type Route, hrefFor, useRoute } from './router';
import { Auth } from './screens/Auth';
import { EventDetail } from './screens/EventDetail';
import { Events } from './screens/Events';
import { Live } from './screens/Live';
import { Log } from './screens/Log';
import { Settings } from './screens/Settings';

export function App({ api }: { api: AdminApi }) {
  const [authed, setAuthed] = useState<boolean | null>(null);
  const guarded = useMemo(() => guardApi(api, () => setAuthed(false)), [api]);
  const state = usePoll(() => api.state(), () => null, [api]);

  if (state.error && !state.data) {
    return (
      <div class="center-screen">
        <div class="card narrow">
          <h1>{APP_NAME}</h1>
          <p class="error" role="alert">
            {errorText(state.error)}
          </p>
          <button class="btn" onClick={() => state.reload()}>
            Try again
          </button>
        </div>
      </div>
    );
  }
  if (!state.data) return <div class="center-screen muted">Loading…</div>;

  const isAuthed = authed ?? state.data.authenticated;
  if (!isAuthed) {
    const needsSetup = authed === null && state.data.needs_setup;
    return <Auth api={api} needsSetup={needsSetup} onDone={() => setAuthed(true)} />;
  }

  return (
    <ApiContext.Provider value={guarded}>
      <Shell
        version={state.data.version}
        onLogout={async () => {
          try {
            await api.logout();
          } catch {
            // Already logged out or unreachable: show the login screen either way.
          }
          setAuthed(false);
        }}
      />
    </ApiContext.Provider>
  );
}

const NAV: { route: Route; label: string; testid: string }[] = [
  { route: { name: 'events' }, label: 'Events', testid: 'nav-events' },
  { route: { name: 'live' }, label: 'Live now', testid: 'nav-live' },
  { route: { name: 'log' }, label: 'Access log', testid: 'nav-log' },
  { route: { name: 'settings' }, label: 'App settings', testid: 'nav-settings' },
];

function Shell({ version, onLogout }: { version: string; onLogout: () => void }) {
  const route = useRoute();
  const api = useApi();
  const models = usePoll<ModelsStatus>(() => api.models(), (m) => (m?.state === 'ready' ? null : 1000), [api]);
  const active = route.name === 'event' ? 'events' : route.name;
  const topbar = useRef<HTMLElement>(null);

  // The sticky top bar changes height when it wraps (phones, larger text). Publish its height so
  // `scroll-padding-top` keeps focused and scrolled-to controls out from under it.
  useEffect(() => {
    const el = topbar.current;
    if (!el) return;
    const set = () => document.documentElement.style.setProperty('--topbar-h', `${el.offsetHeight}px`);
    set();
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(set);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  return (
    <ModelsContext.Provider value={models.data ?? null}>
      <header class="topbar" ref={topbar}>
        <div class="topbar-inner">
          <a class="brand" href="#/events">
            <span class="brand-mark" aria-hidden="true" />
            {APP_NAME}
          </a>
          <nav class="nav">
            {NAV.map((n) => (
              <a
                key={n.testid}
                href={hrefFor(n.route)}
                data-testid={n.testid}
                class={active === n.route.name ? 'active' : undefined}
                aria-current={active === n.route.name ? 'page' : undefined}
              >
                {n.label}
              </a>
            ))}
          </nav>
          <button class="btn ghost small" onClick={onLogout} data-testid="logout">
            Log out
          </button>
        </div>
      </header>
      <ModelsBanner />
      <main class="page">
        {route.name === 'events' && <Events />}
        {route.name === 'event' && <EventDetail key={route.id} id={route.id} />}
        {route.name === 'live' && <Live />}
        {route.name === 'log' && <Log />}
        {route.name === 'settings' && <Settings version={version} />}
      </main>
    </ModelsContext.Provider>
  );
}


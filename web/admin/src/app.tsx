import { APP_NAME, type ModelsStatus } from '@photofinder/shared';
import { Dialog, Icon, usePhoneLayout } from '@photofinder/shared/navigation';
import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { type AdminApi, ApiContext, ModelsContext, errorText, guardApi, useApi, usePoll } from './api';
import { PhotoViewer } from './components/Enlarge';
import { ModelsBanner } from './components/ModelsBanner';
import { hrefFor, useRoute } from './router';
import { Auth } from './screens/Auth';
import { EventDetail } from './screens/EventDetail';
import { Events } from './screens/Events';
import { Live } from './screens/Live';
import { Log } from './screens/Log';
import { Settings } from './screens/Settings';
import { dashboardTheme, THEME_NAMES } from './lib/theme';

export function App({ api }: { api: AdminApi }) {
  const [authed, setAuthed] = useState<boolean | null>(null);
  const state = usePoll(() => api.state(), () => null, [api]);
  const guarded = useMemo(() => guardApi(api, state.data, () => setAuthed(false)), [api, state.data]);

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
      <PhotoViewer>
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
      </PhotoViewer>
    </ApiContext.Provider>
  );
}

const NAV = [
  { name: 'events', label: 'Events', short: 'Events' },
  { name: 'live', label: 'Live now', short: 'Live' },
  { name: 'log', label: 'Access log', short: 'Log' },
  { name: 'settings', label: 'App settings', short: 'Settings' },
] as const;

function Shell({ version, onLogout }: { version: string; onLogout: () => void }) {
  const route = useRoute();
  const api = useApi();
  const models = usePoll<ModelsStatus>(() => api.models(), (m) => (m?.state === 'ready' || m?.state === 'gallery_only' ? null : 1000), [api]);
  const active = route.name === 'event' ? 'events' : route.name;
  const phone = usePhoneLayout();
  const [more, setMore] = useState(false);
  const [eventName, setEventName] = useState('');
  const title = route.name === 'event' ? eventName || 'Event' : NAV.find(n => n.name === active)?.label;
  const topbar = useRef<HTMLElement>(null);

  useEffect(() => {
    setMore(false);
    if (phone) document.documentElement.scrollTop = 0;
  }, [route, phone]);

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
          {phone ? <>
            {route.name === 'event'
              ? <a class="icon-button" href="#/events" aria-label="Back to events"><Icon name="back" /></a>
              : <span class="brand-mark" aria-hidden="true" />}
            <h1 class="appbar-title">{title}</h1>
            <button class="icon-button" aria-label="More" aria-haspopup="dialog" aria-expanded={more}
              onClick={(e) => { e.currentTarget.focus(); setMore(true); }}>
              <Icon name="more" />
            </button>
          </> : <a class="brand" href="#/events">
            <span class="brand-mark" aria-hidden="true" />
            {APP_NAME}
          </a>}
          {(!phone || route.name !== 'event') && <nav class={phone ? 'dock' : 'nav'} aria-label="Dashboard">
            {NAV.map((n) => (
              <a
                key={n.name}
                href={hrefFor({ name: n.name })}
                data-testid={`nav-${n.name}`}
                class={phone ? 'dock-item' : active === n.name ? 'active' : undefined}
                aria-label={n.label}
                aria-current={active === n.name ? 'page' : undefined}
              >
                {phone && <Icon name={n.name} />}
                {phone ? n.short : n.label}
              </a>
            ))}
          </nav>}
          {!phone && <button class="btn ghost small" onClick={onLogout} data-testid="logout">
            Log out
          </button>}
        </div>
      </header>
      {phone && more && <Dialog sheet title="More" onClose={() => setMore(false)}>
        <a href="#/settings" class="sheet-action" onClick={() => { setMore(false); document.documentElement.scrollTop = 0; }}>
          <Icon name="settings" />Dashboard theme <span>{THEME_NAMES[dashboardTheme()]}</span>
        </a>
        <button class="sheet-action" data-testid="logout" onClick={onLogout}><Icon name="logout" />Log out</button>
      </Dialog>}
      <ModelsBanner />
      <main class="page">
        {route.name === 'events' && <Events phone={phone} />}
        {route.name === 'event' && <EventDetail key={route.id} id={route.id} phone={phone} onTitle={setEventName} />}
        {route.name === 'live' && <Live />}
        {route.name === 'log' && <Log />}
        {route.name === 'settings' && <Settings version={version} refreshModels={models.reload} />}
      </main>
    </ModelsContext.Provider>
  );
}


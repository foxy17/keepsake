import { render } from 'preact';
import { httpGuestApi, type GuestApi } from './api';
import { App } from './app';
import { slugFromPath } from './lib/slug';
import './styles.css';

async function pickApi(): Promise<GuestApi | null> {
  const folder = /^\/s\/([\w-]+)\/?$/.exec(location.pathname);
  if (folder) return httpGuestApi(folder[1], true);
  const slug = slugFromPath(location.pathname);
  // `npm run dev:mock` loads .env.mock, which sets VITE_MOCK.
  if (import.meta.env.VITE_MOCK) {
    const { mockGuestApi } = await import('./mock');
    const mockSlug = slug ?? new URLSearchParams(location.search).get('slug') ?? 'demo';
    const mock = mockGuestApi();
    return { ...mock, event: async () => ({ ...(await mock.event()), slug: mockSlug }) };
  }
  return slug ? httpGuestApi(slug) : null;
}

void pickApi().then((api) => render(<App api={api} />, document.getElementById('app')!));

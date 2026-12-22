import { cleanup, fireEvent, render, screen } from '@testing-library/preact';
import { afterEach, expect, it } from 'vitest';
import { ModelsContext } from '../api';
import { mockAdminApi } from '../mock';
import { GuestPreview } from './GuestPreview';

afterEach(cleanup);

it('opens exactly the temporary invitation and warns about password and printing', async () => {
  const event = await mockAdminApi().event(1);
  const href = 'https://temporary.example/e/sample/#pw=demo';
  render(<GuestPreview kind="event" event={event} embedded href={href}
    tunnel={{ state: 'running', url: 'https://temporary.example', error: null, url_changed: false }} />);
  const link = screen.getByRole('link', { name: 'Try as a guest' });
  expect(link.getAttribute('href')).toBe(href);
  expect(link.getAttribute('rel')).toBe('noreferrer');
  expect(screen.getByText(/Restarting the tunnel/)).toBeTruthy();
  expect(screen.getByText(/gets the password/)).toBeTruthy();
});

it('uses the guest port when previewing on a direct dashboard', async () => {
  const event = await mockAdminApi().event(1);
  const port = Number(location.port) + 1;
  render(<GuestPreview kind="event" event={event} href="/e/sample/"
    tunnel={{ state: 'stopped', error: null, url_changed: false, url: null, public_port: port }} />);
  const url = new URL((screen.getByRole('link') as HTMLAnchorElement).href);
  expect(url.port).toBe(String(port));
  expect(url.pathname).toBe('/e/sample/');
});

it('describes the restricted folder and blocks the preview after expiry', async () => {
  const event = await mockAdminApi().event(1);
  const view = render(<GuestPreview kind="folder" event={event} href="/s/sample/" />);
  fireEvent.click(screen.getByText(/Share folder/));
  expect(screen.getByText(/Selected photos.*Event-wide selfie matches/)).toBeTruthy();
  expect(screen.getByText('Entry').nextElementSibling?.textContent).toBe('Name');
  expect(screen.getByText('Uploads').nextElementSibling?.textContent).toBe(event.features.uploads_enabled ? 'On' : 'Off');
  view.rerender(<GuestPreview kind="folder" event={{ ...event, features: { ...event.features, expires_at: 1 } }} href="/s/sample/" />);
  expect(screen.queryByText('Try as a guest')).toBeNull();
  expect(screen.getByText(/has expired/)).toBeTruthy();
});

it('says what guests fill in, and that folders need no password', async () => {
  const event = { ...await mockAdminApi().event(1), entry_fields: { phone: 'required', email: 'optional' } as const, passwordless: false };
  const view = render(<GuestPreview kind="folder" event={event} href="/s/sample/" />);
  const entry = () => screen.getByText('Entry').nextElementSibling?.textContent;
  expect(entry()).toBe('Name, phone, email (optional)');
  view.rerender(<GuestPreview kind="family" event={event} href="/e/sample/?k=t" />);
  expect(entry()).toBe('Name, phone, email (optional), guest password');
});

it('previews a highlights-only gallery without promising access to other photos', async () => {
  const api = mockAdminApi();
  const event = { ...await api.event(1), highlights: true, allow_all_photos: false };
  const models = { ...await api.models(), state: 'gallery_only' as const };
  render(<ModelsContext.Provider value={models}><GuestPreview kind="event" event={event} href="/e/sample/" /></ModelsContext.Provider>);
  expect(screen.getByText('Photos').nextElementSibling?.textContent).toBe('Highlights');
  expect(screen.getByRole('link', { name: 'Try as a guest' })).toBeTruthy();
});

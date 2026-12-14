import { cleanup, fireEvent, render, screen } from '@testing-library/preact';
import { afterEach, expect, it } from 'vitest';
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

it('describes the restricted folder and blocks the preview after expiry', async () => {
  const event = await mockAdminApi().event(1);
  const view = render(<GuestPreview kind="folder" event={event} href="/s/sample/" />);
  fireEvent.click(screen.getByText(/Share folder/));
  expect(screen.getByText('Only the selected photos')).toBeTruthy();
  expect(screen.getByText('Anyone with the link')).toBeTruthy();
  expect(screen.getByText('Uploads').nextElementSibling?.textContent).toBe('Off');
  view.rerender(<GuestPreview kind="folder" event={{ ...event, features: { ...event.features, expires_at: 1 } }} href="/s/sample/" />);
  expect(screen.queryByText('Try as a guest')).toBeNull();
  expect(screen.getByText(/has expired/)).toBeTruthy();
});

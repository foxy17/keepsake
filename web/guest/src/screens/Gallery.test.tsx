import type { EventPublic, PhotoPage } from '@photofinder/shared';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/preact';
import { ApiError, type GuestApi } from '../api';
import { DOWNLOADS_CLOSED } from '../lib/closed';
import { mockGuestApi } from '../mock';
import { Gallery } from './Gallery';

const event: EventPublic = {
  slug: 'asha-rohan',
  name: 'Asha & Rohan',
  has_cover: false,
  status: 'open',
  require_contact: false,
  theme: 'ledger',
  allow_all_photos: true,
  download_mode: 'originals',
  session: { name: 'Mia', has_selfie: true },
};

const page = (ids: number[]): PhotoPage => ({
  items: ids.map((id) => ({ id, width: 600, height: 400, score: 0.5 })),
  total: ids.length,
  next_offset: null,
});

class FakeIO {
  observe() {}
  unobserve() {}
  disconnect() {}
}

function phoneLayout(on: boolean) {
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: on,
    media: query,
    addEventListener() {},
    removeEventListener() {},
  }));
}

function show(ev: EventPublic, overrides: Partial<GuestApi> = {}) {
  const api = mockGuestApi({ photos: async () => page([1, 2, 3]), ...overrides });
  render(
    <Gallery api={api} event={ev} onSessionError={() => false} onRetake={() => {}} onPage={() => {}} photosRev={null} />,
  );
  return api;
}

beforeEach(() => {
  vi.stubGlobal('IntersectionObserver', FakeIO);
  localStorage.clear();
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe('Gallery: Add your photos', () => {
  it('is a header control on a wide screen when the album takes photos', async () => {
    phoneLayout(false);
    show({ ...event, uploads_open: true });
    fireEvent.click(await screen.findByTestId('add-photos'));
    expect(await screen.findByRole('dialog', { name: 'Add your photos' })).toBeTruthy();
    expect(await screen.findByTestId('upload-allowance')).toBeTruthy();
    fireEvent.click(screen.getByTestId('upload-done'));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Add your photos' })).toBeNull());
  });

  it('is in the album menu on a phone', async () => {
    phoneLayout(true);
    show({ ...event, uploads_open: true });
    fireEvent.click(await screen.findByRole('button', { name: 'Album menu' }));
    const entry = await screen.findByTestId('add-photos');
    expect(entry.textContent).toBe('Add your photos');
    fireEvent.click(entry);
    expect(await screen.findByRole('dialog', { name: 'Add your photos' })).toBeTruthy();
    expect(screen.queryByRole('dialog', { name: 'Album menu' })).toBeNull();
  });

  it('is absent when the album does not take photos', async () => {
    phoneLayout(false);
    show({ ...event, uploads_open: false });
    await screen.findByTestId('select-toggle');
    expect(screen.queryByTestId('add-photos')).toBeNull();

    cleanup();
    phoneLayout(true);
    show(event);
    fireEvent.click(await screen.findByRole('button', { name: 'Album menu' }));
    await screen.findByTestId('retake');
    expect(screen.queryByTestId('add-photos')).toBeNull();
  });
});

describe('Gallery: downloads closing mid-visit', () => {
  it('reads the event again and takes the download controls away', async () => {
    phoneLayout(false);
    const reread = vi.fn(async () => ({ ...event, downloads_closed: true }));
    show(event, {
      event: reread,
      photoIds: async () => Promise.reject(new ApiError(403, 'downloads_closed', DOWNLOADS_CLOSED)),
    });
    fireEvent.click(await screen.findByTestId('select-toggle'));
    fireEvent.click(await screen.findByTestId('select-all'));
    await waitFor(() => expect(reread).toHaveBeenCalled());
    await waitFor(() => expect(screen.queryByTestId('select-toggle')).toBeNull());
    expect(screen.queryByTestId('download-selected')).toBeNull();
    expect(screen.getByTestId('downloads-closed').textContent).toBe(DOWNLOADS_CLOSED);
  });
});

describe('Gallery: uploads closing mid-visit', () => {
  it('drops Add your photos once the sheet hears the album closed', async () => {
    phoneLayout(false);
    show(
      { ...event, uploads_open: true },
      {
        uploads: async () => ({ open: true, used: 0, limit: 50, max_bytes: 1_000_000 }),
        uploadPhoto: async () => Promise.reject(new ApiError(403, 'uploads_closed', 'Adding photos has closed for this album.')),
      },
    );
    fireEvent.click(await screen.findByTestId('add-photos'));
    const input = (await screen.findByTestId('upload-file')) as HTMLInputElement;
    Object.defineProperty(input, 'files', { value: [new File(['x'], 'a.jpg', { type: 'image/jpeg' })], configurable: true });
    fireEvent.change(input);
    await waitFor(() => expect(screen.getByTestId('upload-item').textContent).toContain('Adding photos has closed for this album.'));
    expect(screen.queryByTestId('add-photos')).toBeNull();
    fireEvent.click(screen.getByTestId('upload-done'));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Add your photos' })).toBeNull());
    expect(screen.queryByTestId('add-photos')).toBeNull();
  });
});

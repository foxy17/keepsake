import type { EventPublic, PhotoPage, UploadReceipt } from '@photofinder/shared';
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
  entry_fields: { phone: 'hidden', email: 'hidden' },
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

const jpegFile = (name: string) => new File([new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 1, 2, 3, 4])], name, { type: 'image/jpeg' });

function choose(files: File[]) {
  const input = screen.getByTestId('upload-file') as HTMLInputElement;
  Object.defineProperty(input, 'files', { value: files, configurable: true });
  fireEvent.change(input);
}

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

describe('Gallery highlights', () => {
  it('keeps the host picks accessible without the All photos tab', async () => {
    const photos = vi.fn(async () => page([7]));
    show({ ...event, highlights: true, allow_all_photos: false }, { photos });
    expect(screen.queryByTestId('tab-all')).toBeNull();
    fireEvent.click(screen.getByTestId('tab-highlights'));
    await waitFor(() => expect(photos).toHaveBeenLastCalledWith(expect.objectContaining({ scope: 'highlights' })));
  });

  it('ignores a late Select all response after Done and a new selection in the same tab', async () => {
    phoneLayout(true);
    let finish!: (answer: { ids: number[] }) => void;
    const pending = new Promise<{ ids: number[] }>((resolve) => { finish = resolve; });
    show({ ...event, highlights: true }, { photoIds: () => pending });
    fireEvent.click(screen.getByTestId('tab-highlights'));
    await screen.findAllByTestId('photo-tile');
    fireEvent.click(screen.getByTestId('select-toggle'));
    fireEvent.click(screen.getByTestId('select-all'));
    expect((screen.getByTestId('select-all') as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByText('Done'));
    fireEvent.click(screen.getByTestId('select-toggle'));
    const tiles = screen.getAllByTestId('photo-tile');
    fireEvent.click(tiles[1]);
    finish({ ids: [1, 2, 3] });
    await waitFor(() => expect((screen.getByTestId('select-all') as HTMLButtonElement).disabled).toBe(false));
    expect(screen.getByTestId('selected-count').textContent).toBe('1 selected');
    expect(tiles.map((tile) => tile.getAttribute('aria-pressed'))).toEqual(['false', 'true', 'false']);
  });

  it('selects only the curated set and restores the phone dock after Done', async () => {
    phoneLayout(true);
    const photoIds = vi.fn(async () => ({ ids: [9] }));
    show({ ...event, highlights: true }, {
      photos: async ({ scope }) => page(scope === 'highlights' ? [9] : [1, 2]),
      photoIds,
    });
    fireEvent.click(screen.getByTestId('tab-highlights'));
    await waitFor(() => expect((screen.getByTestId('select-toggle') as HTMLButtonElement).disabled).toBe(false));
    expect(screen.queryByText('Best shots')).toBeNull();
    fireEvent.click(screen.getByTestId('select-toggle'));
    fireEvent.click(screen.getByTestId('select-all'));
    await waitFor(() => expect(screen.getByTestId('selected-count').textContent).toBe('1 selected'));
    expect(photoIds).toHaveBeenCalledWith('highlights', 0);
    fireEvent.click(screen.getByText('Done'));
    expect(screen.getByTestId('tab-highlights').getAttribute('aria-selected')).toBe('true');
  });
});

it('lets a matched guest switch between their own and host family photos without adding selfies', async () => {
  phoneLayout(true);
  show({ ...event, allow_all_photos: false, guest_family: false }, {
    photos: async q => q.scope === 'family_album' ? page([1, 7]) : { ...page([1]), family_album: true },
  });
  const family = await screen.findByRole('button', { name: 'Family photos' });
  expect(screen.getByRole('tab', { name: 'My photos' }).closest('nav')).toBeTruthy();
  fireEvent.click(family);
  await waitFor(() => expect(screen.getAllByTestId('photo-tile')).toHaveLength(2));
  expect(screen.queryByTestId('tab-all')).toBeNull();
  fireEvent.click(screen.getByRole('button', { name: 'Me' }));
  await waitFor(() => expect(screen.getAllByTestId('photo-tile')).toHaveLength(1));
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

  it('opens directly from the phone bar without the album menu', async () => {
    phoneLayout(true);
    show({ ...event, uploads_open: true });
    const entry = await screen.findByTestId('add-photos');
    expect(entry.textContent).toBe('Upload');
    expect(entry.closest('nav')).toBe(screen.getByRole('navigation', { name: 'Gallery' }));
    fireEvent.click(entry);
    expect(await screen.findByRole('dialog', { name: 'Add your photos' })).toBeTruthy();
    expect(screen.queryByRole('dialog', { name: 'Album menu' })).toBeNull();
  });

  it('keeps uploads in reach on phones with a single browsable collection', async () => {
    phoneLayout(true);
    show({ ...event, gallery_only: true, uploads_open: true, allow_all_photos: false, highlights: true });
    const entry = await screen.findByTestId('add-photos');
    expect(entry.closest('nav')).toBeTruthy();
    expect(screen.queryByTestId('tab-all')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Album menu' })).toBeNull();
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
    Object.defineProperty(input, 'files', { value: [jpegFile('a.jpg')], configurable: true });
    fireEvent.change(input);
    await waitFor(() => expect(screen.getByTestId('upload-item').textContent).toContain('Adding photos has closed for this album.'));
    expect(screen.queryByTestId('add-photos')).toBeNull();
    fireEvent.click(screen.getByTestId('upload-done'));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Add your photos' })).toBeNull());
    expect(screen.queryByTestId('add-photos')).toBeNull();
  });
});

describe('Gallery: the upload queue outlives the sheet', () => {
  it('closing and reopening shows the same queue, and new files join it', async () => {
    phoneLayout(false);
    const answers: ((r: UploadReceipt) => void)[] = [];
    let added = 0;
    const answer = (i: number) => {
      added += 1;
      answers[i]({ id: i + 1, used: added, limit: 50 });
    };
    const uploadPhoto = vi.fn((_f: Blob, _name: string) => new Promise<UploadReceipt>((resolve) => answers.push(resolve)));
    show({ ...event, uploads_open: true }, { uploads: async () => ({ open: true, used: added, limit: 50, max_bytes: 1_000_000 }), uploadPhoto });
    fireEvent.click(await screen.findByTestId('add-photos'));
    await screen.findByTestId('upload-file');
    choose([jpegFile('a.jpg'), jpegFile('b.jpg')]);
    await waitFor(() => expect(uploadPhoto).toHaveBeenCalledTimes(1));
    fireEvent.click(screen.getByTestId('upload-done'));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Add your photos' })).toBeNull());

    // a.jpg finishes while the sheet is closed, and b.jpg goes next.
    answer(0);
    await waitFor(() => expect(uploadPhoto).toHaveBeenCalledTimes(2));

    fireEvent.click(screen.getByTestId('add-photos'));
    await waitFor(() => expect(screen.getAllByTestId('upload-item').map((r) => r.dataset.state)).toEqual(['done', 'sending']));
    // The server's count already has a.jpg: it is not counted twice.
    await waitFor(() => expect(screen.getByTestId('upload-allowance').textContent).toMatch(/^1 of 50 added\./));
    choose([jpegFile('c.jpg')]);
    await waitFor(() => expect(screen.getAllByTestId('upload-item')).toHaveLength(3));
    expect(uploadPhoto).toHaveBeenCalledTimes(2);
    answer(1);
    await waitFor(() => expect(uploadPhoto).toHaveBeenCalledTimes(3));
    expect(uploadPhoto.mock.calls.map((c) => c[1])).toEqual(['a.jpg', 'b.jpg', 'c.jpg']);
    answer(2);
    await waitFor(() => expect(screen.getByTestId('upload-allowance').textContent).toMatch(/^3 of 50 added\./));
  });
});

it('offers uploads in an empty phone album and hides the action when the server closes uploads', async () => {
  phoneLayout(true);
  show({ ...event, uploads_open: true }, {
    photos: async () => page([]),
    uploads: async () => ({ open: false, used: 0, limit: 50, max_bytes: 1048576 }),
  });
  fireEvent.click(await screen.findByTestId('empty-upload'));
  await screen.findByTestId('upload-closed');
  expect(screen.queryByTestId('empty-upload')).toBeNull();
  expect(screen.queryByTestId('upload-file')).toBeNull();
});

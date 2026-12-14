import type { GuestUploads, UploadReceipt } from '@photofinder/shared';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/preact';
import { ApiError, type GuestApi, type UploadOptions } from '../api';
import { mockGuestApi } from '../mock';
import type { UploadQueue } from '../lib/uploadQueue';
import { itemText, UploadSheet } from './UploadSheet';

const INFO: GuestUploads = { open: true, used: 3, limit: 50, max_bytes: 40 * 1024 * 1024 };

function choose(files: File[]) {
  const input = screen.getByTestId('upload-file') as HTMLInputElement;
  Object.defineProperty(input, 'files', { value: files, configurable: true });
  fireEvent.change(input);
}

const jpeg = (name: string) => new File([new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 0, 0, 0, 0, 0, 0])], name, { type: 'image/jpeg' });

function show(overrides: Partial<GuestApi>, onSessionError = vi.fn(() => false), onClose = vi.fn()) {
  const api = mockGuestApi({ uploads: async () => INFO, ...overrides });
  render(<UploadSheet api={api} onClose={onClose} onSessionError={onSessionError} />);
  return { api, onSessionError, onClose };
}

afterEach(cleanup);

describe('UploadSheet', () => {
  it('shows the allowance', async () => {
    show({});
    const allowance = await screen.findByTestId('upload-allowance');
    expect(allowance.textContent).toContain('47 remaining');
    expect(allowance.textContent).toContain('JPEG or PNG · Up to 40 MB each');
    const input = screen.getByTestId('upload-file') as HTMLInputElement;
    expect(input.type).toBe('file');
    expect(input.accept).toBe('image/jpeg,image/png');
    expect(input.multiple).toBe(true);
    expect(screen.getByTestId('upload-done').textContent).toBe('Done');
  });

  it('says so when the album is not taking photos', async () => {
    show({ uploads: async () => ({ ...INFO, open: false }) });
    expect((await screen.findByTestId('upload-closed')).textContent).toBe('Adding photos has closed for this album.');
    expect(screen.queryByTestId('upload-file')).toBeNull();
  });

  it("shows progress and the server's message for a refused photo", async () => {
    let finish: ((r: UploadReceipt) => void) | null = null;
    let progress: UploadOptions['onProgress'];
    const uploadPhoto = vi.fn((_f: Blob, name: string, opts?: UploadOptions) => {
      if (name === 'b.jpg') return Promise.reject(new ApiError(422, 'bad_image', 'That photo could not be read.'));
      progress = opts?.onProgress;
      return new Promise<UploadReceipt>((resolve) => (finish = resolve));
    });
    show({ uploadPhoto });
    await screen.findByTestId('upload-allowance');
    choose([jpeg('a.jpg'), jpeg('b.jpg')]);
    await waitFor(() => expect(uploadPhoto).toHaveBeenCalledTimes(1));
    act(() => progress?.(4, 10));
    const [first, second] = screen.getAllByTestId('upload-item');
    const bar = first.querySelector('progress') as HTMLProgressElement;
    expect([bar.value, bar.max]).toEqual([4, 10]);
    expect(first.dataset.state).toBe('sending');
    expect(second.dataset.state).toBe('waiting');

    await act(async () => finish?.({ id: 1, used: 4, limit: 50 }));
    await waitFor(() => expect(screen.getAllByTestId('upload-item')[1].dataset.state).toBe('failed'));
    expect(screen.getAllByTestId('upload-item')[0].dataset.state).toBe('done');
    expect(screen.getAllByTestId('upload-item')[1].textContent).toContain('That photo could not be read.');
    expect(screen.getByTestId('upload-allowance').textContent).toMatch(/^4 of 50 added\./);
  });

  it('a signed-out error leaves the sheet through onSessionError', async () => {
    const signedOut = new ApiError(401, 'unauthorized', '');
    const { onSessionError } = show({ uploadPhoto: async () => Promise.reject(signedOut) }, vi.fn(() => true));
    await screen.findByTestId('upload-allowance');
    choose([jpeg('a.jpg'), jpeg('b.jpg')]);
    await waitFor(() => expect(onSessionError).toHaveBeenCalledWith(signedOut));
    expect(onSessionError).toHaveBeenCalledTimes(1);

    cleanup();
    const early = new ApiError(410, 'event_expired', 'This album has closed.');
    const second = show({ uploads: async () => Promise.reject(early) }, vi.fn(() => true));
    await waitFor(() => expect(second.onSessionError).toHaveBeenCalledWith(early));
  });

  it('one alert line when a stop fails several photos, plain text in the rows', async () => {
    const closed = new ApiError(403, 'uploads_closed', 'Adding photos has closed for this album.');
    show({ uploadPhoto: async () => Promise.reject(closed) });
    await screen.findByTestId('upload-allowance');
    choose([jpeg('a.jpg'), jpeg('b.jpg'), jpeg('c.jpg')]);
    await waitFor(() => expect(screen.getAllByTestId('upload-item').every((r) => r.dataset.state === 'failed')).toBe(true));
    const alerts = screen.getAllByRole('alert');
    expect(alerts).toHaveLength(1);
    expect(alerts[0].textContent).toBe('Adding photos has closed for this album.');
    for (const row of screen.getAllByTestId('upload-item')) {
      expect(row.textContent).toContain('Adding photos has closed for this album.');
      expect(row.querySelector('[role]')).toBeNull();
    }
  });

  it('counts photos refused one by one in the alert line', async () => {
    show({});
    await screen.findByTestId('upload-allowance');
    choose([new File(['plain text'], 'a.jpg', { type: 'image/jpeg' }), new File(['plain text'], 'b.png', { type: 'image/png' })]);
    await waitFor(() => expect(screen.getAllByTestId('upload-item')).toHaveLength(2));
    expect(screen.getByRole('alert').textContent).toBe('2 photos were not added.');
  });

  it('says when a photo waits for a turn', () => {
    const item = { id: 1, name: 'a.jpg', state: 'sending' as const, sent: 0, total: 10 };
    expect(itemText({ ...item, retrying: true })).toBe('Waiting for a turn');
    expect(itemText({ ...item, sent: 5 })).toBe('50%');
  });

  it('reopened after the limit, takes the allowance the server gives now', async () => {
    const holder: { current: UploadQueue | null } = { current: null };
    let used = 4;
    const uploadPhoto = vi.fn(async (_f: Blob, name: string) => {
      if (name === 'a.jpg') throw new ApiError(409, 'upload_limit', 'You have added the most photos this album allows (5).');
      used += 1;
      return { id: 9, used, limit: 5 };
    });
    const api = mockGuestApi({ uploads: async () => ({ ...INFO, used, limit: 5 }), uploadPhoto });
    render(<UploadSheet api={api} holder={holder} onClose={() => {}} onSessionError={() => false} />);
    await screen.findByTestId('upload-allowance');
    choose([jpeg('a.jpg')]);
    await waitFor(() => expect(screen.getByTestId('upload-item').dataset.state).toBe('failed'));
    cleanup();

    // The host rejected one of this guest's photos meanwhile.
    used = 3;
    render(<UploadSheet api={api} holder={holder} onClose={() => {}} onSessionError={() => false} />);
    await waitFor(() => expect(screen.getByTestId('upload-allowance').textContent).toMatch(/^3 of 5 added\./));
    expect((screen.getByTestId('upload-file') as HTMLInputElement).disabled).toBe(false);
    choose([jpeg('b.jpg')]);
    await waitFor(() => expect(uploadPhoto).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(screen.getAllByTestId('upload-item').map((r) => r.dataset.state)).toEqual(['failed', 'done']));
    expect(screen.getByTestId('upload-allowance').textContent).toMatch(/^4 of 5 added\./);
  });

  it('Done stops the files still waiting and closes', async () => {
    const uploadPhoto = vi.fn(() => new Promise<UploadReceipt>(() => {}));
    const { onClose } = show({ uploadPhoto });
    await screen.findByTestId('upload-allowance');
    choose([jpeg('a.jpg'), jpeg('b.jpg')]);
    await waitFor(() => expect(uploadPhoto).toHaveBeenCalledTimes(1));
    fireEvent.click(screen.getByTestId('upload-done'));
    expect(onClose).toHaveBeenCalled();
    expect(uploadPhoto).toHaveBeenCalledTimes(1);
  });
});

it('shows approval separately from visibility and refreshes without re-uploading', async () => {
  let visible = false;
  show({ uploads: async () => ({ ...INFO, receipts: [
    { id: 1, name: 'one.jpg', request_id: null, status: 'pending', visible: false },
    { id: 2, name: 'two.jpg', request_id: null, status: 'approved', visible },
  ] }) });
  await screen.findByText('Approved');
  expect(screen.getByText('Received \u00b7 Pending approval')).toBeTruthy();
  expect(screen.queryByText('In All photos')).toBeNull();
  visible = true;
  fireEvent.click(screen.getByText('Refresh status'));
  await screen.findByText('In All photos');
  expect(screen.queryByText('Approved')).toBeNull();
});

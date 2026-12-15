import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/preact';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiContext, ModelsContext } from '../api';
import { App } from '../app';
import { mockAdminApi } from '../mock';
import { DriveCallback, readDriveCallback } from './DriveLogin';
import { DrivePicker } from './DrivePicker';

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  sessionStorage.clear();
  history.replaceState(null, '', '/');
});

const button = (name: string) => screen.getByRole('button', { name });
const pick = (value: string) => fireEvent.change(screen.getByLabelText('Connection'), { target: { value } });

describe('Google Drive folders', () => {
  it('passes only the finished local import to event creation and keeps the previous path until confirmed', async () => {
    const api = mockAdminApi();
    const create = vi.spyOn(api, 'createEvent');
    const start = vi.spyOn(api, 'driveImport');
    render(<App api={api} />);
    fireEvent.click(await screen.findByTestId('new-event'));
    const folder = await screen.findByTestId<HTMLInputElement>('event-create-folder');
    fireEvent.input(screen.getByTestId('event-create-name'), { target: { value: 'Wedding' } });
    fireEvent.input(folder, { target: { value: '/original' } });
    fireEvent.click(button('Google Drive…'));
    pick('service');
    const link = 'https://drive.google.com/drive/folders/abc123?usp=sharing';
    fireEvent.input(await screen.findByLabelText('Drive folder link or ID'), { target: { value: link } });
    fireEvent.click(button('Import photos'));
    const use = await screen.findByRole('button', { name: 'Use imported photos' });
    expect(start).toHaveBeenCalledWith(link, true);
    expect(create).not.toHaveBeenCalled();
    expect(folder.value).toBe('/original');
    fireEvent.click(use);
    fireEvent.click(screen.getByTestId('event-create-submit'));
    await waitFor(() => expect(create).toHaveBeenCalledWith({ name: 'Wedding', photo_dir: '/data/.sources/google/abc123/photos', password: '' }));
  });

  it('refreshes an existing service account import without silently reusing an old success after access is lost', async () => {
    const api = mockAdminApi();
    await api.driveImport('abc123', true);
    const initial = await api.drive();
    const refresh = vi.spyOn(api, 'driveImport');
    vi.spyOn(api, 'drive').mockResolvedValueOnce(initial).mockResolvedValue({ ...initial, error: 'Access denied.' });
    const onPick = vi.fn();
    render(<ApiContext.Provider value={api}><DrivePicker value={initial.imports[0].photo_dir} onPick={onPick} /></ApiContext.Provider>);
    fireEvent.click(button('Manage Google Drive…'));
    fireEvent.click(await screen.findByRole('button', { name: 'Refresh from Drive' }));
    expect(refresh).toHaveBeenCalledWith('abc123', true);
    await screen.findByText(/Last import failed.*Access denied/);
    expect(screen.queryByText(/copied locally/)).toBeNull();
    expect(onPick).not.toHaveBeenCalled();
  });

  it.each(['desktop', 'rclone'])('uses a mounted %s directory without starting a Drive import', async method => {
    const api = mockAdminApi({ pickFolder: async () => '/mounted/photos' });
    const start = vi.spyOn(api, 'driveImport');
    const onPick = vi.fn();
    render(<ApiContext.Provider value={api}><DrivePicker value="/old" onPick={onPick} /></ApiContext.Provider>);
    fireEvent.click(button('Google Drive…'));
    pick(method);
    fireEvent.click(button('Windows picker…'));
    await waitFor(() => expect((screen.getByLabelText('Mounted photo folder') as HTMLInputElement).value).toBe('/mounted/photos'));
    expect(onPick).not.toHaveBeenCalled();
    fireEvent.click(button('Use mounted folder'));
    expect(onPick).toHaveBeenCalledWith('/mounted/photos');
    expect(start).not.toHaveBeenCalled();
  });

  it('leaves the saved folder untouched on cancel and hides imports on gallery-only hosts', async () => {
    const api = mockAdminApi();
    const onPick = vi.fn();
    const picker = <ApiContext.Provider value={api}><DrivePicker value="/saved" onPick={onPick} /></ApiContext.Provider>;
    const view = render(picker);
    fireEvent.click(button('Google Drive…'));
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Close' }));
    expect(onPick).not.toHaveBeenCalled();
    view.rerender(<ModelsContext.Provider value={{ ...await api.models(), state: 'gallery_only' }}>{picker}</ModelsContext.Provider>);
    expect(screen.queryByText('Google Drive…')).toBeNull();
  });
});

describe('Google sign-in', () => {
  it('binds the popup state to one callback and strips secrets before completing the request', async () => {
    const api = mockAdminApi();
    const status = await api.drive();
    vi.spyOn(api, 'drive').mockResolvedValue({ ...status, oauth_configured: true });
    const url = 'https://accounts.google.com/o/oauth2/v2/auth?state=r4nd0m';
    const replace = vi.fn();
    const popup = { sessionStorage, location: { replace }, close: vi.fn() } as unknown as Window;
    vi.spyOn(window, 'open').mockReturnValue(popup);
    vi.spyOn(api, 'driveStart').mockResolvedValue({ url });
    const finish = vi.spyOn(api, 'driveFinish');
    render(<ApiContext.Provider value={api}><DrivePicker value="" onPick={vi.fn()} /></ApiContext.Provider>);
    fireEvent.click(button('Google Drive…'));
    fireEvent.click(await screen.findByRole('button', { name: 'Sign in with Google' }));
    await waitFor(() => expect(replace).toHaveBeenCalledWith(url));
    const callback = '/admin/?state=r4nd0m&code=once';
    history.replaceState(null, '', callback);
    const grant = readDriveCallback()!;
    expect(location.search).toBe('');
    render(<DriveCallback api={api} {...grant} />);
    await waitFor(() => expect(finish).toHaveBeenCalledWith('once', 'r4nd0m'));
    for (const attempt of [callback, '/admin/?state=wrong&code=another', '/admin/?state=r4nd0m&error=access_denied']) {
      history.replaceState(null, '', attempt);
      expect(readDriveCallback()?.code).toBe('');
      expect(location.search).toBe('');
    }
    expect(finish).toHaveBeenCalledTimes(1);
  });
});

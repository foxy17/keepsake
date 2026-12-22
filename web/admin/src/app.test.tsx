import { APP_NAME, APP_TAGLINE, type IndexStatus, type ModelsStatus, type TunnelStatus } from '@photofinder/shared';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/preact';
import { render as preactRender } from 'preact';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiError, type AdminApi } from './api';
import { App } from './app';
import { mockAdminApi } from './mock';

function show(api: AdminApi, hash = '#/events') {
  window.location.hash = hash;
  return render(<App api={api} />);
}

function status(partial: Partial<IndexStatus>): IndexStatus {
  return { state: 'idle', total: 0, done: 0, faces: 0, errors: 0, photos_per_sec: 0, eta_secs: null, message: null, ...partial };
}

const RUNNING_TUNNEL: TunnelStatus = { state: 'running', url: 'https://a-b.trycloudflare.com', url_changed: true, error: null };

async function openTab(name: 'indexing' | 'photos' | 'sharing' | 'settings' | 'guests') {
  fireEvent.click(await screen.findByTestId(`tab-${name}`));
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  window.location.hash = '';
});

describe('brand', () => {
  it('uses the product name from one place', async () => {
    show(mockAdminApi());
    await screen.findByTestId('nav-events');
    expect(document.querySelector('.topbar .brand')?.textContent).toBe('Keepsake');
    cleanup();

    show(mockAdminApi({ state: async () => ({ can_browse_folders: true, can_pick_folder: true, needs_setup: false, authenticated: false, version: '0.1.0' }) }));
    await screen.findByText('Admin password');
    expect(document.querySelector('.auth .brand')?.textContent).toBe('Keepsake');
    expect(screen.getByText(`Type the password you chose when you set up ${APP_NAME}.`)).toBeTruthy();
    expect(screen.queryByText(APP_TAGLINE)).toBeNull();
    cleanup();

    show(mockAdminApi({ state: async () => ({ can_browse_folders: true, can_pick_folder: true, needs_setup: true, authenticated: false, version: '0.1.0' }) }));
    await screen.findByText('Set an admin password');
    expect(screen.getByText(APP_TAGLINE)).toBeTruthy();
  });

  it('titles the page "Keepsake dashboard"', async () => {
    const root = document.createElement('div');
    root.id = 'app';
    document.body.appendChild(root);
    vi.stubGlobal('fetch', () => new Promise(() => {}));
    await import('./main');
    expect(document.title).toBe('Keepsake dashboard');
    preactRender(null, root);
    root.remove();
  });
});

describe('auth', () => {
  it('shows setup when needs_setup and refuses mismatched passwords', async () => {
    const api = mockAdminApi({ state: async () => ({ can_browse_folders: true, can_pick_folder: true, needs_setup: true, authenticated: false, version: '0.1.0' }) });
    const setup = vi.spyOn(api, 'setup');
    show(api);
    expect(await screen.findByText('Set an admin password')).toBeTruthy();
    fireEvent.input(screen.getByTestId('auth-password'), { target: { value: 'secret-123' } });
    fireEvent.input(screen.getByTestId('auth-confirm'), { target: { value: 'secret-456' } });
    fireEvent.click(screen.getByTestId('auth-submit'));
    expect((await screen.findByTestId('auth-error')).textContent).toContain("The passwords don't match.");
    expect(setup).not.toHaveBeenCalled();

    fireEvent.input(screen.getByTestId('auth-confirm'), { target: { value: 'secret-123' } });
    fireEvent.click(screen.getByTestId('auth-submit'));
    await screen.findByTestId('nav-events');
    expect(setup).toHaveBeenCalledWith('secret-123');
  });

  it('shows login error on wrong_password', async () => {
    const api = mockAdminApi({
      state: async () => ({ can_browse_folders: true, can_pick_folder: true, needs_setup: false, authenticated: false, version: '0.1.0' }),
      login: async () => {
        throw new ApiError(401, 'wrong_password', 'wrong password');
      },
    });
    show(api);
    expect(await screen.findByText('Admin password')).toBeTruthy();
    expect(screen.queryByTestId('auth-confirm')).toBeNull();
    fireEvent.input(screen.getByTestId('auth-password'), { target: { value: 'nope-nope' } });
    fireEvent.click(screen.getByTestId('auth-submit'));
    expect((await screen.findByTestId('auth-error')).textContent).toBe("That password isn't right.");
  });
});

describe('events', () => {
  it('directs phone users with no events to the desktop dashboard', async () => {
    vi.stubGlobal('matchMedia', () => ({ matches: true, addEventListener() {}, removeEventListener() {} }));
    show(mockAdminApi({ events: async () => [] }));
    await screen.findByText('Open the dashboard on a computer to create your first event.');
    expect(screen.queryByRole('button', { name: 'Create event' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Browse folders…' })).toBeNull();
  });

  it('opens precomputed photos directly in gallery-only mode and keeps settings accessible', async () => {
    const api = mockAdminApi({ models: async () => ({ state: 'gallery_only', files: [], error: null, provider: null }) });
    show(api, '#/events/1');
    expect((await screen.findByTestId('models-banner')).textContent).toContain('Gallery-only mode');
    await screen.findByTestId('photos-summary');
    expect(screen.queryByTestId('tab-indexing')).toBeNull();
    expect(screen.queryByTestId('event-counts')).toBeNull();
    expect(screen.queryByTestId('event-folder')).toBeNull();
    await openTab('settings');
    expect(await screen.findByTestId('setting-name')).toBeTruthy();
  });

  it('shows the event summary only on Indexing and keeps the event name on every tab', async () => {
    const api = mockAdminApi();
    const event = await api.event(1);
    show(api, '#/events/1');
    await screen.findByTestId('event-counts');
    for (const tab of ['photos', 'uploads', 'people', 'sharing', 'settings', 'guests']) {
      fireEvent.click(screen.getByTestId('tab-' + tab));
      expect(screen.queryByTestId('event-counts')).toBeNull();
      expect(screen.queryByTestId('event-folder')).toBeNull();
      expect(screen.queryByText('Rename event')).toBeNull();
      expect(screen.getByRole('heading', { name: event.name, level: 1 })).toBeTruthy();
    }
    await openTab('indexing');
    expect(screen.getByTestId('event-folder').textContent).toContain(event.photo_dir);
    expect(screen.getByTestId('event-counts').textContent).toContain('photos');
  });

  it('opens the event name editor and saves without changing the link', async () => {
    const api = mockAdminApi();
    const original = await api.event(1);
    show(api, '#/events/1');
    fireEvent.click(await screen.findByRole('button', { name: 'Rename event' }));
    const input = await screen.findByTestId('setting-name');
    await waitFor(() => expect(document.activeElement).toBe(input));
    fireEvent.input(input, { target: { value: 'New reception name' } });
    fireEvent.click(screen.getByTestId('setting-details-save'));
    await screen.findByRole('heading', { name: 'New reception name' });
    expect((await api.event(1)).slug).toBe(original.slug);
  });

  it('navigates server folders without changing the path until confirmed', async () => {
    const folders = vi.fn(async (path = '/home') => {
      if (path === '/missing') throw new Error('Missing folder');
      return { path, parent: '/', folders: path === '/home' ? ['/home/Party'] : [], drives: ['/'] };
    });
    show(mockAdminApi({
      folders,
      state: async () => ({ can_browse_folders: true, can_pick_folder: false, needs_setup: false, authenticated: true, version: '0.4.0' }),
    }));
    fireEvent.click(await screen.findByTestId('new-event'));
    const input = await screen.findByTestId<HTMLInputElement>('event-create-folder');
    expect(screen.queryByRole('button', { name: 'Windows picker…' })).toBeNull();
    fireEvent.input(input, { target: { value: '/missing' } });
    fireEvent.click(screen.getByRole('button', { name: 'Browse folders…' }));
    await screen.findByText('Missing folder');
    fireEvent.click(screen.getByRole('button', { name: 'Home' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Party' }));
    await screen.findByText('/home/Party');
    expect(input.value).toBe('/missing');
    fireEvent.click(screen.getByRole('button', { name: 'Use this folder' }));
    expect(input.value).toBe('/home/Party');
  });

  it('keeps the current photo path when the Windows picker is cancelled', async () => {
    const pickFolder = vi.fn().mockResolvedValueOnce('D:\\Photos\\Party').mockResolvedValueOnce(null);
    show(mockAdminApi({ pickFolder }));
    fireEvent.click(await screen.findByTestId('new-event'));
    const input = await screen.findByTestId<HTMLInputElement>('event-create-folder');
    fireEvent.click(screen.getByRole('button', { name: 'Windows picker…' }));
    await waitFor(() => expect(input.value).toBe('D:\\Photos\\Party'));
    fireEvent.click(screen.getByRole('button', { name: 'Windows picker…' }));
    await screen.findByRole('button', { name: 'Windows picker…' });
    expect(input.value).toBe('D:\\Photos\\Party');
    expect(pickFolder).toHaveBeenCalledTimes(2);
  });

  it.each(['henna', ''])('creates and lists an event with guest password %j', async (password) => {
    const api = mockAdminApi();
    const create = vi.spyOn(api, 'createEvent');
    show(api);
    fireEvent.click(await screen.findByTestId('new-event'));
    fireEvent.input(screen.getByTestId('event-create-name'), { target: { value: 'Mehndi Afternoon' } });
    fireEvent.input(screen.getByLabelText('Photo folder on this computer'), { target: { value: 'D:\\Photos\\Mehndi' } });
    if (password) fireEvent.input(screen.getByTestId('event-create-password'), { target: { value: password } });
    fireEvent.click(screen.getByTestId('event-create-submit'));
    await waitFor(() => {
      const names = screen.getAllByTestId('event-card').map((c) => c.textContent);
      expect(names.some((n) => n?.includes('Mehndi Afternoon'))).toBe(true);
    });
    expect(create).toHaveBeenCalledWith({ name: 'Mehndi Afternoon', photo_dir: 'D:\\Photos\\Mehndi', password });
  });

  it('shows the folder_not_found message', async () => {
    const api = mockAdminApi({
      createEvent: async () => {
        throw new ApiError(422, 'folder_not_found', 'folder not found');
      },
    });
    show(api);
    fireEvent.click(await screen.findByTestId('new-event'));
    fireEvent.input(screen.getByTestId('event-create-name'), { target: { value: 'Mehndi' } });
    fireEvent.input(screen.getByTestId('event-create-folder'), { target: { value: 'Z:\\nowhere' } });
    fireEvent.input(screen.getByTestId('event-create-password'), { target: { value: 'henna' } });
    fireEvent.click(screen.getByTestId('event-create-submit'));
    expect((await screen.findByTestId('event-create-error')).textContent).toBe("That folder doesn't exist on this computer.");
  });
});

describe('indexing', () => {
  it('labels the index button by state', async () => {
    const cases: [IndexStatus, number, string][] = [
      [status({ state: 'idle' }), 2, 'Start indexing'],
      [status({ state: 'paused', total: 300, done: 120, faces: 200 }), 1, 'Resume'],
      [status({ state: 'done', total: 300, done: 300, faces: 512 }), 1, 'Rescan folder'],
      [status({ state: 'idle', total: 300, done: 300, faces: 512 }), 1, 'Rescan folder'],
    ];
    for (const [st, id, label] of cases) {
      show(mockAdminApi({ indexStatus: async () => st }), `#/events/${id}`);
      await waitFor(() => expect(screen.getByTestId('index-start').textContent).toBe(label));
      expect(screen.queryByTestId('index-pause')).toBeNull();
      cleanup();
    }
  });

  it('renders running progress "120 of 300 files checked" with "512 faces found · 2 min 5 s left"', async () => {
    const api = mockAdminApi({
      indexStatus: async () => status({ state: 'running', total: 300, done: 120, faces: 512, eta_secs: 125, photos_per_sec: 2 }),
    });
    const command = vi.spyOn(api, 'indexCommand');
    show(api, '#/events/1');
    await waitFor(() => expect(screen.getByTestId('index-status').textContent).toBe('120 of 300 files checked'));
    expect(screen.getByTestId('index-detail').textContent).toBe('512 faces found · 2 min 5 s left');
    expect(screen.queryByTestId('index-start')).toBeNull();
    fireEvent.click(screen.getByTestId('index-pause'));
    await waitFor(() => expect(command).toHaveBeenCalledWith(1, 'pause'));
  });

  it('retries a failed download in place and updates the active provider', async () => {
    const api = mockAdminApi();
    let failed = true;
    vi.spyOn(api, 'models').mockImplementation(async () => failed
      ? { state: 'error', files: [], provider: null, error: 'Download failed: timed out' }
      : { state: 'ready', files: [], provider: 'cpu', error: null });
    const patch = api.patchSettings;
    api.patchSettings = async (change) => {
      failed = false;
      return patch(change);
    };
    show(api, '#/settings');
    expect((await screen.findByTestId('models-banner')).textContent).toContain('Download failed');
    fireEvent.click(await screen.findByRole('button', { name: 'Retry face recognition' }));
    await screen.findByText(/Currently running on: cpu/);
    expect(screen.queryByTestId('models-banner')).toBeNull();
  });

  it('disables indexing until models are ready and shows download progress', async () => {
    const downloading: ModelsStatus = {
      state: 'downloading',
      files: [
        { name: 'scrfd_10g_bnkps.onnx', done: 17_000_000, total: 17_000_000 },
        { name: 'glintr100.onnx', done: 33_000_000, total: 260_000_000 },
      ],
      provider: null,
      error: null,
    };
    const api = mockAdminApi({ models: async () => downloading, indexStatus: async () => status({ state: 'idle' }) });
    const command = vi.spyOn(api, 'indexCommand');
    show(api, '#/events/2');
    await waitFor(() => expect(screen.getByTestId('models-banner').textContent).toContain('Downloading face recognition files… 50 / 277 MB'));
    const start = await screen.findByTestId('index-start');
    expect((start as HTMLButtonElement).disabled).toBe(true);
    expect(start.getAttribute('aria-describedby')).toBe('index-start-reason');
    expect(screen.getByTestId('index-start-reason').textContent).toBe('Face recognition is still getting ready.');
    fireEvent.click(start);
    expect(command).not.toHaveBeenCalled();
  });

  it('lists index errors', async () => {
    const api = mockAdminApi({
      indexStatus: async () => status({ state: 'done', total: 300, done: 300, faces: 512, errors: 2 }),
      indexErrors: async () => [
        { rel_path: 'DSC_0001.jpg', message: 'not a valid JPEG', ts: 1_765_000_000 },
        { rel_path: 'party/IMG_77.png', message: 'file is truncated', ts: 1_765_000_000 },
      ],
    });
    show(api, '#/events/1');
    await waitFor(() => expect(screen.getByTestId('index-status').textContent).toBe('Done · 300 photos indexed · 512 faces'));
    const toggle = screen.getByTestId('index-errors-toggle');
    expect(toggle.textContent).toBe('2 files skipped');
    fireEvent.click(toggle);
    expect(toggle.getAttribute('aria-expanded')).toBe('true');
    const list = await screen.findByTestId('index-errors');
    expect(list.textContent).toContain('DSC_0001.jpg');
    expect(list.textContent).toContain('party/IMG_77.png');
    expect(list.textContent).toContain('file is truncated');
  });
});

describe('sharing', () => {
  it('shows the share link, QR and link-changed notice', async () => {
    show(mockAdminApi({ tunnel: async () => RUNNING_TUNNEL }), '#/events/1');
    await openTab('sharing');
    await waitFor(() => expect(screen.getByTestId('share-link').textContent).toBe('https://a-b.trycloudflare.com/e/asha-rohan/'));
    const qr = screen.getByTestId('share-qr');
    expect(qr.getAttribute('data-value')).toBe('https://a-b.trycloudflare.com/e/asha-rohan/');
    expect(qr.querySelector('svg')).toBeTruthy();
    expect(screen.getByTestId('link-changed-notice').textContent).toContain(
      'Your public link changed since you last shared it. Re-share the new link.',
    );
    expect(screen.getByTestId('tunnel-stop')).toBeTruthy();
    expect(screen.queryByTestId('tunnel-start')).toBeNull();
  });

  it('adds #pw= to the QR link when a password is typed', async () => {
    show(mockAdminApi({ tunnel: async () => RUNNING_TUNNEL }), '#/events/1');
    await openTab('sharing');
    await screen.findByTestId('share-link');
    fireEvent.input(screen.getByLabelText('Optional guest password'), { target: { value: 'rose garden' } });
    await waitFor(() =>
      expect(screen.getByTestId('share-qr').getAttribute('data-value')).toBe(
        'https://a-b.trycloudflare.com/e/asha-rohan/#pw=rose%20garden',
      ),
    );
    expect(screen.getByTestId('share-link').textContent).toBe('https://a-b.trycloudflare.com/e/asha-rohan/');
    expect(screen.getByTestId('share-invite-text').textContent).toContain('enter the password rose garden');
  });

  it('acks the tunnel when the link is copied', async () => {
    const writeText = vi.fn(async () => undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    const api = mockAdminApi({ tunnel: async () => RUNNING_TUNNEL });
    const ack = vi.spyOn(api, 'tunnelAck');
    show(api, '#/events/1');
    await openTab('sharing');
    await screen.findByTestId('link-changed-notice');
    fireEvent.click(screen.getByTestId('share-copy-link'));
    await waitFor(() => expect(ack).toHaveBeenCalledTimes(1));
    expect(writeText).toHaveBeenCalledWith('https://a-b.trycloudflare.com/e/asha-rohan/');
    await waitFor(() => expect(screen.queryByTestId('link-changed-notice')).toBeNull());

    fireEvent.click(screen.getByTestId('share-copy-invite'));
    await waitFor(() => expect(ack).toHaveBeenCalledTimes(2));
    expect(writeText).toHaveBeenLastCalledWith(expect.stringContaining('The photos from Asha & Rohan are ready.'));
  });

  it('starts the public link', async () => {
    const api = mockAdminApi();
    const command = vi.spyOn(api, 'tunnelCommand');
    show(api, '#/events/1');
    await openTab('sharing');
    fireEvent.click(await screen.findByTestId('tunnel-start'));
    await waitFor(() => expect(command).toHaveBeenCalledWith('start'));
    expect(await screen.findByTestId('tunnel-stop')).toBeTruthy();
  });
});

describe('photos', () => {
  const tiles = () => screen.getAllByTestId('admin-photo');
  const idOf = (el: HTMLElement) => Number(el.getAttribute('data-photo-id'));
  const summary = () => screen.getByTestId('photos-summary').textContent;
  const statusText = () => screen.getByTestId('photos-status').textContent;

  async function openPhotos(api: AdminApi) {
    show(api, '#/events/1');
    await openTab('photos');
    return screen.findAllByTestId('admin-photo');
  }

  it('marks photos that are not shared and toggles one', async () => {
    const api = mockAdminApi();
    const set = vi.spyOn(api, 'setExclusion');
    const [first] = await openPhotos(api);
    const id = idOf(first);
    expect(summary()).toBe('300 photos');
    expect(first.getAttribute('data-excluded')).toBe('false');

    fireEvent.click(within(first).getByTestId('photo-toggle'));
    await waitFor(() => expect(set).toHaveBeenCalledWith(1, { excluded: true, photo_ids: [id], folder: null }));
    await waitFor(() => expect(tiles()[0].getAttribute('data-excluded')).toBe('true'));
    expect(tiles()[0].textContent).toContain('Not shared');
    await waitFor(() => expect(summary()).toBe('300 photos · 1 not shared'));
    expect(statusText()).toBe('1 photo is no longer shared.');
    // The corner toggle leaves the selection alone.
    expect((screen.getByTestId('photos-exclude-selected') as HTMLButtonElement).disabled).toBe(true);

    fireEvent.click(within(tiles()[0]).getByTestId('photo-toggle'));
    await waitFor(() => expect(set).toHaveBeenLastCalledWith(1, { excluded: false, photo_ids: [id], folder: null }));
    await waitFor(() => expect(summary()).toBe('300 photos'));
    expect(tiles()[0].getAttribute('data-excluded')).toBe('false');
    expect(tiles()[0].textContent).not.toContain('Not shared');
    expect(statusText()).toBe('1 photo is shared again.');
  });

  it('excludes a selection made with a shift-click range', async () => {
    const api = mockAdminApi();
    const set = vi.spyOn(api, 'setExclusion');
    const all = await openPhotos(api);
    fireEvent.click(all[1]);
    fireEvent.click(all[4], { shiftKey: true });
    expect(screen.getByTestId('photos-selection').textContent).toContain('4 selected');
    const button = screen.getByTestId('photos-exclude-selected');
    expect(button.textContent).toBe('Hide 4 photos');
    // None of the four is hidden yet, so there is nothing to share again.
    expect((screen.getByTestId('photos-include-selected') as HTMLButtonElement).disabled).toBe(true);

    fireEvent.click(button);
    const ids = all.slice(1, 5).map(idOf);
    await waitFor(() => expect(set).toHaveBeenCalledWith(1, { excluded: true, photo_ids: ids, folder: null }));
    await waitFor(() => expect((screen.getByTestId('photos-exclude-selected') as HTMLButtonElement).disabled).toBe(true));
    await waitFor(() => expect(summary()).toBe('300 photos · 4 not shared'));
    // The range holds the mock's cover (photo 3), so the cover is withdrawn too.
    expect(statusText()).toBe('4 photos are no longer shared. The cover photo was one of them, so this event has no cover now.');
    expect(tiles().filter((t) => t.getAttribute('data-excluded') === 'true').map(idOf)).toEqual(ids);
  });

  it('a shift-click range starts at the photo last clicked, after a toggle removed a tile before it', async () => {
    const api = mockAdminApi();
    await api.setExclusion(1, { excluded: true, photo_ids: [5, 9, 30, 40], folder: null });
    const set = vi.spyOn(api, 'setExclusion');
    await openPhotos(api);
    fireEvent.change(screen.getByTestId('photos-filter'), { target: { value: 'excluded' } });
    await waitFor(() => expect(tiles().map(idOf)).toEqual([5, 9, 30, 40]));
    const tile = (id: number) => tiles().find((t) => idOf(t) === id)!;

    fireEvent.click(tile(30));
    // Sharing 5 again drops it from "Not shared": every tile after it moves up one place.
    fireEvent.click(within(tile(5)).getByTestId('photo-toggle'));
    await waitFor(() => expect(tiles().map(idOf)).toEqual([9, 30, 40]));
    fireEvent.click(tile(9), { shiftKey: true });

    expect(screen.getByTestId('photos-selection').textContent).toContain('2 selected');
    fireEvent.click(screen.getByTestId('photos-include-selected'));
    await waitFor(() => expect(set).toHaveBeenLastCalledWith(1, { excluded: false, photo_ids: [9, 30], folder: null }));
  });

  it('a shift-click is a plain click when the last clicked photo has left the page', async () => {
    const api = mockAdminApi();
    await api.setExclusion(1, { excluded: true, photo_ids: [5, 9, 30], folder: null });
    await openPhotos(api);
    fireEvent.change(screen.getByTestId('photos-filter'), { target: { value: 'excluded' } });
    await waitFor(() => expect(tiles().map(idOf)).toEqual([5, 9, 30]));
    const tile = (id: number) => tiles().find((t) => idOf(t) === id)!;

    fireEvent.click(tile(5));
    fireEvent.click(within(tile(5)).getByTestId('photo-toggle'));
    await waitFor(() => expect(tiles().map(idOf)).toEqual([9, 30]));
    fireEvent.click(tile(30), { shiftKey: true });

    expect(screen.getByTestId('photos-selection').textContent).toContain('1 selected');
    expect(tile(30).className).toContain('selected');
    expect(tile(9).className).not.toContain('selected');
  });

  it('clears the selection', async () => {
    const all = await openPhotos(mockAdminApi());
    fireEvent.click(all[0]);
    fireEvent.click(all[2]);
    expect(screen.getByTestId('photos-exclude-selected').textContent).toBe('Hide 2 photos');
    fireEvent.click(all[2]);
    expect(screen.getByTestId('photos-exclude-selected').textContent).toBe('Hide 1 photo');
    fireEvent.click(screen.getByTestId('photos-clear'));
    expect((screen.getByTestId('photos-exclude-selected') as HTMLButtonElement).disabled).toBe(true);
  });

  it('select all on page, then share again', async () => {
    const api = mockAdminApi();
    await api.setExclusion(1, { excluded: true, photo_ids: [5, 9, 30], folder: null });
    const set = vi.spyOn(api, 'setExclusion');
    await openPhotos(api);
    expect(summary()).toBe('300 photos · 3 not shared');
    fireEvent.change(screen.getByTestId('photos-filter'), { target: { value: 'excluded' } });
    await waitFor(() => expect(tiles()).toHaveLength(3));
    fireEvent.click(screen.getByTestId('photos-select-page'));
    fireEvent.click(screen.getByTestId('photos-include-selected'));
    await waitFor(() => expect(set).toHaveBeenCalledWith(1, { excluded: false, photo_ids: [5, 9, 30], folder: null }));
    expect(set).toHaveBeenCalledTimes(1);
    expect(await screen.findByText('Every photo is shared with guests.')).toBeTruthy();
    expect(screen.queryAllByTestId('admin-photo')).toHaveLength(0);
    expect(summary()).toBe('300 photos');
    expect(statusText()).toBe('3 photos are shared again.');
  });

  it('sets and previews a single shared photo as the event banner', async () => {
    const api = mockAdminApi();
    await api.setExclusion(1, { excluded: true, photo_ids: [2], folder: null });
    const patch = vi.spyOn(api, 'patchEvent');
    const [shared, excluded] = await openPhotos(api);
    const set = screen.getByTestId<HTMLButtonElement>('photos-set-banner');
    fireEvent.click(excluded);
    expect(set.disabled).toBe(true);
    fireEvent.click(shared);
    expect(set.disabled).toBe(true);
    fireEvent.click(excluded);
    fireEvent.click(set);
    expect(patch).toHaveBeenCalledWith(1, { cover_photo_id: 1 });
    await screen.findByTestId('cover-preview');
    expect(shared.textContent).toContain('Banner');
    expect(set.disabled).toBe(true);
  });

  it('pages through the photos and clears the selection on a page change', async () => {
    const api = mockAdminApi();
    const photos = vi.spyOn(api, 'eventPhotos');
    const all = await openPhotos(api);
    expect(all).toHaveLength(200);
    fireEvent.click(all[0]);
    fireEvent.click(within(screen.getByTestId('photos-pager-top')).getByTestId('photos-next'));
    await waitFor(() => expect(photos).toHaveBeenLastCalledWith(1, expect.objectContaining({ offset: 200, limit: 200 })));
    await waitFor(() => expect(idOf(tiles()[0])).toBe(201));
    expect((screen.getByTestId('photos-exclude-selected') as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(within(screen.getByTestId('photos-pager-top')).getByTestId('photos-prev'));
    await waitFor(() => expect(idOf(tiles()[0])).toBe(1));
  });

  it('repeats the pager below the grid and scrolls back to the top of the grid from it', async () => {
    const scroll = vi.fn();
    Element.prototype.scrollIntoView = scroll;
    try {
      await openPhotos(mockAdminApi());
      const bottom = screen.getByTestId('photos-pager-bottom');
      expect(bottom.textContent).toContain('1–200 of 300');
      fireEvent.click(within(bottom).getByTestId('photos-next'));
      await waitFor(() => expect(idOf(tiles()[0])).toBe(201));
      expect(scroll).toHaveBeenCalledTimes(1);
      expect(scroll.mock.instances[0]).toBe(document.querySelector('.photo-grid'));
      expect(screen.getByTestId('photos-pager-top').textContent).toContain('201–300 of 300');

      fireEvent.click(within(screen.getByTestId('photos-pager-top')).getByTestId('photos-prev'));
      await waitFor(() => expect(idOf(tiles()[0])).toBe(1));
      // The top pager is already in view.
      expect(scroll).toHaveBeenCalledTimes(1);
    } finally {
      delete (Element.prototype as Partial<Element>).scrollIntoView;
    }
  });

  it('clears the status line when the filter, folder or page changes', async () => {
    const all = await openPhotos(mockAdminApi());
    const toggle = async () => {
      fireEvent.click(within(tiles()[0]).getByTestId('photo-toggle'));
      await waitFor(() => expect(statusText()).not.toBe(''));
    };
    await toggle();
    fireEvent.change(screen.getByTestId('photos-filter'), { target: { value: 'shared' } });
    expect(statusText()).toBe('');

    await waitFor(() => expect(tiles().length).toBeGreaterThan(0));
    await toggle();
    fireEvent.change(await screen.findByTestId('photos-folder'), { target: { value: 'family' } });
    expect(statusText()).toBe('');

    fireEvent.change(screen.getByTestId('photos-folder'), { target: { value: '' } });
    fireEvent.change(screen.getByTestId('photos-filter'), { target: { value: 'all' } });
    await waitFor(() => expect(tiles()).toHaveLength(all.length));
    await toggle();
    fireEvent.click(within(screen.getByTestId('photos-pager-top')).getByTestId('photos-next'));
    expect(statusText()).toBe('');
  });

  it('shows "Select all on this page" as a secondary button', async () => {
    await openPhotos(mockAdminApi());
    const button = screen.getByTestId('photos-select-page');
    expect(button.className.split(' ')).toEqual(['btn', 'small']);
  });

  it('filters by folder and excludes the folder', async () => {
    const api = mockAdminApi();
    await api.patchEvent(1, { cover_photo_id: 50 });
    const set = vi.spyOn(api, 'setExclusion');
    const photos = vi.spyOn(api, 'eventPhotos');
    await openPhotos(api);
    const folder = (await screen.findByTestId('photos-folder')) as HTMLSelectElement;
    await waitFor(() => expect([...folder.options].map((o) => o.textContent)).toEqual(['Every folder', 'family (20, 0 not shared)']));
    expect(screen.queryByTestId('photos-folder-exclude')).toBeNull();

    fireEvent.change(folder, { target: { value: 'family' } });
    await waitFor(() => expect(photos).toHaveBeenLastCalledWith(1, expect.objectContaining({ folder: 'family' })));
    await waitFor(() => expect(tiles()).toHaveLength(20));
    expect(screen.getByText('Photos added to this folder later are shared until you mark them.')).toBeTruthy();
    expect(screen.getByTestId('photos-folder-include').textContent).toBe('Share this folder again');

    fireEvent.click(screen.getByTestId('photos-folder-exclude'));
    await waitFor(() => expect(set).toHaveBeenCalledWith(1, { excluded: true, photo_ids: [], folder: 'family' }));
    await waitFor(() => expect(statusText()).toBe('20 photos are no longer shared.'));
    await waitFor(() => expect(folder.options[1].textContent).toBe('family (20, 20 not shared)'));
    expect(summary()).toBe('300 photos · 20 not shared');
  });

  it('asks before sharing a folder again, since that undoes photos marked one by one', async () => {
    const api = mockAdminApi();
    await api.setExclusion(1, { excluded: true, photo_ids: [2, 7], folder: null });
    const set = vi.spyOn(api, 'setExclusion');
    await openPhotos(api);
    const folder = (await screen.findByTestId('photos-folder')) as HTMLSelectElement;
    await waitFor(() => expect(folder.options[1]?.textContent).toBe('family (20, 2 not shared)'));
    fireEvent.change(folder, { target: { value: 'family' } });
    await waitFor(() => expect(tiles()).toHaveLength(20));

    fireEvent.click(screen.getByTestId('photos-folder-include'));
    const dialog = screen.getByRole('dialog');
    expect(dialog.getAttribute('aria-label')).toBe('Share this folder again?');
    expect(dialog.textContent).toContain('This shares all 20 photos in "family" with guests. 2 of them are not shared now');
    fireEvent.click(within(dialog).getByTestId('dialog-cancel'));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(set).not.toHaveBeenCalled();

    fireEvent.click(screen.getByTestId('photos-folder-include'));
    fireEvent.click(within(screen.getByRole('dialog')).getByTestId('dialog-confirm'));
    await waitFor(() => expect(set).toHaveBeenCalledWith(1, { excluded: false, photo_ids: [], folder: 'family' }));
    expect(screen.queryByRole('dialog')).toBeNull();
    await waitFor(() => expect(statusText()).toBe('2 photos are shared again.'));
    await waitFor(() => expect(folder.options[1].textContent).toBe('family (20, 0 not shared)'));
  });

  it('shares a folder with nothing withheld without asking', async () => {
    const api = mockAdminApi();
    const set = vi.spyOn(api, 'setExclusion');
    await openPhotos(api);
    const folder = (await screen.findByTestId('photos-folder')) as HTMLSelectElement;
    await waitFor(() => expect(folder.options[1]?.textContent).toBe('family (20, 0 not shared)'));
    fireEvent.change(folder, { target: { value: 'family' } });
    fireEvent.click(screen.getByTestId('photos-folder-include'));
    expect(screen.queryByRole('dialog')).toBeNull();
    await waitFor(() => expect(set).toHaveBeenCalledWith(1, { excluded: false, photo_ids: [], folder: 'family' }));
  });

  it('says when the cover was withdrawn', async () => {
    const api = mockAdminApi();
    const all = await openPhotos(api);
    const cover = all.find((t) => idOf(t) === 3)!;
    fireEvent.click(within(cover).getByTestId('photo-toggle'));
    await waitFor(() =>
      expect(statusText()).toBe('1 photo is no longer shared. The cover photo was one of them, so this event has no cover now.'),
    );
    expect((await api.event(1)).cover_photo_id).toBeNull();
  });

  it('subtitles the event with the not-shared count', async () => {
    const api = mockAdminApi();
    await api.setExclusion(1, { excluded: true, photo_ids: [5, 9], folder: null });
    show(api, '#/events/1');
    await waitFor(() => expect(document.querySelector('.page-head p')?.textContent).toContain('4 guests · 2 not shared'));
  });

  it('edits highlights from Photos without losing the current selection', async () => {
    const api = mockAdminApi();
    show(api, '#/events/1');
    await openTab('photos');
    const tiles = await screen.findAllByTestId('admin-photo');
    fireEvent.click(tiles[1]);
    fireEvent.click(screen.getByTestId('edit-highlights'));
    const [pick] = await screen.findAllByTestId('highlight-option');
    fireEvent.click(pick);
    fireEvent.click(screen.getByText('Save and enable'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(await api.highlights(1)).toEqual({ enabled: true, ids: [Number(pick.dataset.photoId)] });
    expect(screen.getByTestId('photos-selected').textContent).toContain('1 selected');
    await openTab('settings');
    expect(await screen.findByText('Edit highlights (1)')).toBeTruthy();
  });

  it('keeps the highlight selection when the owner hides the tab', async () => {
    const api = mockAdminApi();
    show(api, '#/events/1');
    await openTab('settings');
    const toggle = await screen.findByLabelText('Show highlights') as HTMLInputElement;
    expect(toggle.checked).toBe(false);
    fireEvent.click(toggle);
    const [photo] = await screen.findAllByTestId('highlight-option');
    const id = Number(photo.dataset.photoId);
    const save = screen.getByText('Save and enable') as HTMLButtonElement;
    expect(save.disabled).toBe(true);
    fireEvent.click(photo);
    fireEvent.click(save);
    await waitFor(() => expect(toggle.checked).toBe(true));
    expect(await api.highlights(1)).toEqual({ enabled: true, ids: [id] });
    fireEvent.click(toggle);
    await waitFor(() => expect(toggle.checked).toBe(false));
    expect(await api.highlights(1)).toEqual({ enabled: false, ids: [id] });
  });

  it('filters a camera minute and the corresponding local file minute, then cancels without publishing', async () => {
    const api = mockAdminApi();
    const search = vi.spyOn(api, 'highlightPhotos');
    const save = vi.spyOn(api, 'saveHighlights');
    show(api, '#/events/1');
    await openTab('settings');
    fireEvent.click(await screen.findByText('Choose photos'));
    const picker = within(await screen.findByRole('dialog', { name: 'Choose highlights' }));
    fireEvent.click((await picker.findAllByTestId('highlight-option'))[0]);
    fireEvent.click(picker.getByText('Time range'));
    const minute = '2026-06-19T18:30';
    fireEvent.input(picker.getByLabelText('From'), { target: { value: minute } });
    fireEvent.input(picker.getByLabelText('Through'), { target: { value: minute } });
    const camera = Date.UTC(2026, 5, 19, 18, 30) / 1000;
    const file = new Date(2026, 5, 19, 18, 30).getTime() / 1000;
    await waitFor(() => expect(search).toHaveBeenLastCalledWith(1, expect.objectContaining({
      offset: 0, camera_from: camera, camera_until: camera + 60, file_from: file, file_until: file + 60,
    })));
    fireEvent.click(picker.getByText('Cancel'));
    expect(save).not.toHaveBeenCalled();
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('keeps an unsaved highlights edit available for retry without replacing the published picks', async () => {
    const api = mockAdminApi();
    const [oldPhoto, newPhoto] = (await api.eventPhotos(1, { filter: 'shared' })).items;
    const original = { enabled: true, ids: [oldPhoto.id] };
    await api.saveHighlights(1, original);
    vi.spyOn(api, 'saveHighlights').mockRejectedValueOnce(new ApiError(503, 'busy', 'Try saving again.'));
    show(api, '#/events/1');
    await openTab('settings');
    fireEvent.click(await screen.findByText('Edit highlights (1)'));
    const options = await screen.findAllByTestId('highlight-option');
    const option = (id: number) => options.find((el) => Number(el.dataset.photoId) === id)!;
    fireEvent.click(option(oldPhoto.id));
    fireEvent.click(option(newPhoto.id));
    const panel = within(screen.getByRole('region', { name: 'Highlights' }));
    fireEvent.click(panel.getByText('Save changes'));
    expect((await panel.findByRole('alert')).textContent).toBe('Try saving again.');
    expect(await api.highlights(1)).toEqual(original);
    expect(option(oldPhoto.id).getAttribute('aria-pressed')).toBe('false');
    expect(option(newPhoto.id).getAttribute('aria-pressed')).toBe('true');
    fireEvent.click(panel.getByText('Save changes'));
    await panel.findByText('Edit highlights (1)');
    expect(panel.queryByRole('alert')).toBeNull();
    expect(await api.highlights(1)).toEqual({ enabled: true, ids: [newPhoto.id] });
  });

  it('cover picker offers only shared photos', async () => {
    const api = mockAdminApi();
    await api.setExclusion(1, { excluded: true, photo_ids: [7], folder: null });
    const photos = vi.spyOn(api, 'eventPhotos');
    show(api, '#/events/1');
    await openTab('settings');
    const picker = await screen.findByTestId('cover-picker');
    fireEvent.click(within(picker).getByTestId('cover-choose'));
    await waitFor(() => expect(photos).toHaveBeenCalledWith(1, expect.objectContaining({ filter: 'shared' })));
    await waitFor(() => expect(picker.querySelector('[data-photo-id="6"]')).toBeTruthy());
    expect(picker.querySelector('[data-photo-id="7"]')).toBeNull();
  });
});

describe('appearance', () => {
  it('saves the dashboard theme for this browser', async () => {
    show(mockAdminApi(), '#/settings');
    fireEvent.click(await screen.findByRole('radio', { name: 'Nocturne' }));
    expect(document.documentElement.dataset.theme).toBe('nocturne');
    expect(localStorage.getItem('keepsake.dashboard.theme')).toBe('nocturne');
    localStorage.clear();
    delete document.documentElement.dataset.theme;
  });

  it('restores the saved event theme if a change fails', async () => {
    const api = mockAdminApi();
    vi.spyOn(api, 'patchEvent').mockRejectedValue(new Error('Offline'));
    show(api, '#/events/1');
    await openTab('settings');
    fireEvent.click(await screen.findByRole('radio', { name: 'Blush' }));
    expect((await screen.findByTestId('setting-saved')).textContent).toContain('Not saved');
    expect((screen.getByRole('radio', { name: 'Ledger' }) as HTMLInputElement).checked).toBe(true);
  });
});

describe('event settings', () => {
  it('patches event settings', async () => {
    const api = mockAdminApi();
    const patch = vi.spyOn(api, 'patchEvent');
    show(api, '#/events/1');
    await openTab('settings');
    fireEvent.change(await screen.findByTestId('setting-threshold'), { target: { value: '0.35' } });
    await waitFor(() => expect(patch).toHaveBeenLastCalledWith(1, { match_threshold: 0.35 }));
    expect(screen.getByText('More possible matches')).toBeTruthy();
    expect(screen.getByText('Fewer, closer matches')).toBeTruthy();
    fireEvent.change(screen.getByTestId('setting-download-mode'), { target: { value: 'previews' } });
    await waitFor(() => expect(patch).toHaveBeenLastCalledWith(1, { download_mode: 'previews' }));
    fireEvent.change(screen.getByTestId('setting-status'), { target: { value: 'locked' } });
    await waitFor(() => expect(patch).toHaveBeenLastCalledWith(1, { status: 'locked' }));
    fireEvent.click(screen.getByTestId('setting-allow-all'));
    await waitFor(() => expect(patch).toHaveBeenLastCalledWith(1, { allow_all_photos: false }));
    fireEvent.change(screen.getByTestId('setting-entry-phone'), { target: { value: 'required' } });
    await waitFor(() => expect(patch).toHaveBeenLastCalledWith(1, { entry_fields: { phone: 'required', email: 'hidden' } }));
    fireEvent.change(screen.getByTestId('setting-entry-email'), { target: { value: 'optional' } });
    await waitFor(() => expect(patch).toHaveBeenLastCalledWith(1, { entry_fields: { phone: 'required', email: 'optional' } }));
  });

  it('keeps a toggled checkbox as clicked while it saves, even with an earlier saved note showing', async () => {
    const api = mockAdminApi();
    const real = api.patchEvent.bind(api);
    let release: () => void = () => {};
    show(api, '#/events/1');
    await openTab('settings');
    const allowAll = (await screen.findByTestId('setting-allow-all')) as HTMLInputElement;
    fireEvent.click(allowAll);
    expect((await screen.findByTestId('setting-saved')).textContent).toBe('Browsing setting saved.');
    expect(allowAll.checked).toBe(false);

    // Hold the second save open, then let pending renders run.
    vi.spyOn(api, 'patchEvent').mockImplementation((id, p) => new Promise((done) => (release = () => done(real(id, p)))));
    fireEvent.click(allowAll);
    expect(allowAll.checked).toBe(true);
    await new Promise((r) => setTimeout(r, 50));
    expect(allowAll.checked).toBe(true);
    release();
    await waitFor(() => expect(screen.getByTestId('setting-saved').textContent).toBe('Browsing setting saved.'));
    expect(allowAll.checked).toBe(true);
  });

  it('sets and clears the cover photo', async () => {
    const api = mockAdminApi();
    const patch = vi.spyOn(api, 'patchEvent');
    show(api, '#/events/1');
    await openTab('settings');
    const picker = await screen.findByTestId('cover-picker');
    const choose = within(picker).getByTestId('cover-choose');
    expect(choose.textContent).toBe('Change cover');
    fireEvent.click(choose);
    expect(choose.getAttribute('aria-expanded')).toBe('true');
    const option = await waitFor(() => {
      const el = picker.querySelector('[data-photo-id="7"]');
      expect(el).toBeTruthy();
      return el as HTMLElement;
    });
    fireEvent.click(option);
    await waitFor(() => expect(patch).toHaveBeenLastCalledWith(1, { cover_photo_id: 7 }));
    fireEvent.click(await within(picker).findByTestId('cover-remove'));
    await waitFor(() => expect(patch).toHaveBeenLastCalledWith(1, { cover_photo_id: null }));
  });

  it('only clears a guest password after explicit confirmation', async () => {
    const api = mockAdminApi();
    const patch = vi.spyOn(api, 'patchEvent');
    show(api, '#/events/1');
    await openTab('settings');
    fireEvent.click(await screen.findByText('Clear password'));
    expect(patch).not.toHaveBeenCalled();
    fireEvent.click(screen.getByText('Clear guest password'));
    expect(await screen.findByText('Set password')).toBeTruthy();
    expect(patch).toHaveBeenCalledWith(1, { clear_password: true });
  });

  it('confirms before changing the password and before deleting', async () => {
    const api = mockAdminApi();
    const patch = vi.spyOn(api, 'patchEvent');
    const del = vi.spyOn(api, 'deleteEvent');
    show(api, '#/events/1');
    await openTab('settings');

    fireEvent.click(await screen.findByTestId('event-password-change'));
    expect(screen.getByText('Everyone will need the new password.')).toBeTruthy();
    expect(patch).not.toHaveBeenCalled();
    fireEvent.input(screen.getByTestId('event-password-new'), { target: { value: 'lily-pond' } });
    fireEvent.click(screen.getByTestId('dialog-confirm'));
    await waitFor(() => expect(patch).toHaveBeenCalledWith(1, { password: 'lily-pond' }));

    fireEvent.click(screen.getByTestId('event-delete'));
    expect(screen.getByText('This removes the index and guest history. Your original photos are not touched.')).toBeTruthy();
    expect(del).not.toHaveBeenCalled();
    fireEvent.click(screen.getByTestId('dialog-confirm'));
    await waitFor(() => expect(del).toHaveBeenCalledWith(1));
    await waitFor(() => expect(window.location.hash).toBe('#/events'));
  });
});

describe('guests, live, log, settings', () => {
  it('revokes a guest and marks the row', async () => {
    const api = mockAdminApi();
    const revoke = vi.spyOn(api, 'revokeGuest');
    show(api, '#/events/1');
    await openTab('guests');
    const rows = await screen.findAllByTestId('guest-row');
    const row = rows.find((r) => r.getAttribute('data-revoked') === 'false')!;
    const id = Number(row.getAttribute('data-guest-id'));
    fireEvent.click(within(row).getByTestId('guest-revoke'));
    await waitFor(() => expect(revoke).toHaveBeenCalledWith(id));
    await waitFor(() => expect(row.getAttribute('data-revoked')).toBe('true'));
    expect(row.textContent).toContain('Signed out');
    expect(within(row).queryByTestId('guest-revoke')).toBeNull();
  });

  it('shows live guests and bandwidth', async () => {
    const now = Math.floor(Date.now() / 1000);
    const api = mockAdminApi({
      live: async () => ({
        guests: [
          { guest_id: 1, event_id: 1, event_name: 'Asha & Rohan', name: 'Smoke Tester', device: 'Windows · Chrome', country: 'IN', page: 'mine', last_seen: now - 3 },
          { guest_id: 2, event_id: 1, event_name: 'Asha & Rohan', name: 'Priya', device: 'iPhone · Safari', country: null, page: 'viewer', last_seen: now - 20 },
        ],
        bandwidth_bps: 1_500_000,
        selfie_queue: 0,
      }),
    });
    show(api, '#/live');
    const rows = await screen.findAllByTestId('live-row');
    expect(rows).toHaveLength(2);
    expect(rows[0].textContent).toContain('Smoke Tester');
    expect(rows[0].textContent).toContain('Windows · Chrome');
    expect(screen.getByTestId('bandwidth').textContent).toContain('1.5 MB/s');
  });

  it('lists only names until a person is opened', async () => {
    const api = mockAdminApi();
    const log = vi.spyOn(api, 'log');
    show(api, '#/log');
    const people = await screen.findAllByTestId('log-person');
    expect(people.map((p) => p.querySelector('strong')!.textContent)).toContain('Failed passwords');
    expect(screen.queryByTestId('log-row')).toBeNull();
    expect(log).not.toHaveBeenCalled();

    const priya = people.find((p) => p.textContent!.includes('Priya'))!;
    fireEvent.click(within(priya).getByRole('button'));
    const rows = await within(priya).findAllByTestId('log-row');
    expect(rows.every((r) => r.getAttribute('data-guest-id') === '2')).toBe(true);
    expect(within(priya).getByRole('button', { expanded: true })).toBeTruthy();

    const failed = people.find((p) => p.textContent!.includes('Failed passwords'))!;
    fireEvent.click(within(failed).getByRole('button'));
    const attempts = await within(failed).findAllByTestId('log-row');
    expect(attempts.every((r) => r.getAttribute('data-kind') === 'enter_failed')).toBe(true);
  });

  it('filters the log and points Export at log.csv with the same filters', async () => {
    const api = mockAdminApi();
    const people = vi.spyOn(api, 'logPeople');
    show(api, '#/log');
    await screen.findAllByTestId('log-person');
    const href = () => screen.getByTestId('log-export').getAttribute('href');
    expect(href()).toBe('/admin/api/log.csv');

    fireEvent.change(screen.getByTestId('log-filter-event'), { target: { value: '1' } });
    await waitFor(() => expect(people).toHaveBeenLastCalledWith(expect.objectContaining({ event_id: 1 })));
    fireEvent.click(screen.getByTestId('log-hide-failed'));
    await waitFor(() => expect(screen.queryByText('Failed passwords')).toBeNull());
    expect(href()).toBe('/admin/api/log.csv?event_id=1&hide_failed=true');

    fireEvent.input(screen.getByTestId('log-search'), { target: { value: ' priya ' } });
    await waitFor(() => expect(screen.getAllByTestId('log-person')).toHaveLength(1));
    expect(people).toHaveBeenLastCalledWith(expect.objectContaining({ q: 'priya' }));

    fireEvent.change(screen.getByTestId('log-filter-kind'), { target: { value: 'view' } });
    await waitFor(() => expect(href()).toBe('/admin/api/log.csv?event_id=1&q=priya&kind=view'));
    fireEvent.click(screen.getByTestId('log-view-timeline'));
    const rows = await screen.findAllByTestId('log-row');
    expect(rows.every((r) => r.getAttribute('data-kind') === 'view')).toBe(true);
  });

  it('names the photo in view and download log rows', async () => {
    show(mockAdminApi(), '#/log');
    fireEvent.click(await screen.findByTestId('log-view-timeline'));
    const rows = await screen.findAllByTestId('log-row');
    const text = rows.map((r) => r.textContent ?? '');
    expect(text.some((t) => t.includes('Viewed IMG_1011.jpg'))).toBe(true);
    expect(text.some((t) => t.includes('Downloaded IMG_1011.jpg') && !t.includes('smaller copy'))).toBe(true);
    expect(text.some((t) => t.includes('Downloaded IMG_1040.jpg (smaller copy)'))).toBe(true);
    // Entries logged before names were recorded fall back to the id.
    expect(text.some((t) => t.includes('Viewed photo #7'))).toBe(true);
    expect(text.some((t) => t.includes('Wrong password (typed name: Smoke Tester)'))).toBe(true);
  });

  it('saves the Windows startup preference separately and restores it after a failed save', async () => {
    const api = mockAdminApi();
    const initial = await api.settings();
    vi.spyOn(api, 'settings').mockResolvedValue({ ...initial, start_with_windows: true });
    const save = vi.spyOn(api, 'patchSettings');
    show(api, '#/settings');
    const toggle = await screen.findByTestId('settings-startup') as HTMLInputElement;
    expect(toggle.checked).toBe(true);
    fireEvent.click(toggle);
    await screen.findByText('Automatic startup is off.');
    expect(save).toHaveBeenCalledWith({ start_with_windows: false });
    expect(toggle.checked).toBe(false);
    save.mockRejectedValueOnce(new ApiError(422, 'invalid', 'Windows blocked the change.'));
    fireEvent.click(toggle);
    await screen.findByText('Not saved. Windows blocked the change.');
    expect(toggle.checked).toBe(false);
  });

  it('shows both new ports after a live change', async () => {
    const api = mockAdminApi();
    const patch = vi.spyOn(api, 'patchSettings');
    show(api, '#/settings');
    const port = await screen.findByTestId('settings-port');
    expect(screen.queryByTestId('settings-startup')).toBeNull();
    expect(screen.queryByTestId('setting-saved')).toBeNull();
    fireEvent.change(port, { target: { value: '8500' } });
    await waitFor(() => expect(patch).toHaveBeenCalledWith({ port: 8500 }));
    expect((await screen.findByTestId('setting-saved')).textContent).toBe('Dashboard moved to port 8500. Guests use 8501.');
  });

  it('clears the port error once the value is valid again', async () => {
    const api = mockAdminApi();
    show(api, '#/settings');
    const port = (await screen.findByTestId('settings-port')) as HTMLInputElement;
    const original = port.value;
    fireEvent.input(port, { target: { value: '80' } });
    fireEvent.change(port, { target: { value: '80' } });
    expect(await screen.findByText('Use a whole number from 1024 to 65534.')).toBeTruthy();
    expect(port.value).toBe('80');
    // Typing the original value back: no save is needed, but the error must go.
    fireEvent.input(port, { target: { value: original } });
    await waitFor(() => expect(screen.queryByText('Use a whole number from 1024 to 65534.')).toBeNull());
    fireEvent.change(port, { target: { value: original } });
    expect(screen.queryByText('Use a whole number from 1024 to 65534.')).toBeNull();
  });
});

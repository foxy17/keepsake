import type { IndexStatus, ModelsStatus, TunnelStatus } from '@photofinder/shared';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/preact';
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

async function openTab(name: 'indexing' | 'sharing' | 'settings' | 'guests') {
  fireEvent.click(await screen.findByTestId(`tab-${name}`));
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  window.location.hash = '';
});

describe('auth', () => {
  it('shows setup when needs_setup and refuses mismatched passwords', async () => {
    const api = mockAdminApi({ state: async () => ({ needs_setup: true, authenticated: false, version: '0.1.0' }) });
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
      state: async () => ({ needs_setup: false, authenticated: false, version: '0.1.0' }),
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
  it('creates an event and shows it in the list', async () => {
    const api = mockAdminApi();
    const create = vi.spyOn(api, 'createEvent');
    show(api);
    await screen.findAllByTestId('event-card');
    fireEvent.input(screen.getByTestId('event-create-name'), { target: { value: 'Mehndi Afternoon' } });
    fireEvent.input(screen.getByLabelText('Photo folder on this computer'), { target: { value: 'D:\\Photos\\Mehndi' } });
    fireEvent.input(screen.getByTestId('event-create-password'), { target: { value: 'henna' } });
    fireEvent.click(screen.getByTestId('event-create-submit'));
    await waitFor(() => {
      const names = screen.getAllByTestId('event-card').map((c) => c.textContent);
      expect(names.some((n) => n?.includes('Mehndi Afternoon'))).toBe(true);
    });
    expect(create).toHaveBeenCalledWith({ name: 'Mehndi Afternoon', photo_dir: 'D:\\Photos\\Mehndi', password: 'henna' });
  });

  it('shows the folder_not_found message', async () => {
    const api = mockAdminApi({
      createEvent: async () => {
        throw new ApiError(422, 'folder_not_found', 'folder not found');
      },
    });
    show(api);
    await screen.findAllByTestId('event-card');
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

  it('renders running progress "120 / 300 photos · 512 faces · 2 min 5 s left"', async () => {
    const api = mockAdminApi({
      indexStatus: async () => status({ state: 'running', total: 300, done: 120, faces: 512, eta_secs: 125, photos_per_sec: 2 }),
    });
    const command = vi.spyOn(api, 'indexCommand');
    show(api, '#/events/1');
    await waitFor(() =>
      expect(screen.getByTestId('index-status').textContent).toContain('120 / 300 photos · 512 faces · 2 min 5 s left'),
    );
    expect(screen.queryByTestId('index-start')).toBeNull();
    fireEvent.click(screen.getByTestId('index-pause'));
    await waitFor(() => expect(command).toHaveBeenCalledWith(1, 'pause'));
  });

  it('tells the owner to restart after a failed model download', async () => {
    const failed: ModelsStatus = { state: 'error', files: [], provider: null, error: 'Download failed: timed out' };
    show(mockAdminApi({ models: async () => failed }), '#/events');
    await waitFor(() =>
      expect(screen.getByTestId('models-banner').textContent).toContain(
        'Download failed: timed outCheck the internet connection, then close PhotoFinder and start it again to try again.',
      ),
    );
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
    await waitFor(() => expect(screen.getByTestId('models-banner').textContent).toContain('Downloading face models… 50 / 277 MB'));
    const start = await screen.findByTestId('index-start');
    expect((start as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText('Face models are still loading')).toBeTruthy();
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
    await waitFor(() => expect(screen.getByTestId('index-status').textContent).toContain('Done · 300 photos · 512 faces'));
    fireEvent.click(screen.getByText("2 files couldn't be read"));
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
    fireEvent.input(screen.getByLabelText('Include password in QR and invite (type it here)'), { target: { value: 'rose garden' } });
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
    expect(writeText).toHaveBeenLastCalledWith(expect.stringContaining('Photos from Asha & Rohan are ready.'));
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

describe('event settings', () => {
  it('patches event settings', async () => {
    const api = mockAdminApi();
    const patch = vi.spyOn(api, 'patchEvent');
    show(api, '#/events/1');
    await openTab('settings');
    fireEvent.change(await screen.findByTestId('setting-threshold'), { target: { value: '0.35' } });
    await waitFor(() => expect(patch).toHaveBeenLastCalledWith(1, { match_threshold: 0.35 }));
    expect(screen.getByText('Looser (more photos)')).toBeTruthy();
    expect(screen.getByText('Stricter (fewer wrong matches)')).toBeTruthy();
    fireEvent.change(screen.getByTestId('setting-download-mode'), { target: { value: 'previews' } });
    await waitFor(() => expect(patch).toHaveBeenLastCalledWith(1, { download_mode: 'previews' }));
    fireEvent.change(screen.getByTestId('setting-status'), { target: { value: 'locked' } });
    await waitFor(() => expect(patch).toHaveBeenLastCalledWith(1, { status: 'locked' }));
    fireEvent.click(screen.getByTestId('setting-allow-all'));
    await waitFor(() => expect(patch).toHaveBeenLastCalledWith(1, { allow_all_photos: false }));
    fireEvent.click(screen.getByTestId('setting-require-contact'));
    await waitFor(() => expect(patch).toHaveBeenLastCalledWith(1, { require_contact: true }));
  });

  it('sets and clears the cover photo', async () => {
    const api = mockAdminApi();
    const patch = vi.spyOn(api, 'patchEvent');
    show(api, '#/events/1');
    await openTab('settings');
    const picker = await screen.findByTestId('cover-picker');
    const option = await waitFor(() => {
      const el = picker.querySelector('[data-photo-id="7"]');
      expect(el).toBeTruthy();
      return el as HTMLElement;
    });
    fireEvent.click(option);
    await waitFor(() => expect(patch).toHaveBeenLastCalledWith(1, { cover_photo_id: 7 }));
    fireEvent.click(await within(picker).findByText('Remove cover'));
    await waitFor(() => expect(patch).toHaveBeenLastCalledWith(1, { cover_photo_id: null }));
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
    expect(row.textContent).toContain('Revoked');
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

  it('filters the log and points Export at log.csv with the same filters', async () => {
    const api = mockAdminApi();
    const log = vi.spyOn(api, 'log');
    show(api, '#/log');
    await screen.findAllByTestId('log-row');
    expect(screen.getByTestId('log-export').getAttribute('href')).toBe('/admin/api/log.csv');

    fireEvent.change(screen.getByTestId('log-filter-event'), { target: { value: '1' } });
    await waitFor(() => expect(log).toHaveBeenLastCalledWith(expect.objectContaining({ event_id: 1, guest_id: undefined })));
    expect(screen.getByTestId('log-export').getAttribute('href')).toBe('/admin/api/log.csv?event_id=1');

    const guestSelect = screen.getByTestId('log-filter-guest') as HTMLSelectElement;
    await waitFor(() => expect(guestSelect.options.length).toBeGreaterThan(1));
    const guestId = guestSelect.options[1].value;
    fireEvent.change(guestSelect, { target: { value: guestId } });
    await waitFor(() =>
      expect(log).toHaveBeenLastCalledWith(expect.objectContaining({ event_id: 1, guest_id: Number(guestId) })),
    );
    expect(screen.getByTestId('log-export').getAttribute('href')).toBe(`/admin/api/log.csv?event_id=1&guest_id=${guestId}`);
    await waitFor(() => {
      const rows = screen.getAllByTestId('log-row');
      expect(rows.every((r) => r.getAttribute('data-guest-id') === guestId)).toBe(true);
    });
  });

  it('shows the restart note after changing port', async () => {
    const api = mockAdminApi();
    const patch = vi.spyOn(api, 'patchSettings');
    show(api, '#/settings');
    const port = await screen.findByTestId('settings-port');
    expect(screen.queryByText('Restart PhotoFinder to apply.')).toBeNull();
    fireEvent.change(port, { target: { value: '8500' } });
    await waitFor(() => expect(patch).toHaveBeenCalledWith({ port: 8500 }));
    expect(await screen.findByText('Restart PhotoFinder to apply.')).toBeTruthy();
  });
});

import type { TunnelStatus } from '@photofinder/shared';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/preact';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiContext, type AdminApi } from '../api';
import { mockAdminApi } from '../mock';
import { SharePanel } from './SharePanel';

const base: TunnelStatus = { state: 'stopped', url: null, url_changed: false, error: null };
const RUNNING: TunnelStatus = { state: 'running', url: 'https://a-b.trycloudflare.com', url_changed: true, error: null };

async function show(api: AdminApi) {
  const event = await api.event(1);
  return render(
    <ApiContext.Provider value={api}>
      <SharePanel event={event} />
    </ApiContext.Provider>,
  );
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe('SharePanel link states', () => {
  const cases: [TunnelStatus, string, string, string][] = [
    [base, 'Start a public link so guests can open their invitations.', 'tunnel-start', 'Start public link'],
    [{ ...base, state: 'downloading' }, 'Downloading the connector for the first time.', 'tunnel-stop', 'Cancel'],
    [{ ...base, state: 'starting' }, 'Starting the public link. This can take up to 30 seconds.', 'tunnel-stop', 'Cancel'],
    [
      RUNNING,
      'Keep this computer awake and Keepsake open. Stopping the public link disconnects all events from this link.',
      'tunnel-stop',
      'Stop public link',
    ],
    [
      { ...base, state: 'error', error: 'cloudflared: exit status 1' },
      'The public link is unavailable. Check your internet connection and try again.',
      'tunnel-start',
      'Try again',
    ],
  ];

  it.each(cases)('%o shows one message and one action', async (t, message, testId, label) => {
    await show(mockAdminApi({ tunnel: async () => t }));
    const status = await screen.findByTestId('tunnel-status');
    await waitFor(() => expect(status.textContent).toBe(message));
    expect(status.getAttribute('role')).toBe('status');
    expect(status.getAttribute('aria-live')).toBe('polite');
    expect(screen.getByTestId(testId).textContent).toBe(label);
    expect(screen.queryAllByRole('button', { name: /start public link|stop public link|cancel|try again/i })).toHaveLength(1);
  });

  it('keeps the raw failure in collapsed technical details, outside the live region', async () => {
    await show(mockAdminApi({ tunnel: async () => ({ ...base, state: 'error', error: 'cloudflared: exit status 1' }) }));
    const details = await screen.findByTestId('tunnel-error-details');
    expect(details.hasAttribute('open')).toBe(false);
    expect(details.querySelector('summary')?.textContent).toBe('Technical details');
    expect(details.textContent).toContain('cloudflared: exit status 1');
    expect(screen.getByTestId('tunnel-status').textContent).not.toContain('cloudflared');
  });

  it('cancels a start with the stop action and returns to stopped', async () => {
    let t: TunnelStatus = { ...base, state: 'starting' };
    const api = mockAdminApi({
      tunnel: async () => t,
      tunnelCommand: async (action) => {
        if (action === 'stop') t = base;
        return t;
      },
    });
    const command = vi.spyOn(api, 'tunnelCommand');
    await show(api);
    fireEvent.click(await screen.findByText('Cancel'));
    await waitFor(() => expect(command).toHaveBeenCalledWith('stop'));
    expect(await screen.findByTestId('tunnel-start')).toBeTruthy();
    expect(screen.getByTestId('tunnel-status').textContent).toBe('Start a public link so guests can open their invitations.');
  });
});

describe('SharePanel invite', () => {
  it('copies only the folder URL and keeps its path when the host sets a domain', async () => {
    const writeText = vi.fn(async (_text: string) => {});
    vi.stubGlobal('navigator', { clipboard: { writeText } });
    const api = mockAdminApi();
    const [folder] = await api.editShareFolder(1, { action: 'create', name: 'Reception', ids: [3] });
    await show(api);
    fireEvent.click(await screen.findByText('Copy local link'));
    expect(writeText).toHaveBeenCalledWith(location.origin + folder.path);
    fireEvent.input(screen.getByLabelText('Permanent HTTPS domain'), { target: { value: 'https://photos.example.org/' } });
    fireEvent.click(screen.getByText('Save domain'));
    fireEvent.click(await screen.findByText('Copy folder link'));
    expect(writeText).toHaveBeenLastCalledWith('https://photos.example.org' + folder.path);
  });

  it('uses the saved domain for links, QR and invitations with the temporary tunnel stopped', async () => {
    const api = mockAdminApi();
    await show(api);
    fireEvent.input(await screen.findByLabelText('Permanent HTTPS domain'), { target: { value: 'https://photos.example.org/' } });
    fireEvent.click(screen.getByText('Save domain'));
    const link = 'https://photos.example.org/e/asha-rohan/';
    expect((await screen.findByTestId('share-link')).textContent).toBe(link);
    expect(screen.getByTestId('share-qr').getAttribute('data-value')).toBe(link);
    expect(screen.getByTestId('share-invite-text').textContent).toContain(link);
    fireEvent.click(screen.getByText('Clear domain'));
    await waitFor(() => expect(screen.queryByTestId('share-link')).toBeNull());
  });

  it('shares a PNG with the public link and acknowledges the link', async () => {
    const share = vi.fn(async (_data: ShareData) => {});
    vi.stubGlobal('navigator', { canShare: () => true, share });
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue({ fillRect() {} } as unknown as CanvasRenderingContext2D);
    vi.spyOn(HTMLCanvasElement.prototype, 'toBlob').mockImplementation((cb) => cb(new Blob(['png'])));
    const api = mockAdminApi({ tunnel: async () => RUNNING });
    const ack = vi.spyOn(api, 'tunnelAck');
    await show(api);
    fireEvent.click(await screen.findByText('Share QR image'));
    await waitFor(() => expect(ack).toHaveBeenCalled());
    const data = share.mock.calls[0][0];
    expect(data.text).toBe(screen.getByTestId('share-link').textContent);
    expect(data.files?.[0].type).toBe('image/png');
  });

  it('explains what each output includes', async () => {
    await show(mockAdminApi({ tunnel: async () => RUNNING }));
    const input = await screen.findByLabelText('Optional guest password');
    expect((input as HTMLInputElement).value).toBe('');
    expect(screen.getByText('The QR code fills in this password. The invite message includes it as text. Copy link shares only the link.')).toBeTruthy();
    expect(screen.getByTestId('share-invite-text').textContent).not.toContain('password');
  });

  it('keeps the changed-link notice when the copy fails', async () => {
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText: vi.fn(async () => Promise.reject(new Error('denied'))) },
      configurable: true,
    });
    const execCommand = vi.fn(() => false);
    Object.defineProperty(document, 'execCommand', { value: execCommand, configurable: true });
    const api = mockAdminApi({ tunnel: async () => RUNNING });
    const ack = vi.spyOn(api, 'tunnelAck');
    await show(api);
    await screen.findByTestId('link-changed-notice');
    fireEvent.click(screen.getByTestId('share-copy-link'));
    await screen.findByText("Couldn't copy automatically. Select the text and copy it by hand.");
    expect(ack).not.toHaveBeenCalled();
    expect(screen.getByTestId('link-changed-notice')).toBeTruthy();
  });
});

describe('Sharing tools', () => {
  function clipboard() {
    const writeText = vi.fn().mockResolvedValue(undefined);
    vi.stubGlobal('navigator', { clipboard: { writeText } });
    return writeText;
  }

  it('copies edits with the earlier event deadline and no QR password', async () => {
    const write = clipboard();
    const api = mockAdminApi({ tunnel: async () => RUNNING });
    const end = Math.floor(Date.now() / 1000) + 3600;
    await api.patchEvent(1, { features: { uploads_enabled: true, uploads_until: end + 60, expires_at: end } });
    await show(api);
    fireEvent.input(await screen.findByLabelText('Optional guest password'), { target: { value: 'secret' } });
    fireEvent.click(screen.getByText('After-event reminder'));
    const field = screen.getByLabelText('Reminder message') as HTMLTextAreaElement;
    expect(field.value).toContain(new Date(end * 1000).toLocaleString(undefined, { timeZoneName: 'short' }));
    expect(field.value).toContain(RUNNING.url + '/e/');
    expect(field.value).not.toContain('secret');
    const message = 'Hello! ' + field.value;
    fireEvent.input(field, { target: { value: message } });
    fireEvent.click(screen.getByText('Copy reminder'));
    await waitFor(() => expect(write).toHaveBeenCalledWith(message));
  });

  it.each(['domain', 'uploads', 'expiry'])('rechecks a change to %s before writing the clipboard', async (change) => {
    const write = clipboard();
    let tunnel = RUNNING;
    const api = mockAdminApi({ tunnel: async () => tunnel });
    await api.patchEvent(1, { features: { uploads_enabled: true, uploads_until: null } });
    await show(api);
    fireEvent.click(await screen.findByText('After-event reminder'));
    if (change === 'domain') tunnel = { ...RUNNING, permanent_url: 'https://new.example' };
    else await api.patchEvent(1, { features: change === 'expiry' ? { expires_at: 1 } : { uploads_until: 1 } });
    fireEvent.click(screen.getByText('Copy reminder'));
    await screen.findByText(/Reload Sharing before copying/);
    expect(write).not.toHaveBeenCalled();
  });

  it.each([
    [{ resolves: false }, 'Lookup failed'],
    [{ listening: false }, 'Unreachable locally'],
    [{ readable: false }, 'Cannot read the folder'],
    [{ unavailable: 1 }, '1 unavailable'],
    [{ writable: false }, 'Write failed'],
    [{ low_space: true }, 'Less than 2 GiB'],
  ] as const)('reports %o without leaking paths or the domain', async (fault, message) => {
    const write = clipboard();
    const api = mockAdminApi();
    const sample = await api.diagnostics(1);
    api.diagnostics = async () => ({
      ...sample, host_photos: '/private/photos', data_dir: '/private/data', photo_dir: '/private/event',
      domain: 'private.example', resolves: true, checked: 2, ...fault,
    });
    await show(api);
    fireEvent.click(await screen.findByText('Gallery and upload diagnostics'));
    fireEvent.click(screen.getByText('Run checks'));
    await screen.findByText('/private/event');
    fireEvent.click(screen.getByText('Copy report without paths'));
    const report = write.mock.calls[0][0];
    expect(report).not.toContain('private');
    expect(report).toContain('Unverified');
    expect(report).toContain(message);
  });
});

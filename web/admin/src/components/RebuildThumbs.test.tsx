import type { IndexStatus, RebuildStatus } from '@photofinder/shared';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/preact';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { type AdminApi, ApiError } from '../api';
import { App } from '../app';
import { mockAdminApi } from '../mock';

const CONFIRM_TEXT =
  'Guests keep seeing photos while this runs. Afterwards their phones download the photos again in the new, smaller size, so do this before you share the link if you can.';

function rebuild(partial: Partial<RebuildStatus>): RebuildStatus {
  return { state: 'idle', total: 0, done: 0, skipped: 0, message: null, ...partial };
}

function index(partial: Partial<IndexStatus>): IndexStatus {
  return { state: 'done', total: 300, done: 300, faces: 512, errors: 0, photos_per_sec: 0, eta_secs: null, message: null, ...partial };
}

/** A mock API whose rebuild status is whatever `status.current` holds at each poll. */
function scripted(start: RebuildStatus, overrides: Partial<AdminApi> = {}) {
  const status = { current: start };
  const api = mockAdminApi({
    rebuildStatus: async () => status.current,
    rebuildCommand: async () => status.current,
    ...overrides,
  });
  return { api, status };
}

function show(api: AdminApi) {
  window.location.hash = '#/events/1';
  render(<App api={api} />);
}

/** Runs the next one-second poll. */
const nextPoll = () =>
  act(async () => {
    await vi.advanceTimersByTimeAsync(1000);
  });

beforeEach(() => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  window.location.hash = '';
});

describe('rebuild thumbnails', () => {
  it('asks before starting and shows progress', async () => {
    const { api, status } = scripted(rebuild({}));
    const command = vi.spyOn(api, 'rebuildCommand');
    show(api);

    const button = await screen.findByRole('button', { name: 'Rebuild thumbnails' });
    expect(screen.getByText('Makes the thumbnails and previews again with the current settings. Original photos are not changed.')).toBeTruthy();
    fireEvent.click(button);
    expect(screen.getByText(CONFIRM_TEXT)).toBeTruthy();
    expect(command).not.toHaveBeenCalled();

    status.current = rebuild({ state: 'running', total: 3000, done: 0 });
    fireEvent.click(screen.getByTestId('rebuild-confirm'));
    await waitFor(() => expect(command).toHaveBeenCalledWith(1, 'start'));
    await waitFor(() => expect(screen.queryByText(CONFIRM_TEXT)).toBeNull());

    status.current = rebuild({ state: 'running', total: 3000, done: 120 });
    await nextPoll();
    await waitFor(() => expect(screen.getByTestId('rebuild-status').textContent).toBe('Rebuilding thumbnails… 120 of 3,000'));
    expect(screen.queryByRole('button', { name: 'Rebuild thumbnails' })).toBeNull();

    status.current = rebuild({ state: 'done', total: 3000, done: 3000 });
    await nextPoll();
    await waitFor(() => expect(screen.getByTestId('rebuild-status').textContent).toBe('Thumbnails rebuilt · 3,000 photos'));
  });

  it('sends nothing when the dialog is cancelled', async () => {
    const { api } = scripted(rebuild({}));
    const command = vi.spyOn(api, 'rebuildCommand');
    show(api);
    fireEvent.click(await screen.findByRole('button', { name: 'Rebuild thumbnails' }));
    expect(screen.getByText(CONFIRM_TEXT)).toBeTruthy();
    fireEvent.click(screen.getByTestId('rebuild-dismiss'));
    await waitFor(() => expect(screen.queryByText(CONFIRM_TEXT)).toBeNull());
    await nextPoll();
    expect(command).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: 'Rebuild thumbnails' })).toBeTruthy();
  });

  it('reports skipped photos', async () => {
    const { api } = scripted(rebuild({ state: 'done', total: 3000, done: 3000, skipped: 12 }));
    show(api);
    const line = await screen.findByTestId('rebuild-status');
    expect(line.textContent).toBe(
      'Thumbnails rebuilt · 3,000 photos · 12 skipped because the file changed or is missing. Rescan the folder to pick those up.',
    );
  });

  it('can be cancelled', async () => {
    const { api, status } = scripted(rebuild({ state: 'running', total: 3000, done: 120 }));
    const command = vi.spyOn(api, 'rebuildCommand');
    show(api);
    const line = await screen.findByTestId('rebuild-status');
    expect(line.textContent).toBe('Rebuilding thumbnails… 120 of 3,000');

    status.current = rebuild({ state: 'cancelled', total: 3000, done: 120 });
    fireEvent.click(screen.getByTestId('rebuild-cancel'));
    await waitFor(() => expect(command).toHaveBeenCalledWith(1, 'cancel'));
    await waitFor(() => expect(screen.getByTestId('rebuild-status').textContent).toBe('Rebuild cancelled · 120 of 3,000 done'));
  });

  it('says why it stopped', async () => {
    const { api } = scripted(rebuild({ state: 'error', total: 3000, done: 40, message: 'The disk is full.' }));
    show(api);
    const line = await screen.findByTestId('rebuild-status');
    expect(line.textContent).toBe('Rebuild stopped: The disk is full.');
  });

  it('is disabled while indexing runs', async () => {
    const { api } = scripted(rebuild({}), { indexStatus: async () => index({ state: 'running', done: 40 }) });
    show(api);
    const button = await screen.findByRole('button', { name: 'Rebuild thumbnails' });
    expect((button as HTMLButtonElement).disabled).toBe(true);
    const reason = screen.getByTestId('rebuild-reason');
    expect(reason.textContent).toBe('Wait for indexing to finish first.');
    expect(button.getAttribute('aria-describedby')).toBe(reason.id);
  });

  it('disables Start while rebuilding', async () => {
    const { api, status } = scripted(rebuild({ state: 'running', total: 3000, done: 120 }));
    show(api);
    await screen.findByTestId('rebuild-status');
    const start = await screen.findByTestId('index-start');
    await waitFor(() => expect((start as HTMLButtonElement).disabled).toBe(true));
    expect(screen.getByTestId('index-start-reason').textContent).toBe('Thumbnails are being rebuilt.');

    status.current = rebuild({ state: 'done', total: 3000, done: 3000 });
    await nextPoll();
    await waitFor(() => expect((screen.getByTestId('index-start') as HTMLButtonElement).disabled).toBe(false));
    expect(screen.queryByTestId('index-start-reason')).toBeNull();
  });

  it("shows the server's refusal", async () => {
    const message = 'Wait for indexing to finish, or pause it, before rebuilding thumbnails.';
    const { api } = scripted(rebuild({}), {
      rebuildCommand: async () => {
        throw new ApiError(409, 'indexing_running', message);
      },
    });
    show(api);
    fireEvent.click(await screen.findByRole('button', { name: 'Rebuild thumbnails' }));
    fireEvent.click(screen.getByTestId('rebuild-confirm'));
    const alert = await screen.findByText(message);
    expect(alert.getAttribute('role')).toBe('alert');
  });

  it('is hidden until the event has indexed photos', async () => {
    window.location.hash = '#/events/2';
    render(<App api={mockAdminApi()} />);
    await screen.findByTestId('index-status');
    expect(screen.queryByRole('button', { name: 'Rebuild thumbnails' })).toBeNull();
  });
});

describe('mock rebuild', () => {
  it('counts up to done and refuses while indexing runs', async () => {
    const api = mockAdminApi();
    expect(await api.rebuildStatus(1)).toEqual(rebuild({}));
    expect(await api.rebuildCommand(1, 'start')).toEqual(rebuild({ state: 'running', total: 300 }));
    await expect(api.indexCommand(1, 'start')).rejects.toMatchObject({ status: 409, code: 'rebuild_running' });
    let s = await api.rebuildStatus(1);
    expect(s).toMatchObject({ state: 'running', done: 30 });
    while (s.state === 'running') s = await api.rebuildStatus(1);
    expect(s).toEqual(rebuild({ state: 'done', total: 300, done: 300 }));

    // Resuming a paused index is refused during a rebuild too.
    await api.indexCommand(1, 'start');
    await api.indexCommand(1, 'pause');
    await api.rebuildCommand(1, 'start');
    await expect(api.indexCommand(1, 'start')).rejects.toMatchObject({ status: 409, code: 'rebuild_running' });
    await api.rebuildCommand(1, 'cancel');
    await api.indexCommand(1, 'start');
    await expect(api.rebuildCommand(1, 'start')).rejects.toMatchObject({ status: 409, code: 'indexing_running' });
  });
});

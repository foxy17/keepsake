import type { IndexStatus, RebuildStatus } from '@photofinder/shared';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/preact';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { type AdminApi, ApiError } from '../api';
import { App } from '../app';
import { mockAdminApi } from '../mock';
import { analyseLine } from './AnalysePhotos';

function analysis(partial: Partial<RebuildStatus>): RebuildStatus {
  return { state: 'idle', total: 0, done: 0, skipped: 0, message: null, ...partial };
}

function index(partial: Partial<IndexStatus>): IndexStatus {
  return { state: 'done', total: 300, done: 300, faces: 512, errors: 0, photos_per_sec: 0, eta_secs: null, message: null, ...partial };
}

/** A mock API whose analysis status is whatever `status.current` holds at each poll. */
function scripted(start: RebuildStatus, overrides: Partial<AdminApi> = {}) {
  const status = { current: start };
  const api = mockAdminApi({
    analysisStatus: async () => status.current,
    analysisCommand: async () => status.current,
    ...overrides,
  });
  return { api, status };
}

function show(api: AdminApi, hash = '#/events/1') {
  window.location.hash = hash;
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
  vi.restoreAllMocks();
  window.location.hash = '';
});

describe('analyse photos', () => {
  it('shows how many photos are waiting', async () => {
    const { api } = scripted(analysis({}));
    show(api);
    const waiting = await screen.findByTestId('analyse-waiting');
    expect(waiting.textContent).toBe('300 photos have not been analysed');
    expect(screen.getByRole('button', { name: 'Analyse photos' })).toBeTruthy();
  });

  it('says nothing is waiting once every photo is analysed', async () => {
    const base = mockAdminApi();
    const ev = await base.event(1);
    const { api } = scripted(analysis({}), { event: async () => ({ ...ev, unanalysed_count: 0 }) });
    show(api);
    await screen.findByRole('button', { name: 'Analyse photos' });
    expect(screen.queryByTestId('analyse-waiting')).toBeNull();
  });

  it('starts, shows progress and can be stopped', async () => {
    const { api, status } = scripted(analysis({}));
    const command = vi.spyOn(api, 'analysisCommand');
    show(api);

    const start = await screen.findByRole('button', { name: 'Analyse photos' });
    status.current = analysis({ state: 'running', total: 300, done: 0 });
    fireEvent.click(start);
    await waitFor(() => expect(command).toHaveBeenCalledWith(1, 'start'));
    await waitFor(() => expect(screen.getByTestId('analyse-status').textContent).toBe('Analysing photos… 0 of 300'));

    status.current = analysis({ state: 'running', total: 300, done: 120 });
    await nextPoll();
    await waitFor(() => expect(screen.getByTestId('analyse-status').textContent).toBe('Analysing photos… 120 of 300'));
    expect(screen.queryByRole('button', { name: 'Analyse photos' })).toBeNull();
    expect(screen.getByRole('progressbar', { name: 'Analysing photos' }).getAttribute('aria-valuenow')).toBe('40');

    status.current = analysis({ state: 'cancelled', total: 300, done: 120 });
    fireEvent.click(screen.getByRole('button', { name: 'Stop' }));
    await waitFor(() => expect(command).toHaveBeenLastCalledWith(1, 'cancel'));
    await waitFor(() => expect(screen.getByTestId('analyse-status').textContent).toBe('Analysis stopped · 120 of 300 done'));
    expect(screen.getByRole('button', { name: 'Analyse photos' })).toBeTruthy();
  });

  it("shows the server's reason when indexing is running", async () => {
    const message = 'Wait for indexing to finish, or pause it, before analysing photos.';
    const { api } = scripted(analysis({}), {
      analysisCommand: async () => {
        throw new ApiError(409, 'indexing_running', message);
      },
    });
    show(api);
    fireEvent.click(await screen.findByRole('button', { name: 'Analyse photos' }));
    const alert = await screen.findByText(message);
    expect(alert.getAttribute('role')).toBe('alert');
  });

  it('is disabled with the reason while indexing runs', async () => {
    const { api } = scripted(analysis({}), { indexStatus: async () => index({ state: 'running', done: 40 }) });
    show(api);
    const button = await screen.findByRole('button', { name: 'Analyse photos' });
    await waitFor(() => expect((button as HTMLButtonElement).disabled).toBe(true));
    const reason = screen.getByTestId('analyse-reason');
    expect(reason.textContent).toBe('Wait for indexing to finish first.');
    expect(button.getAttribute('aria-describedby')).toBe(reason.id);
  });

  it('is disabled with the reason while thumbnails are rebuilt', async () => {
    const { api } = scripted(analysis({}), { rebuildStatus: async () => analysis({ state: 'running', total: 300, done: 30 }) });
    show(api);
    const button = await screen.findByRole('button', { name: 'Analyse photos' });
    await waitFor(() => expect((button as HTMLButtonElement).disabled).toBe(true));
    expect(screen.getByTestId('analyse-reason').textContent).toBe('Wait for the thumbnail rebuild to finish first.');
  });

  it('holds back indexing while it runs', async () => {
    const { api } = scripted(analysis({ state: 'running', total: 300, done: 30 }));
    show(api);
    await screen.findByTestId('analyse-status');
    const start = await screen.findByTestId('index-start');
    await waitFor(() => expect((start as HTMLButtonElement).disabled).toBe(true));
    expect(screen.getByTestId('index-start-reason').textContent).toBe('Photos are being analysed.');
  });

  it('reports analysed and skipped counts', async () => {
    const { api, status } = scripted(analysis({ state: 'running', total: 300, done: 270 }));
    const reload = vi.spyOn(api, 'event');
    show(api);
    await waitFor(() => expect(screen.getByTestId('analyse-status').textContent).toBe('Analysing photos… 270 of 300'));
    const before = reload.mock.calls.length;

    status.current = analysis({ state: 'done', total: 300, done: 300, skipped: 7 });
    await nextPoll();
    await waitFor(() => expect(screen.getByTestId('analyse-status').textContent).toBe('Analysed 293, skipped 7.'));
    // The event is fetched again, so the waiting count is fresh.
    await waitFor(() => expect(reload.mock.calls.length).toBeGreaterThan(before));
  });

  it('is hidden until the event has indexed photos', async () => {
    show(mockAdminApi(), '#/events/2');
    await screen.findByTestId('index-status');
    expect(screen.queryByRole('button', { name: 'Analyse photos' })).toBeNull();
  });
});

describe('analyse line', () => {
  it('covers every state', () => {
    expect(analyseLine(analysis({}))).toBeNull();
    expect(analyseLine(analysis({ state: 'done' }))).toBe('No photos needed analysis on the last run. See results in the Photos tab.');
    expect(analyseLine(analysis({ state: 'running', total: 3000, done: 1200 }))).toBe('Analysing photos… 1,200 of 3,000');
    expect(analyseLine(analysis({ state: 'done', total: 3000, done: 3000, skipped: 0 }))).toBe('Analysed 3,000, skipped 0.');
    expect(analyseLine(analysis({ state: 'cancelled', total: 300, done: 120 }))).toBe('Analysis stopped · 120 of 300 done');
    expect(analyseLine(analysis({ state: 'error', message: 'The disk is full.' }))).toBe('Analysis stopped: The disk is full.');
  });
});

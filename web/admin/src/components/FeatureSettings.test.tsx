import type { EventAdmin, EventFeatures } from '@photofinder/shared';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/preact';
import { useState } from 'preact/hooks';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiContext, ApiError, type AdminApi } from '../api';
import { fromLocalInput } from '../lib/format';
import { mockAdminApi } from '../mock';
import { EventSettings } from './EventSettings';
import { FEATURES_LIVE } from './FeatureSettings';

/** The real settings tab, holding the event the way the event page does. */
function Harness({ api, initial }: { api: AdminApi; initial: EventAdmin }) {
  const [event, setEvent] = useState(initial);
  return (
    <ApiContext.Provider value={api}>
      <EventSettings event={event} onChange={setEvent} />
    </ApiContext.Provider>
  );
}

/** Renders event 1 after storing `features` in the mock, as a reload would show them. */
async function show(api: AdminApi, features: Partial<EventFeatures> = {}) {
  const event = Object.keys(features).length ? await api.patchEvent(1, { features }) : await api.event(1);
  render(<Harness api={api} initial={event} />);
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe('FeatureSettings', () => {
  it('saves the link expiry as Unix seconds', async () => {
    const api = mockAdminApi();
    const patch = vi.spyOn(api, 'patchEvent');
    await show(api);
    const input = screen.getByLabelText('Link works until') as HTMLInputElement;
    expect(input.type).toBe('datetime-local');
    fireEvent.change(input, { target: { value: '2027-06-01T18:30' } });
    fireEvent.blur(input);
    const secs = new Date(2027, 5, 1, 18, 30).getTime() / 1000;
    await waitFor(() => expect(patch).toHaveBeenCalledWith(1, { features: { expires_at: secs } }));
    expect(await screen.findByText('Link end saved.')).toBeTruthy();
    expect(fromLocalInput(input.value)).toBe(secs);
  });

  it('saves a typed time once, on blur or Enter, never half-typed', async () => {
    // Today the link ends on 20 Dec 2026; the owner types the month of 20 Jan 2027 first. The
    // half-typed 20 Jan 2026 is in the past and would close the album if it were saved.
    const api = mockAdminApi();
    await show(api, { expires_at: new Date(2026, 11, 20, 18, 30).getTime() / 1000 });
    const patch = vi.spyOn(api, 'patchEvent');
    const input = screen.getByLabelText('Link works until') as HTMLInputElement;
    input.focus();
    for (const value of ['2026-01-20T18:30', '2027-01-20T18:30']) {
      fireEvent.input(input, { target: { value } });
      fireEvent.change(input, { target: { value } });
    }
    await new Promise((r) => setTimeout(r, 20));
    expect(patch).not.toHaveBeenCalled();
    fireEvent.blur(input);
    const jan = new Date(2027, 0, 20, 18, 30).getTime() / 1000;
    await waitFor(() => expect(patch).toHaveBeenCalledTimes(1));
    expect(patch).toHaveBeenCalledWith(1, { features: { expires_at: jan } });
    expect(await screen.findByText('Link end saved.')).toBeTruthy();

    // Enter saves too, and the blur after it does not save again.
    const feb = new Date(2027, 1, 20, 18, 30).getTime() / 1000;
    fireEvent.input(input, { target: { value: '2027-02-20T18:30' } });
    fireEvent.change(input, { target: { value: '2027-02-20T18:30' } });
    fireEvent.keyDown(input, { key: 'Enter' });
    fireEvent.blur(input);
    await waitFor(() => expect(patch).toHaveBeenCalledWith(1, { features: { expires_at: feb } }));
    await new Promise((r) => setTimeout(r, 20));
    expect(patch).toHaveBeenCalledTimes(2);

    // A value the field cannot read goes back to the stored time on blur, unsaved.
    fireEvent.input(input, { target: { value: '' } });
    fireEvent.blur(input);
    await waitFor(() => expect(fromLocalInput(input.value)).toBe(feb));
    expect(patch).toHaveBeenCalledTimes(2);
  });

  it('Clear sends null', async () => {
    const api = mockAdminApi();
    await show(api, { expires_at: 1_900_000_000, downloads_until: 1_850_000_000 });
    const patch = vi.spyOn(api, 'patchEvent');
    fireEvent.click(screen.getByTestId('setting-downloads-until-clear'));
    await waitFor(() => expect(patch).toHaveBeenCalledWith(1, { features: { downloads_until: null } }));
    await waitFor(() => expect((screen.getByLabelText('Downloads close at') as HTMLInputElement).value).toBe(''));
    expect((screen.getByLabelText('Link works until') as HTMLInputElement).value).not.toBe('');
    expect((screen.getByTestId('setting-downloads-until-clear') as HTMLButtonElement).disabled).toBe(true);
  });

  it("shows the server's message when a date is refused", async () => {
    const message = "Downloads can't close after the link does.";
    const api = mockAdminApi();
    await show(api, { expires_at: 1_900_000_000 });
    vi.spyOn(api, 'patchEvent').mockRejectedValue(new ApiError(422, 'invalid', message));
    const input = screen.getByLabelText('Downloads close at') as HTMLInputElement;
    fireEvent.change(input, { target: { value: '2040-01-01T00:00' } });
    fireEvent.keyDown(input, { key: 'Enter' });
    expect(await screen.findByText(`Not saved. ${message}`)).toBeTruthy();
    // The field goes back to what is stored.
    await waitFor(() => expect(input.value).toBe(''));
  });

  it('the People and Cleanup groups are both shown', async () => {
    expect(FEATURES_LIVE).toEqual({ people: true, cleanupMode: true });
    await show(mockAdminApi());
    expect(screen.getByRole('heading', { name: 'People' })).toBeTruthy();
    expect(screen.getByLabelText('People grouping')).toBeTruthy();
    expect(screen.getByLabelText('Grouping strictness')).toBeTruthy();
    expect(screen.getByLabelText('Guests can add a family member')).toBeTruthy();
    expect(screen.getByLabelText('Person links allowed')).toBeTruthy();
    expect(screen.getByLabelText('Cleanup')).toBeTruthy();
    expect(screen.getByLabelText('Cleanup strictness')).toBeTruthy();
  });

  it('turning uploads on reveals the limits', async () => {
    const api = mockAdminApi();
    await show(api, { uploads_enabled: false });
    const patch = vi.spyOn(api, 'patchEvent');
    expect(screen.queryByLabelText('Uploads per guest')).toBeNull();
    expect(screen.queryByLabelText('Max upload size (MB)')).toBeNull();
    expect(screen.queryByLabelText('Uploads open until')).toBeNull();

    fireEvent.click(screen.getByLabelText('Guests can add photos'));
    await waitFor(() => expect(patch).toHaveBeenCalledWith(1, { features: { uploads_enabled: true } }));
    const count = (await screen.findByLabelText('Uploads per guest')) as HTMLInputElement;
    expect(count.value).toBe('50');
    expect((screen.getByLabelText('Max upload size (MB)') as HTMLInputElement).value).toBe('40');
    expect(screen.getByText('Leave empty to keep them open as long as the link works.')).toBeTruthy();

    fireEvent.change(count, { target: { value: '120' } });
    await waitFor(() => expect(patch).toHaveBeenCalledWith(1, { features: { upload_max_count: 120 } }));
  });

  it('sends a number the server can read, so its own range message shows', async () => {
    const api = mockAdminApi();
    await show(api, { uploads_enabled: true });
    const message = 'Uploads per guest must be between 1 and 500.';
    const patch = vi.spyOn(api, 'patchEvent').mockRejectedValue(new ApiError(422, 'invalid', message));
    const count = screen.getByLabelText('Uploads per guest') as HTMLInputElement;
    for (const raw of ['-5', '1e10', '0', '0.2', '']) {
      patch.mockClear();
      fireEvent.change(count, { target: { value: raw } });
      await waitFor(() => expect(patch).toHaveBeenCalledWith(1, { features: { upload_max_count: 0 } }));
      expect(await screen.findByText(`Not saved. ${message}`)).toBeTruthy();
      await waitFor(() => expect(count.value).toBe('50'));
    }
    patch.mockClear();
    fireEvent.change(count, { target: { value: '600' } });
    await waitFor(() => expect(patch).toHaveBeenCalledWith(1, { features: { upload_max_count: 600 } }));
  });
});

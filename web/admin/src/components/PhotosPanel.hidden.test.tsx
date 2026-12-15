import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/preact';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { AdminApi } from '../api';
import { App } from '../app';
import { mockAdminApi } from '../mock';

async function openPhotos(api: AdminApi) {
  window.location.hash = '#/events/1';
  render(<App api={api} />);
  fireEvent.click(await screen.findByTestId('tab-photos'));
  return screen.findAllByTestId('admin-photo');
}

const tiles = () => screen.getAllByTestId('admin-photo');
const idOf = (el: HTMLElement) => Number(el.getAttribute('data-photo-id'));
const tileOf = (id: number) => tiles().find((t) => idOf(t) === id)!;

async function openHidden(api: AdminApi) {
  await openPhotos(api);
  fireEvent.change(screen.getByTestId('photos-filter'), { target: { value: 'hidden' } });
  // The mock hides the third frame of each burst: photos 3, 13, 23, 33, 43 and 53.
  await waitFor(() => expect(tiles().map(idOf)).toEqual([3, 13, 23, 33, 43, 53]));
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  window.location.hash = '';
});

describe('hidden photos in the Photos tab', () => {
  it('hides selected photos only from browsing and restores them from the filter', async () => {
    const api = mockAdminApi();
    await openPhotos(api);
    fireEvent.click(tileOf(13));
    fireEvent.click(screen.getByTestId('photos-hide-all'));
    await waitFor(() => expect(tileOf(13).textContent).toContain('Hidden from All'));
    expect(tileOf(13).getAttribute('data-excluded')).toBe('false');
    fireEvent.change(screen.getByTestId('photos-filter'), { target: { value: 'all_hidden' } });
    await waitFor(() => expect(tiles().map(idOf)).toEqual([13]));
    fireEvent.click(tileOf(13));
    fireEvent.click(screen.getByTestId('photos-show-all'));
    await waitFor(() => expect(screen.queryByTestId('admin-photo')).toBeNull());
    fireEvent.click(screen.getByTestId('photos-allow-all'));
    await waitFor(async () => expect((await api.event(1)).allow_all_photos).toBe(false));
  });

  it('Show to guests un-hides one photo', async () => {
    const api = mockAdminApi();
    const unhide = vi.spyOn(api, 'setUnhidden');
    await openPhotos(api);
    // Outside the Hidden filter there is nothing to un-hide.
    expect(screen.queryAllByRole('button', { name: /Show .* to guests/ })).toHaveLength(0);

    await openHidden(api);
    for (const t of tiles()) expect(within(t).getByRole('button', { name: `Show ${t.getAttribute('title')} to guests` })).toBeTruthy();
    const tile = tileOf(13);
    fireEvent.click(within(tile).getByRole('button', { name: `Show ${tile.getAttribute('title')} to guests` }));
    await waitFor(() => expect(unhide).toHaveBeenCalledWith(1, [13], true));
    expect(unhide).toHaveBeenCalledTimes(1);

    // The photo stays in the filter, marked as shown again by the owner.
    await waitFor(() => expect(tileOf(13).textContent).toContain('Shown again by you'));
    expect(within(tileOf(13)).getByRole('button', { name: `Hide ${tileOf(13).getAttribute('title')} again` })).toBeTruthy();
    expect(tileOf(3).textContent).not.toContain('Shown again by you');
    // Un-hiding neither selects the photo nor changes its sharing.
    expect(tileOf(13).classList.contains('selected')).toBe(false);
    expect(tileOf(13).getAttribute('data-excluded')).toBe('false');
    expect(screen.getByTestId('photos-status').textContent).toBe('Shown to guests again.');
  });

  it('an un-hidden photo can be hidden again', async () => {
    const api = mockAdminApi();
    await api.setUnhidden(1, [23], true);
    const unhide = vi.spyOn(api, 'setUnhidden');
    await openHidden(api);
    const tile = tileOf(23);
    expect(tile.textContent).toContain('Shown again by you');
    expect(within(tile).queryByRole('button', { name: /to guests$/ })).toBeNull();

    fireEvent.click(within(tile).getByRole('button', { name: `Hide ${tile.getAttribute('title')} again` }));
    await waitFor(() => expect(unhide).toHaveBeenCalledWith(1, [23], false));
    await waitFor(() => expect(tileOf(23).textContent).not.toContain('Shown again by you'));
    expect(within(tileOf(23)).getByRole('button', { name: `Show ${tileOf(23).getAttribute('title')} to guests` })).toBeTruthy();
    expect(screen.getByTestId('photos-status').textContent).toBe('Hidden from guests again.');
  });
});

describe('the Photos selection bar', () => {
  it('appends picks only after review and preserves the draft selection on cancel', async () => {
    const api = mockAdminApi();
    await api.saveHighlights(1, { enabled: true, ids: [1] });
    const all = await openPhotos(api);
    fireEvent.click(all[1]);
    fireEvent.click(screen.getByTestId('add-highlights'));
    await screen.findByRole('dialog', { name: 'Choose highlights' });
    expect(await api.highlights(1)).toEqual({ enabled: true, ids: [1] });
    fireEvent.click(screen.getByText('Cancel'));
    expect(screen.getByTestId('photos-selected').textContent).toBe('1 selected');
    fireEvent.click(screen.getByTestId('add-highlights'));
    await waitFor(() => expect(screen.getAllByTestId('highlight-option')).toHaveLength(2));
    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }));
    await waitFor(() => expect(screen.getByTestId('photos-selection').hidden).toBe(true));
    expect(await api.highlights(1)).toEqual({ enabled: true, ids: [1, idOf(all[1])] });
  });

  it('keeps page selection available and reveals actions only while there are picks', async () => {
    const all = await openPhotos(mockAdminApi());
    const bar = screen.getByTestId('photos-selection');
    const select = screen.getByTestId('photos-select-page');
    expect(bar.hidden).toBe(true);
    expect(bar.contains(select)).toBe(false);
    fireEvent.click(all[0]);
    expect(bar.hidden).toBe(false);
    expect(screen.getByTestId('photos-selected').textContent).toBe('1 selected');
    expect((screen.getByTestId('photos-exclude-selected') as HTMLButtonElement).disabled).toBe(false);
    expect((screen.getByTestId('photos-include-selected') as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByTestId('photos-clear'));
    expect(bar.hidden).toBe(true);
    fireEvent.click(select);
    expect(screen.getByTestId('photos-selected').textContent).toBe(all.length + ' selected');
  });
});

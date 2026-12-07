import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/preact';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { AdminApi } from '../api';
import { App } from '../app';
import { mockAdminApi } from '../mock';
import { folderLabel } from './AnalysisPanel';

async function openPhotos(api: AdminApi) {
  window.location.hash = '#/events/1';
  render(<App api={api} />);
  fireEvent.click(await screen.findByTestId('tab-photos'));
  return screen.findAllByTestId('admin-photo');
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  window.location.hash = '';
});

describe('photos filters and analysis', () => {
  it('the burst and hidden filters ask the server with in_burst and hidden', async () => {
    const api = mockAdminApi();
    const list = vi.spyOn(api, 'eventPhotos');
    await openPhotos(api);
    const select = screen.getByTestId('photos-filter') as HTMLSelectElement;
    const labels = Array.from(select.options).map((o) => o.textContent);
    expect(labels).toContain('In a burst');
    expect(labels).toContain('Hidden');

    fireEvent.change(select, { target: { value: 'in_burst' } });
    await waitFor(() => expect(list).toHaveBeenLastCalledWith(1, expect.objectContaining({ filter: 'in_burst', offset: 0 })));
    // The mock puts 18 of the first 60 photos in bursts of three.
    await waitFor(() => expect(screen.getAllByTestId('admin-photo')).toHaveLength(18));

    fireEvent.change(select, { target: { value: 'hidden' } });
    await waitFor(() => expect(list).toHaveBeenLastCalledWith(1, expect.objectContaining({ filter: 'hidden', offset: 0 })));
    await waitFor(() => expect(screen.getAllByTestId('admin-photo')).toHaveLength(6));
  });

  it('the uploads folder is labelled Guest uploads', async () => {
    const api = mockAdminApi({
      photoFolders: async () => [
        { path: '.keepsake-uploads', photo_count: 5, excluded_count: 0 },
        { path: '.keepsake-uploads/7-Priya', photo_count: 5, excluded_count: 0 },
        { path: 'family', photo_count: 20, excluded_count: 0 },
      ],
    });
    const list = vi.spyOn(api, 'eventPhotos');
    await openPhotos(api);
    const folder = (await screen.findByTestId('photos-folder')) as HTMLSelectElement;
    const options = Array.from(folder.options);
    expect(options.map((o) => o.textContent)).toEqual([
      'Every folder',
      'Guest uploads (5, 0 not shared)',
      'Guest uploads/7-Priya (5, 0 not shared)',
      'family (20, 0 not shared)',
    ]);
    // The value sent to the server is still the stored path.
    fireEvent.change(folder, { target: { value: '.keepsake-uploads' } });
    await waitFor(() => expect(list).toHaveBeenLastCalledWith(1, expect.objectContaining({ folder: '.keepsake-uploads' })));

    expect(folderLabel('.keepsake-uploads')).toBe('Guest uploads');
    expect(folderLabel('.keepsake-uploads/3-Kabir')).toBe('Guest uploads/3-Kabir');
    expect(folderLabel('.keepsake-uploads-old')).toBe('.keepsake-uploads-old');
    expect(folderLabel('reception')).toBe('reception');
  });

  it('a guest upload tile is labelled by its Guest uploads folder', async () => {
    const api = mockAdminApi({
      eventPhotos: async () => ({
        items: [{ id: 301, rel_path: '.keepsake-uploads/7-Priya/12-IMG_5.jpg', face_count: 1, excluded: false }],
        total: 1,
        next_offset: null,
      }),
    });
    const [tile] = await openPhotos(api);
    const name = 'Guest uploads/7-Priya/12-IMG_5.jpg';
    expect(tile.getAttribute('title')).toBe(name);
    expect(within(tile).getByRole('button', { name, pressed: false })).toBeTruthy();
    expect(within(tile).getByRole('button', { name: `Don't share ${name}` })).toBeTruthy();
    expect(within(tile).getByRole('button', { name: `Analysis of ${name}` })).toBeTruthy();
    expect(tile.outerHTML).not.toContain('.keepsake-uploads');
  });

  it('Analysis opens the panel for that photo', async () => {
    const api = mockAdminApi();
    const load = vi.spyOn(api, 'photoAnalysis');
    const exclude = vi.spyOn(api, 'setExclusion');
    const tiles = await openPhotos(api);
    const tile = tiles[4];
    const id = Number(tile.getAttribute('data-photo-id'));

    fireEvent.click(within(tile).getByRole('button', { name: `Analysis of ${tile.getAttribute('title')}` }));
    await waitFor(() => expect(load).toHaveBeenCalledWith(1, id));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByTestId('analysis-preview')).toBeTruthy();
    expect(within(dialog).getByText(tile.getAttribute('title') ?? '')).toBeTruthy();
    // Opening the analysis neither selects the photo nor changes its sharing.
    expect(tile.classList.contains('selected')).toBe(false);
    expect(exclude).not.toHaveBeenCalled();

    fireEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });
});

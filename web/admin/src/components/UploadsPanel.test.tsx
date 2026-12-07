import type { EventAdmin } from '@photofinder/shared';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/preact';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiContext, ApiError, type AdminApi } from '../api';
import { mockAdminApi } from '../mock';
import { EventDetail } from '../screens/EventDetail';
import { sizeText, UploadsPanel } from './UploadsPanel';

async function show(api: AdminApi = mockAdminApi()) {
  const event = await api.event(1);
  const onChange = vi.fn<(ev: EventAdmin) => void>();
  render(
    <ApiContext.Provider value={api}>
      <UploadsPanel event={event} onChange={onChange} />
    </ApiContext.Provider>,
  );
  return { api, event, onChange };
}

const tiles = () => screen.getAllByTestId('upload-tile');
const tick = (tile: HTMLElement) => fireEvent.click(within(tile).getByRole('checkbox'));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe('UploadsPanel', () => {
  it("lists waiting uploads with the guest's name", async () => {
    await show();
    await waitFor(() => expect(tiles()).toHaveLength(4));
    const first = tiles()[0];
    expect(first.textContent).toContain('Priya');
    expect(first.textContent).toContain('IMG_2041.jpg');
    expect(first.textContent).toContain('2.1 MB');
    expect(first.querySelector('img')?.getAttribute('src')).toMatch(/^data:image\/svg\+xml/);
    expect((screen.getByTestId('uploads-filter') as HTMLSelectElement).value).toBe('pending');
  });

  it('approve sends the selected ids and refreshes the count', async () => {
    const api = mockAdminApi();
    const decide = vi.spyOn(api, 'decideUploads');
    const { onChange } = await show(api);
    await waitFor(() => expect(tiles()).toHaveLength(4));
    expect((screen.getByTestId('uploads-approve') as HTMLButtonElement).disabled).toBe(true);
    tick(tiles()[0]);
    tick(tiles()[2]);
    fireEvent.click(screen.getByTestId('uploads-approve'));
    await waitFor(() => expect(decide).toHaveBeenCalledWith(1, [1, 4], true));
    await waitFor(() => expect(onChange).toHaveBeenCalledWith(expect.objectContaining({ pending_uploads: 2 })));
    expect(screen.getByTestId('uploads-status').textContent).toBe('Approved. They appear in the album once indexed.');
    await waitFor(() => expect(tiles()).toHaveLength(2));
  });

  it('keeps Approve and Reject in place when the first photo is selected', async () => {
    await show();
    await waitFor(() => expect(tiles()).toHaveLength(4));
    const approve = screen.getByTestId('uploads-approve');
    const reject = screen.getByTestId('uploads-reject');
    const bar = approve.parentElement!;
    const order = () => Array.from(bar.children);
    const before = order();
    const approveAt = before.indexOf(approve);
    const prev = approve.previousElementSibling;
    expect(screen.getByTestId('uploads-selected').textContent).toBe('');

    tick(tiles()[0]);
    expect(screen.getByTestId('uploads-selected').textContent).toBe('1 selected');
    expect(screen.getByTestId('uploads-approve')).toBe(approve);
    expect(order()).toEqual(before);
    expect(order().indexOf(approve)).toBe(approveAt);
    expect(approve.previousElementSibling).toBe(prev);
    expect(reject.previousElementSibling).toBe(approve);
  });

  it('select all picks every photo shown', async () => {
    const api = mockAdminApi();
    const decide = vi.spyOn(api, 'decideUploads');
    await show(api);
    await waitFor(() => expect(tiles()).toHaveLength(4));
    fireEvent.click(screen.getByTestId('uploads-select-all'));
    fireEvent.click(screen.getByTestId('uploads-approve'));
    await waitFor(() => expect(decide).toHaveBeenCalledWith(1, [1, 2, 4, 6], true));
  });

  it('reject asks first', async () => {
    const api = mockAdminApi();
    const decide = vi.spyOn(api, 'decideUploads');
    await show(api);
    await waitFor(() => expect(tiles()).toHaveLength(4));
    tick(tiles()[1]);
    tick(tiles()[3]);
    fireEvent.click(screen.getByTestId('uploads-reject'));
    const dialog = await screen.findByRole('dialog');
    expect(dialog.textContent).toContain('Reject 2 photos? They are deleted.');
    fireEvent.click(within(dialog).getByTestId('dialog-cancel'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(decide).not.toHaveBeenCalled();

    fireEvent.click(screen.getByTestId('uploads-reject'));
    fireEvent.click(within(await screen.findByRole('dialog')).getByTestId('dialog-confirm'));
    await waitFor(() => expect(decide).toHaveBeenCalledWith(1, [2, 6], false));
    await waitFor(() => expect(tiles()).toHaveLength(2));
  });

  it('export shows what was copied', async () => {
    const api = mockAdminApi();
    const exp = vi.spyOn(api, 'exportUploads');
    await show(api);
    await waitFor(() => expect(tiles()).toHaveLength(4));
    expect(screen.queryByTestId('uploads-export')).toBeNull();
    fireEvent.change(screen.getByTestId('uploads-filter'), { target: { value: 'approved' } });
    await waitFor(() => expect(tiles()).toHaveLength(1));
    expect(screen.queryByRole('checkbox')).toBeNull();
    const field = screen.getByTestId('uploads-export-dest') as HTMLInputElement;
    fireEvent.input(field, { target: { value: 'D:\\Wedding' } });
    fireEvent.click(screen.getByTestId('uploads-export'));
    await waitFor(() => expect(exp).toHaveBeenCalledWith(1, 'D:\\Wedding'));
    expect((await screen.findByTestId('uploads-export-result')).textContent).toBe('Copied 1, skipped 0 already there.');

    fireEvent.input(field, { target: { value: 'D:\\nowhere' } });
    fireEvent.click(screen.getByTestId('uploads-export'));
    expect((await screen.findByRole('alert')).textContent).toBe("That folder doesn't exist on this computer.");
  });

  it('an empty queue says so', async () => {
    await show(mockAdminApi({ uploads: async () => ({ items: [], total: 0, next_offset: null, pending_count: 0 }) }));
    expect((await screen.findByTestId('uploads-empty')).textContent).toBe('No photos are waiting.');
    expect(screen.queryByTestId('uploads-approve')).toBeNull();
  });

  it('shows a load failure', async () => {
    await show(mockAdminApi({ uploads: async () => Promise.reject(new ApiError(0, 'network', 'Cannot reach it.')) }));
    expect((await screen.findByText('Cannot reach it.')).className).toContain('error');
  });
});

describe('EventDetail uploads tab', () => {
  function detail(api: AdminApi, phone = false) {
    render(
      <ApiContext.Provider value={api}>
        <EventDetail id={1} phone={phone} onTitle={() => {}} />
      </ApiContext.Provider>,
    );
  }

  it('comes after Photos with the waiting count as a badge', async () => {
    detail(mockAdminApi());
    const tab = await screen.findByTestId('tab-uploads');
    const ids = screen.getAllByRole('tab').map((t) => t.dataset.testid);
    expect(ids.indexOf('tab-uploads')).toBe(ids.indexOf('tab-photos') + 1);
    expect(within(tab).getByTestId('uploads-badge').textContent).toBe('4');
    expect(tab.getAttribute('aria-label')).toBe('Uploads, 4 waiting');

    fireEvent.click(tab);
    await waitFor(() => expect(tiles()).toHaveLength(4));
    tick(tiles()[0]);
    fireEvent.click(screen.getByTestId('uploads-approve'));
    await waitFor(() => expect(within(tab).getByTestId('uploads-badge').textContent).toBe('3'));
  });

  it('has no badge when nothing is waiting, and uses the photos icon in the phone dock', async () => {
    const api = mockAdminApi();
    const ev = await api.event(1);
    detail(mockAdminApi({ event: async () => ({ ...ev, pending_uploads: 0 }) }), true);
    const tab = await screen.findByTestId('tab-uploads');
    expect(within(tab).queryByTestId('uploads-badge')).toBeNull();
    expect(tab.textContent).toBe('Uploads');
    const photosIcon = screen.getByTestId('tab-photos').querySelector('svg')?.innerHTML;
    expect(tab.querySelector('svg')?.innerHTML).toBe(photosIcon);
  });
});

describe('sizeText', () => {
  it('shows kilobytes below 1 MB', () => {
    expect(sizeText(12_000)).toBe('12 KB');
    expect(sizeText(12_345)).toBe('12 KB');
    expect(sizeText(850_400)).toBe('850 KB');
    expect(sizeText(999_499)).toBe('999 KB');
  });

  it('never says 0 KB for a file that has bytes', () => {
    expect(sizeText(1)).toBe('1 KB');
    expect(sizeText(499)).toBe('1 KB');
    expect(sizeText(0)).toBe('0 KB');
  });

  it('shows megabytes with one decimal from 1 MB', () => {
    expect(sizeText(999_500)).toBe('1.0 MB');
    expect(sizeText(1_000_000)).toBe('1.0 MB');
    expect(sizeText(2_100_000)).toBe('2.1 MB');
    expect(sizeText(48_760_000)).toBe('48.8 MB');
  });
});

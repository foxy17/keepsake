import type { EventPublic, PhotoItem, PhotoPage, Scope } from '@photofinder/shared';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/preact';
import type { GuestApi, PhotosRequest } from './api';
import { mockGuestApi } from './mock';
import { Gallery } from './screens/Gallery';

// The gallery against server answers with bursts and hidden shots (cleanup on), and without (off).

const event: EventPublic = {
  slug: 'asha-rohan',
  name: 'Asha & Rohan',
  has_cover: false,
  status: 'open',
  entry_fields: { phone: 'hidden', email: 'hidden' },
  theme: 'ledger',
  allow_all_photos: true,
  download_mode: 'originals',
  session: { name: 'Mia', has_selfie: true },
};

type Frame = number | { id: number; hidden?: boolean };

/** A tile: its shown frame and the other frames of its burst. */
function tile(lead: Frame, similar: Frame[] = []): PhotoItem {
  const item = (f: Frame): PhotoItem => {
    const { id, hidden } = typeof f === 'number' ? { id: f, hidden: false } : f;
    return { id, width: 600, height: 400, score: 0.5, ...(hidden ? { hidden: true } : {}) };
  };
  const t = item(lead);
  if (similar.length > 0) t.similar = similar.map(item);
  return t;
}

const page = (items: PhotoItem[], extra: Partial<PhotoPage> = {}): PhotoPage => ({
  items,
  total: items.length,
  next_offset: null,
  ...extra,
});

// Your photos: every frame matched, two bursts collapsed, nothing hidden.
const MINE = page([tile(1, [2, 3]), tile(4), tile(5, [6])], { all_count: 6, hidden_count: 2 });
const MINE_IDS = [1, 2, 3, 4, 5, 6];
// All photos: frames 3 and 7 are hidden shots; shown, they come back marked. Like the server,
// `all_count` counts them either way.
const ALL = page([tile(1, [2]), tile(4), tile(5, [6]), tile(8)], { all_count: 8, hidden_count: 2 });
const ALL_IDS = [1, 4, 5, 8];
const ALL_SHOWN = page([tile(1, [2, { id: 3, hidden: true }]), tile(4), tile(5, [6]), tile({ id: 7, hidden: true }), tile(8)], {
  all_count: 8,
  hidden_count: 2,
});
const ALL_SHOWN_IDS = [1, 4, 5, 7, 8];

/** The server with cleanup on: answers by scope and `showHidden`. */
function cleanupApi(overrides: Partial<GuestApi> = {}) {
  const photos = vi.fn(async (q: PhotosRequest) => (q.scope === 'all' ? (q.showHidden ? ALL_SHOWN : ALL) : MINE));
  const photoIds = vi.fn(async (scope: Scope, _adjust: number, showHidden?: boolean) => ({
    ids: scope === 'all' ? (showHidden ? ALL_SHOWN_IDS : ALL_IDS) : MINE_IDS,
  }));
  const api = mockGuestApi({ photos, photoIds, previewUrl: (id) => `/preview/${id}`, zipUrl: () => '/zip', ...overrides });
  return { api, photos, photoIds };
}

class FakeIO {
  observe() {}
  unobserve() {}
  disconnect() {}
}

function wideLayout() {
  vi.stubGlobal('matchMedia', (query: string) => ({ matches: false, media: query, addEventListener() {}, removeEventListener() {} }));
}

function show(api: GuestApi) {
  api.downloadUrl = (id) => '/download/' + id;
  render(<Gallery api={api} event={event} onSessionError={() => false} onRetake={() => {}} onPage={() => {}} photosRev={null} />);
}

const tiles = () => screen.getAllByTestId('photo-tile');
const shownIds = () => tiles().map((t) => Number(t.getAttribute('data-photo-id')));
const tileOf = (id: number) => tiles().find((t) => Number(t.getAttribute('data-photo-id')) === id)!;
/** The "+N similar" control on the tile of `id`. */
const stackOf = (id: number) => within(tileOf(id).parentElement!).getByTestId('similar-stack');
const viewerPhoto = () => Number(screen.getByTestId('viewer').querySelector('.viewer-img')!.getAttribute('src')!.split('/').pop());
const viewerCount = () => screen.getByTestId('viewer').querySelector('.viewer-count')!.textContent;

async function openAll() {
  fireEvent.click(await screen.findByTestId('tab-all'));
  await waitFor(() => expect(shownIds()).toEqual([1, 4, 5, 8]));
}

function individualDownloads() {
  const ids: number[] = [];
  vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (this: HTMLAnchorElement) {
    ids.push(Number(this.pathname.split('/').pop()));
  });
  return ids;
}

function zipPosts(): string[] {
  const posted: string[] = [];
  vi.spyOn(HTMLFormElement.prototype, 'submit').mockImplementation(function (this: HTMLFormElement) {
    posted.push((this.querySelector('input[name="ids"]') as HTMLInputElement).value);
  });
  return posted;
}

beforeEach(() => {
  vi.stubGlobal('IntersectionObserver', FakeIO);
  wideLayout();
  localStorage.clear();
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('cleanup in the gallery', () => {
  it('Best shots selects just the ranked picks and restores the full gallery when turned off', async () => {
    const files = individualDownloads();
    const picks = [5, 1, 4];
    const api = mockGuestApi({
      photos: async ({ best }) => best ? page(picks.map((id) => tile(id)), { all_count: 3 }) : MINE,
      photoIds: async (_scope, _adjust, _hidden, _ungrouped, best) => ({ ids: best ? picks : MINE_IDS }),
      zipUrl: () => '/zip',
    });
    show(api);
    await screen.findByText('Group similar photos');
    fireEvent.click(screen.getByText('Best shots'));
    await waitFor(() => expect(shownIds()).toEqual(picks));
    expect(screen.queryByText('Group similar photos')).toBeNull();
    expect(screen.getByTestId('photo-count').textContent).toBe('3 photos');
    fireEvent.click(screen.getByTestId('select-toggle'));
    fireEvent.click(screen.getByTestId('select-all'));
    await waitFor(() => expect(screen.getByTestId('selected-count').textContent).toBe('3 selected'));
    fireEvent.click(screen.getByTestId('download-selected'));
    expect(files.sort()).toEqual([1, 4, 5]);
    fireEvent.click(screen.getByText('Done'));
    fireEvent.click(screen.getByText('Best shots'));
    await waitFor(() => expect(shownIds()).toEqual([1, 4, 5]));
    expect(screen.getAllByTestId('similar-stack')).toHaveLength(2);
  });

  it('remembers when a guest turns off grouping and lets them turn it back on', async () => {
    const { api } = cleanupApi({
      photos: async ({ ungrouped }) => ungrouped ? page(MINE_IDS.map((id) => tile(id)), { all_count: 6 }) : MINE,
    });
    show(api);
    fireEvent.click(await screen.findByText('Group similar photos'));
    await waitFor(() => expect(shownIds()).toEqual(MINE_IDS));
    cleanup();
    show(api);
    await waitFor(() => expect(shownIds()).toEqual(MINE_IDS));
    fireEvent.click(screen.getByText('Group similar photos'));
    await waitFor(() => expect(shownIds()).toEqual([1, 4, 5]));
  });

  it('a burst is one tile until it is opened', async () => {
    const { api } = cleanupApi();
    show(api);
    await waitFor(() => expect(shownIds()).toEqual([1, 4, 5]));
    // The heading counts every frame, not the tiles.
    expect(screen.getByTestId('photo-count').textContent).toBe('6 photos');
    expect(screen.getAllByTestId('similar-stack')).toHaveLength(2);
    expect(stackOf(1).textContent).toBe('+2 similar');
    expect(stackOf(5).textContent).toBe('+1 similar');
    expect(stackOf(1).getAttribute('aria-label')).toBe('Show 2 similar photos to Photo 1');

    fireEvent.click(stackOf(1));
    // The other frames sit right after their tile, in place.
    expect(shownIds()).toEqual([1, 2, 3, 4, 5]);
    expect(stackOf(1).textContent).toBe('Show fewer');
    expect(stackOf(1).getAttribute('aria-expanded')).toBe('true');
    expect(stackOf(5).getAttribute('aria-expanded')).toBe('false');

    fireEvent.click(stackOf(1));
    expect(shownIds()).toEqual([1, 4, 5]);
    expect(stackOf(1).textContent).toBe('+2 similar');
  });

  it('opening a burst fetches nothing', async () => {
    const { api, photos, photoIds } = cleanupApi();
    const thumbs = vi.spyOn(api, 'thumbUrl');
    show(api);
    await waitFor(() => expect(shownIds()).toEqual([1, 4, 5]));
    const before = { photos: photos.mock.calls.length, ids: photoIds.mock.calls.length };

    fireEvent.click(stackOf(1));
    fireEvent.click(stackOf(5));
    expect(shownIds()).toEqual([1, 2, 3, 4, 5, 6]);
    await new Promise((r) => setTimeout(r, 20));
    expect(photos.mock.calls.length).toBe(before.photos);
    expect(photoIds.mock.calls.length).toBe(before.ids);
    // The opened frames' thumbnails come from the ids the list already carried.
    expect(thumbs.mock.calls.map(([id]) => id)).toEqual(expect.arrayContaining([2, 3, 6]));
  });

  it('previews a burst frame during selection and keeps the download limited to the picked photo', async () => {
    const { api } = cleanupApi();
    const downloads = individualDownloads();
    show(api);
    await waitFor(() => expect(shownIds()).toEqual([1, 4, 5]));
    fireEvent.click(screen.getByTestId('select-toggle'));
    fireEvent.click(tileOf(4));
    fireEvent.click(stackOf(1));
    const preview = within(tileOf(3).parentElement!).getByRole('button', { name: 'View photo 3' });
    fireEvent.click(preview);
    expect(viewerPhoto()).toBe(3);
    fireEvent.click(screen.getByTestId('viewer-next'));
    expect(viewerPhoto()).toBe(4);
    fireEvent.click(screen.getByTestId('viewer-close'));
    await waitFor(() => expect(document.activeElement).toBe(preview));
    expect(shownIds()).toEqual([1, 2, 3, 4, 5]);
    expect(tileOf(3).getAttribute('aria-pressed')).toBe('false');
    expect(tileOf(4).getAttribute('aria-pressed')).toBe('true');
    fireEvent.click(screen.getByTestId('download-selected'));
    expect(downloads).toEqual([4]);
  });

  it('the viewer skips closed bursts', async () => {
    const { api } = cleanupApi();
    show(api);
    await waitFor(() => expect(shownIds()).toEqual([1, 4, 5]));

    // Opening the collapsed tile opens its shown frame; the next photo is the next tile.
    fireEvent.click(tileOf(1));
    expect(viewerPhoto()).toBe(1);
    expect(viewerCount()).toBe('1 of 3');
    fireEvent.click(screen.getByTestId('viewer-next'));
    expect(viewerPhoto()).toBe(4);
    fireEvent.click(screen.getByTestId('viewer-next'));
    expect(viewerPhoto()).toBe(5);
    expect((screen.getByTestId('viewer-next') as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByTestId('viewer-close'));

    // An open burst's frames are reachable, in place.
    fireEvent.click(stackOf(1));
    fireEvent.click(tileOf(1));
    expect(viewerCount()).toBe('1 of 5');
    const seen = [viewerPhoto()];
    for (let i = 0; i < 4; i++) {
      fireEvent.click(screen.getByTestId('viewer-next'));
      seen.push(viewerPhoto());
    }
    expect(seen).toEqual([1, 2, 3, 4, 5]);
    fireEvent.click(screen.getByTestId('viewer-close'));

    // Opening a frame of the open burst starts the viewer on that frame.
    fireEvent.click(tileOf(3));
    expect(viewerPhoto()).toBe(3);
    expect(viewerCount()).toBe('3 of 5');
  });

  it('Show hidden asks the server again and labels hidden shots', async () => {
    const { api, photos } = cleanupApi();
    show(api);
    await openAll();
    expect(screen.queryAllByText('Hidden')).toHaveLength(0);
    const toggle = screen.getByRole('button', { name: 'Show hidden (2)' });
    expect(toggle.getAttribute('aria-pressed')).toBe('false');
    // Without the toggle, All photos is asked for without hidden shots, and the heading counts
    // only the frames the guest can reach.
    expect(photos).toHaveBeenLastCalledWith({ scope: 'all', offset: 0, limit: 60, adjust: 0 });
    expect(screen.getByTestId('photo-count').textContent).toBe('6 photos');

    fireEvent.click(toggle);
    await waitFor(() => expect(photos).toHaveBeenLastCalledWith({ scope: 'all', offset: 0, limit: 60, adjust: 0, showHidden: true }));
    await waitFor(() => expect(shownIds()).toEqual([1, 4, 5, 7, 8]));
    expect(screen.getByRole('button', { name: 'Show hidden (2)' }).getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByTestId('photo-count').textContent).toBe('8 photos');
    expect(within(tileOf(7)).getByText('Hidden')).toBeTruthy();
    expect(within(tileOf(8)).queryByText('Hidden')).toBeNull();
    // A hidden frame inside a burst is labelled once the burst is open.
    fireEvent.click(stackOf(1));
    expect(within(tileOf(3)).getByText('Hidden')).toBeTruthy();
    expect(within(tileOf(2)).queryByText('Hidden')).toBeNull();

    // Off again: the list is asked for without them.
    fireEvent.click(screen.getByRole('button', { name: 'Show hidden (2)' }));
    await waitFor(() => expect(shownIds()).toEqual([1, 2, 4, 5, 8]));
    expect(photos).toHaveBeenLastCalledWith({ scope: 'all', offset: 0, limit: 60, adjust: 0 });
    expect(screen.queryAllByText('Hidden')).toHaveLength(0);
    expect(screen.getByTestId('photo-count').textContent).toBe('6 photos');
  });

  it('Show hidden is absent in Your photos', async () => {
    const { api, photos } = cleanupApi();
    show(api);
    await waitFor(() => expect(shownIds()).toEqual([1, 4, 5]));
    // Even if a count came along, a guest's own photos hide nothing.
    expect(screen.queryByRole('button', { name: /Show hidden/ })).toBeNull();
    expect(photos.mock.calls.every(([q]) => !('showHidden' in q))).toBe(true);

    await openAll();
    fireEvent.click(screen.getByRole('button', { name: 'Show hidden (2)' }));
    await waitFor(() => expect(shownIds()).toEqual([1, 4, 5, 7, 8]));
    fireEvent.click(screen.getByTestId('tab-mine'));
    await waitFor(() => expect(shownIds()).toEqual([1, 4, 5]));
    expect(screen.queryByRole('button', { name: /Show hidden/ })).toBeNull();
    expect(photos).toHaveBeenLastCalledWith({ scope: 'mine', offset: 0, limit: 60, adjust: 0 });
  });

  it('select all in All photos covers visible tiles and open bursts', async () => {
    const files = individualDownloads();
    const { api, photoIds } = cleanupApi();
    show(api);
    await openAll();
    fireEvent.click(stackOf(5));
    fireEvent.click(screen.getByTestId('select-toggle'));

    // A collapsed tile picked by hand is only its shown frame.
    fireEvent.click(tileOf(1));
    expect(screen.getByTestId('selected-count').textContent).toBe('1 selected');
    fireEvent.click(screen.getByTestId('download-selected'));
    expect(files).toEqual([1]);

    fireEvent.click(screen.getByTestId('select-toggle'));
    fireEvent.click(screen.getByTestId('select-all'));
    await waitFor(() => expect(screen.getByTestId('selected-count').textContent).toBe('5 selected'));
    expect(photoIds).toHaveBeenLastCalledWith('all', 0);
    expect(photoIds.mock.calls.at(-1)).toHaveLength(2);
    expect(tiles().filter((t) => t.getAttribute('aria-pressed') === 'true').map((t) => Number(t.getAttribute('data-photo-id')))).toEqual([
      1, 4, 5, 6, 8,
    ]);
    // The closed burst's other frame (2) is not taken.
    fireEvent.click(screen.getByTestId('download-selected'));
    expect(files.slice(1).sort()).toEqual([1, 4, 5, 6, 8]);
    fireEvent.click(screen.getByText('Done'));

    // With hidden shots shown, the server's answer includes them.
    fireEvent.click(screen.getByRole('button', { name: 'Show hidden (2)' }));
    await waitFor(() => expect(shownIds()).toEqual([1, 4, 5, 6, 7, 8]));
    fireEvent.click(screen.getByTestId('select-toggle'));
    fireEvent.click(screen.getByTestId('select-all'));
    await waitFor(() => expect(screen.getByTestId('selected-count').textContent).toBe('6 selected'));
    expect(photoIds).toHaveBeenLastCalledWith('all', 0, true);
  });

  it('select all in Your photos covers every frame', async () => {
    const posted = zipPosts();
    const { api, photoIds } = cleanupApi();
    show(api);
    await waitFor(() => expect(shownIds()).toEqual([1, 4, 5]));
    fireEvent.click(screen.getByTestId('select-toggle'));
    fireEvent.click(screen.getByTestId('select-all'));
    // Every frame, the collapsed ones too, although no burst is open.
    await waitFor(() => expect(screen.getByTestId('selected-count').textContent).toBe('6 selected'));
    expect(photoIds).toHaveBeenLastCalledWith('mine', 0);
    expect(photoIds.mock.calls.at(-1)).toHaveLength(2);
    fireEvent.click(screen.getByTestId('download-selected'));
    expect(posted[0].split(',').map(Number).sort((a, b) => a - b)).toEqual(MINE_IDS);
  });

  it('a sharing change keeps the picked frames of an open burst', async () => {
    let withdrawn = false;
    const allNow = () => (withdrawn ? page(ALL.items.filter((t) => t.id !== 8), { all_count: 7, hidden_count: 2 }) : ALL);
    const { api } = cleanupApi({
      photos: async (q) => (q.scope === 'all' ? allNow() : MINE),
      photoIds: async (scope) => ({ ids: scope === 'all' ? ALL_IDS.filter((id) => !withdrawn || id !== 8) : MINE_IDS }),
    });
    const props = { api, event, onSessionError: () => false, onRetake: () => {}, onPage: () => {} };
    const { rerender } = render(<Gallery {...props} photosRev={{ rev: 1 }} />);
    await openAll();
    fireEvent.click(stackOf(5));
    fireEvent.click(screen.getByTestId('select-toggle'));
    fireEvent.click(tileOf(6));
    fireEvent.click(tileOf(8));
    expect(screen.getByTestId('selected-count').textContent).toBe('2 selected');

    // The owner stops sharing photo 8: the heartbeat's revision moves on.
    withdrawn = true;
    rerender(<Gallery {...props} photosRev={{ rev: 2 }} />);
    await waitFor(() => expect(shownIds()).toEqual([1, 4, 5, 6]));
    await waitFor(() => expect(screen.getByTestId('photo-count').textContent).toBe('5 photos'));
    // The open burst's frame stays picked although the ids name tiles only; the withdrawn photo goes.
    expect(screen.getByTestId('selected-count').textContent).toBe('1 selected');
    expect(tileOf(6).getAttribute('aria-pressed')).toBe('true');
  });

  it('a revision change reloads the list in place and keeps the viewer', async () => {
    // Your photos: 150 tiles, the first a burst, so the list carries cleanup data.
    const all = Array.from({ length: 150 }, (_, i) => (i === 0 ? tile(1, [1001]) : tile(i + 1)));
    const photos = vi.fn(async (q: PhotosRequest) => {
      const items = all.slice(q.offset, q.offset + q.limit);
      const end = q.offset + items.length;
      return page(items, { total: all.length, next_offset: end < all.length ? end : null, all_count: 151, hidden_count: 0 });
    });
    const { api } = cleanupApi({ photos, photoIds: async () => ({ ids: [...all.map((t) => t.id), 1001] }) });
    const props = { api, event, onSessionError: () => false, onRetake: () => {}, onPage: () => {} };
    const { rerender } = render(<Gallery {...props} photosRev={{ rev: 1 }} />);
    await waitFor(() => expect(tiles()).toHaveLength(60));
    // The viewer near the end of what is loaded pulls the next page.
    fireEvent.click(tileOf(59));
    await waitFor(() => expect(tiles()).toHaveLength(120));
    fireEvent.click(screen.getByTestId('viewer-close'));
    fireEvent.click(tileOf(70));
    expect(viewerPhoto()).toBe(70);
    expect(photos).toHaveBeenCalledTimes(2);

    rerender(<Gallery {...props} photosRev={{ rev: 2 }} />);
    // Everything loaded comes again in one request, not page 1 alone.
    await waitFor(() => expect(photos).toHaveBeenCalledTimes(3));
    expect(photos).toHaveBeenLastCalledWith({ scope: 'mine', offset: 0, limit: 120, adjust: 0 });
    await waitFor(() => expect(screen.getByTestId('photo-count').textContent).toBe('151 photos'));
    expect(tiles()).toHaveLength(120);
    expect(screen.getByTestId('viewer')).toBeTruthy();
    expect(viewerPhoto()).toBe(70);
    expect(viewerCount()).toBe('70 of 150');
  });

  it('a reload asks in steps of at most 200 tiles', async () => {
    const all = Array.from({ length: 450 }, (_, i) => (i === 0 ? tile(1, [1001]) : tile(i + 1)));
    const photos = vi.fn(async (q: PhotosRequest) => {
      const items = all.slice(q.offset, q.offset + q.limit);
      const end = q.offset + items.length;
      return page(items, { total: all.length, next_offset: end < all.length ? end : null, all_count: 451 });
    });
    const { api } = cleanupApi({ photos, photoIds: async () => ({ ids: [...all.map((t) => t.id), 1001] }) });
    const props = { api, event, onSessionError: () => false, onRetake: () => {}, onPage: () => {} };
    const { rerender } = render(<Gallery {...props} photosRev={{ rev: 1 }} />);
    await waitFor(() => expect(tiles()).toHaveLength(60));
    // Walk the viewer to the end of what is loaded, five times, to load 300 tiles.
    for (let loaded = 60; loaded < 300; loaded += 60) {
      fireEvent.click(tileOf(loaded - 1));
      await waitFor(() => expect(tiles()).toHaveLength(loaded + 60));
      fireEvent.click(screen.getByTestId('viewer-close'));
    }
    photos.mockClear();
    rerender(<Gallery {...props} photosRev={{ rev: 2 }} />);
    await waitFor(() => expect(photos).toHaveBeenCalledTimes(2));
    expect(photos.mock.calls.map(([q]) => [q.offset, q.limit])).toEqual([
      [0, 200],
      [200, 100],
    ]);
    await waitFor(() => expect(tiles()).toHaveLength(300));
  });

  it('the viewer follows its photo into a burst', async () => {
    let regrouped = false;
    const { api } = cleanupApi({
      photos: async (q) =>
        q.scope === 'all' && regrouped ? page([tile(1, [2]), tile(4), tile(5, [6, 8])], { all_count: 8, hidden_count: 2 }) : q.scope === 'all' ? ALL : MINE,
      photoIds: async (scope) => ({ ids: scope === 'all' ? (regrouped ? [1, 4, 5] : ALL_IDS) : MINE_IDS }),
    });
    const props = { api, event, onSessionError: () => false, onRetake: () => {}, onPage: () => {} };
    const { rerender } = render(<Gallery {...props} photosRev={{ rev: 1 }} />);
    await openAll();
    fireEvent.click(tileOf(8));
    expect(viewerPhoto()).toBe(8);

    // Photo 8 now belongs to the burst led by 5.
    regrouped = true;
    rerender(<Gallery {...props} photosRev={{ rev: 2 }} />);
    await waitFor(() => expect(stackOf(5).getAttribute('aria-expanded')).toBe('true'));
    expect(screen.getByTestId('viewer')).toBeTruthy();
    expect(viewerPhoto()).toBe(8);
    expect(viewerCount()).toBe('5 of 5');
    expect(shownIds()).toEqual([1, 4, 5, 6, 8]);
  });

  it('after a regroup the selection keeps only what is still listed', async () => {
    let regrouped = false;
    const { api } = cleanupApi({
      photos: async (q) => (q.scope === 'all' ? (regrouped ? page([tile(1, [2]), tile(4), tile(5), tile(8)], { all_count: 7, hidden_count: 2 }) : ALL) : MINE),
    });
    const props = { api, event, onSessionError: () => false, onRetake: () => {}, onPage: () => {} };
    const { rerender } = render(<Gallery {...props} photosRev={{ rev: 1 }} />);
    await openAll();
    fireEvent.click(stackOf(1));
    fireEvent.click(stackOf(5));
    fireEvent.click(screen.getByTestId('select-toggle'));
    fireEvent.click(tileOf(2));
    fireEvent.click(tileOf(6));
    fireEvent.click(tileOf(4));
    expect(screen.getByTestId('selected-count').textContent).toBe('3 selected');

    // Photo 6 leaves burst 5 (the owner hid it); the tiles' ids are the same as before.
    regrouped = true;
    rerender(<Gallery {...props} photosRev={{ rev: 2 }} />);
    await waitFor(() => expect(shownIds()).toEqual([1, 2, 4, 5, 8]));
    await waitFor(() => expect(screen.getByTestId('selected-count').textContent).toBe('2 selected'));
    expect(tileOf(2).getAttribute('aria-pressed')).toBe('true');
    expect(tileOf(4).getAttribute('aria-pressed')).toBe('true');
  });

  it('cleanup turning on mid-visit brings in +N similar', async () => {
    let on = false;
    const photos = vi.fn(async (q: PhotosRequest) =>
      q.scope === 'all'
        ? on
          ? page([tile(1, [2]), tile(3), tile(4)], { all_count: 4, hidden_count: 0 })
          : page([tile(1), tile(2), tile(3), tile(4)])
        : page([tile(1), tile(2), tile(3), tile(4)]),
    );
    const photoIds = vi.fn(async (scope: Scope) => ({ ids: scope === 'all' && on ? [1, 3, 4] : [1, 2, 3, 4] }));
    const api = mockGuestApi({ photos, photoIds });
    const props = { api, event, onSessionError: () => false, onRetake: () => {}, onPage: () => {} };
    const { rerender } = render(<Gallery {...props} photosRev={{ rev: 1 }} />);
    fireEvent.click(await screen.findByTestId('tab-all'));
    await waitFor(() => expect(shownIds()).toEqual([1, 2, 3, 4]));
    expect(screen.queryByTestId('similar-stack')).toBeNull();

    // The owner turns cleanup on: the server collapses 1 and 2 into one tile.
    on = true;
    rerender(<Gallery {...props} photosRev={{ rev: 2 }} />);
    await waitFor(() => expect(shownIds()).toEqual([1, 3, 4]));
    expect(stackOf(1).textContent).toBe('+1 similar');
    expect(screen.getByTestId('photo-count').textContent).toBe('4 photos');
  });

  it('with cleanup off nothing changes', async () => {
    const files = individualDownloads();
    const off = page([tile(1), tile(2), tile(3), tile(4)]);
    const photos = vi.fn(async (_q: PhotosRequest) => off);
    const photoIds = vi.fn(async (_scope: Scope, _adjust: number, _showHidden?: boolean) => ({ ids: [1, 2, 3, 4] }));
    show(mockGuestApi({ photos, photoIds, previewUrl: (id) => `/preview/${id}`, zipUrl: () => '/zip' }));
    await waitFor(() => expect(shownIds()).toEqual([1, 2, 3, 4]));
    expect(screen.getByTestId('photo-count').textContent).toBe('4 photos');
    expect(screen.queryByTestId('similar-stack')).toBeNull();
    // The eye cue on a regular tile adds no extra tab stop.
    expect(screen.queryByTestId('photo-preview')).toBeNull();
    expect(tiles().every((t) => t.parentElement!.querySelectorAll('button').length === 1)).toBe(true);
    expect(screen.queryByRole('button', { name: /Show hidden/ })).toBeNull();

    fireEvent.click(tileOf(2));
    expect(viewerPhoto()).toBe(2);
    expect(viewerCount()).toBe('2 of 4');
    fireEvent.click(screen.getByTestId('viewer-next'));
    expect(viewerPhoto()).toBe(3);
    fireEvent.click(screen.getByTestId('viewer-close'));

    await openAllOff();
    expect(screen.queryByRole('button', { name: /Show hidden/ })).toBeNull();
    fireEvent.click(screen.getByTestId('select-toggle'));
    fireEvent.click(screen.getByTestId('select-all'));
    await waitFor(() => expect(screen.getByTestId('selected-count').textContent).toBe('4 selected'));
    fireEvent.click(screen.getByTestId('download-selected'));
    expect(files).toEqual([1, 2, 3, 4]);

    // Requests are the ones made before cleanup existed.
    for (const [q] of photos.mock.calls) expect(Object.keys(q).sort()).toEqual(['adjust', 'limit', 'offset', 'scope']);
    for (const call of photoIds.mock.calls) expect(call.filter((a) => a !== undefined)).toHaveLength(2);

    async function openAllOff() {
      fireEvent.click(screen.getByTestId('tab-all'));
      await waitFor(() => expect(photos).toHaveBeenLastCalledWith({ scope: 'all', offset: 0, limit: 60, adjust: 0 }));
      await waitFor(() => expect(shownIds()).toEqual([1, 2, 3, 4]));
    }
  });
});

import type { EventPublic, PhotoItem, PhotoPage } from '@photofinder/shared';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/preact';
import { useState } from 'preact/hooks';
import type { GuestApi } from '../api';
import { mockGuestApi } from '../mock';
import { Gallery } from '../screens/Gallery';
import { Viewer } from './Viewer';

/** Every `new Image()` the viewer makes, with each `src` it was given in order. */
let made: FakeImage[] = [];
class FakeImage {
  sets: string[] = [];
  constructor() {
    made.push(this);
  }
  set src(value: string) {
    this.sets.push(value);
  }
  get src(): string {
    return this.sets[this.sets.length - 1] ?? '';
  }
}

const items: PhotoItem[] = [1, 2, 3, 4].map((id) => ({ id, width: 4, height: 3, score: null }));

function Harness({ start }: { start: number }) {
  const [index, setIndex] = useState(start);
  const [open, setOpen] = useState(true);
  if (!open) return null;
  return (
    <Viewer
      items={items}
      index={index}
      total={items.length}
      hasMore={false}
      thumbUrl={(id) => `/t/${id}`}
      previewUrl={(id) => `/p/${id}`}
      downloadUrl={null}
      onIndex={setIndex}
      onClose={() => setOpen(false)}
      onNeedMore={() => {}}
    />
  );
}

/** The current photo's preview finishes loading. */
function loadPreview() {
  fireEvent.load(document.querySelector('.viewer-img')!);
}

beforeEach(() => {
  made = [];
  vi.stubGlobal('Image', FakeImage);
});
afterEach(() => {
  vi.unstubAllGlobals();
});

it('pans a zoomed preview without swiping away, then fits the next photo and keeps downloads off', () => {
  render(<Harness start={0} />);
  loadPreview();
  const zoom = screen.getByTestId('viewer-zoom');
  const stage = document.querySelector('.viewer-stage')!;
  function swipe() {
    fireEvent.touchStart(stage, { touches: [{ clientX: 160, clientY: 80 }] });
    fireEvent.touchEnd(stage, { changedTouches: [{ clientX: 60, clientY: 80 }] });
  }
  fireEvent.click(zoom);
  expect(zoom.textContent).toBe('Fit');
  swipe();
  expect(screen.getByText('1 of 4')).toBeTruthy();
  fireEvent.click(zoom);
  swipe();
  expect(screen.getByText('2 of 4')).toBeTruthy();
  loadPreview();
  fireEvent.click(zoom);
  fireEvent.click(screen.getByTestId('viewer-next'));
  loadPreview();
  expect(zoom.textContent).toBe('Zoom');
  expect(screen.queryByTestId('viewer-download')).toBeNull();
});

describe('Viewer prefetch', () => {
  it('prefetches the next preview only after the current one loads', async () => {
    render(<Harness start={0} />);
    await waitFor(() => expect(screen.getByTestId('viewer')).toBeTruthy());
    expect(made).toHaveLength(0);

    loadPreview();
    await waitFor(() => expect(made).toHaveLength(1));
    expect(made[0].sets).toEqual(['/p/2']);
  });

  it('cancels the prefetch when the guest goes back instead', async () => {
    render(<Harness start={1} />);
    loadPreview();
    await waitFor(() => expect(made).toHaveLength(1));
    expect(made[0].sets).toEqual(['/p/3']);

    fireEvent.click(screen.getByTestId('viewer-prev'));
    await waitFor(() => expect(made[0].sets).toEqual(['/p/3', '']));
    // Photo 1 has not loaded yet, so nothing new is fetched behind it.
    expect(made).toHaveLength(1);
  });

  it('keeps the prefetch when the guest moves to that photo', async () => {
    render(<Harness start={0} />);
    loadPreview();
    await waitFor(() => expect(made).toHaveLength(1));

    fireEvent.click(screen.getByTestId('viewer-next'));
    await waitFor(() => expect(screen.getByText('2 of 4')).toBeTruthy());
    expect(made).toHaveLength(1);
    expect(made[0].sets).toEqual(['/p/2']);

    loadPreview();
    await waitFor(() => expect(made).toHaveLength(2));
    expect(made[1].sets).toEqual(['/p/3']);
    expect(made[0].sets).toEqual(['/p/2']);
  });

  it('waits for a revisited preview to load again before prefetching', async () => {
    render(<Harness start={1} />);
    loadPreview();
    await waitFor(() => expect(made).toHaveLength(1));
    expect(made[0].sets).toEqual(['/p/3']);

    // On to photo 3, then straight back to 2 before 3 has loaded.
    fireEvent.click(screen.getByTestId('viewer-next'));
    await waitFor(() => expect(screen.getByText('3 of 4')).toBeTruthy());
    fireEvent.click(screen.getByTestId('viewer-prev'));
    await waitFor(() => expect(made[0].sets).toEqual(['/p/3', '']));
    // Photo 2's preview is loading again in a new element: nothing else starts beside it.
    expect(made).toHaveLength(1);

    loadPreview();
    await waitFor(() => expect(made).toHaveLength(2));
    expect(made[1].sets).toEqual(['/p/3']);
  });

  it('cancels the prefetch on close', async () => {
    render(<Harness start={0} />);
    loadPreview();
    await waitFor(() => expect(made).toHaveLength(1));

    fireEvent.click(screen.getByTestId('viewer-close'));
    await waitFor(() => expect(made[0].sets).toEqual(['/p/2', '']));
  });
});

describe('Not me', () => {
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

  const tile = (id: number, similar: number[] = []): PhotoItem => ({
    id,
    width: 600,
    height: 400,
    score: 0.5,
    ...(similar.length ? { similar: similar.map((s) => ({ id: s, width: 600, height: 400, score: 0.5 })) } : {}),
  });
  const page = (items: PhotoItem[]): PhotoPage => ({ items, total: items.length, next_offset: null });

  class FakeIO {
    observe() {}
    unobserve() {}
    disconnect() {}
  }

  beforeEach(() => {
    vi.stubGlobal('IntersectionObserver', FakeIO);
    localStorage.clear();
  });
  afterEach(() => cleanup());

  function show(api: GuestApi, props: { linkLabel?: string; hasSelfie?: boolean } = {}) {
    render(
      <Gallery api={api} event={event} onSessionError={() => false} onRetake={() => {}} onPage={() => {}} photosRev={null} {...props} />,
    );
  }

  const tileIds = () => screen.getAllByTestId('photo-tile').map((t) => Number(t.getAttribute('data-photo-id')));
  const viewerPhoto = () => Number(screen.getByTestId('viewer').querySelector('.viewer-img')!.getAttribute('src')!.split('/').pop());
  const viewerCount = () => screen.getByTestId('viewer').querySelector('.viewer-count')!.textContent;

  async function openPhoto(id: number) {
    await waitFor(() => expect(tileIds()).toContain(id));
    fireEvent.click(screen.getAllByTestId('photo-tile')[tileIds().indexOf(id)]);
    await screen.findByTestId('viewer');
  }

  it('Not me removes the photo and offers Undo', async () => {
    // The server's own list: Not me takes a photo out, Undo puts it back.
    let listed = [4, 5, 6];
    const photos = vi.fn(async () => page(listed.map((id) => tile(id))));
    const notMe = vi.fn(async (id: number, on: boolean) => {
      listed = on ? listed.filter((x) => x !== id) : [4, 5, 6];
    });
    show(mockGuestApi({ photos, notMe, previewUrl: (id) => `/preview/${id}` }));
    await openPhoto(5);
    fireEvent.click(screen.getByTestId('not-me'));
    await waitFor(() => expect(notMe).toHaveBeenCalledWith(5, true));
    // The viewer moves on to the next photo; the photo has left the list.
    await waitFor(() => expect(viewerPhoto()).toBe(6));
    expect(viewerCount()).toBe('2 of 2');
    expect(tileIds()).toEqual([4, 6]);
    expect(screen.getByTestId('photo-count').textContent).toBe('2 photos');

    const toast = screen.getByRole('status');
    expect(toast.textContent).toContain('Removed from your photos.');
    const asked = photos.mock.calls.length;
    fireEvent.click(within(toast).getByRole('button', { name: 'Undo' }));
    await waitFor(() => expect(notMe).toHaveBeenCalledWith(5, false));
    // The list is read again, and the photo is back.
    await waitFor(() => expect(photos.mock.calls.length).toBeGreaterThan(asked));
    await waitFor(() => expect(tileIds()).toEqual([4, 5, 6]));
    expect(screen.queryByRole('button', { name: 'Undo' })).toBeNull();
    // The viewer stayed on the photo it showed, and focus is on the Not me that was undone.
    expect(viewerPhoto()).toBe(6);
    expect(document.activeElement).toBe(screen.getByTestId('not-me'));
  });

  it('Not me on a burst leaves its other frames, and on the last photo shows the one before', async () => {
    const photos = vi.fn(async () => page([tile(1, [2, 3]), tile(4)]));
    const notMe = vi.fn(async () => {});
    show(mockGuestApi({ photos, notMe, previewUrl: (id) => `/preview/${id}` }));
    await openPhoto(1);
    fireEvent.click(screen.getByTestId('not-me'));
    // Frame 2 now leads the burst, with 3 still behind "+1 similar".
    await waitFor(() => expect(viewerPhoto()).toBe(2));
    expect(tileIds()).toEqual([2, 4]);
    expect(screen.getAllByTestId('similar-stack')[0].textContent).toBe('+1 similar');

    fireEvent.click(screen.getByTestId('viewer-next'));
    await waitFor(() => expect(viewerPhoto()).toBe(4));
    fireEvent.click(screen.getByTestId('not-me'));
    await waitFor(() => expect(viewerPhoto()).toBe(2));
    expect(tileIds()).toEqual([2]);

    // The burst's last frame stands alone, then nothing is left to show and the viewer closes.
    fireEvent.click(screen.getByTestId('not-me'));
    await waitFor(() => expect(viewerPhoto()).toBe(3));
    expect(tileIds()).toEqual([3]);
    expect(screen.queryByTestId('similar-stack')).toBeNull();
    fireEvent.click(screen.getByTestId('not-me'));
    await waitFor(() => expect(screen.queryByTestId('viewer')).toBeNull());
    // Focus goes to the count, rather than to the top of the page.
    await waitFor(() => expect(document.activeElement).toBe(screen.getByTestId('photo-count')));
  });

  it('Undo in the grid puts focus on the count', async () => {
    const notMe = vi.fn(async () => {});
    show(mockGuestApi({ photos: async () => page([tile(4), tile(5)]), notMe, previewUrl: (id) => `/preview/${id}` }));
    await openPhoto(5);
    fireEvent.click(screen.getByTestId('not-me'));
    await waitFor(() => expect(tileIds()).toEqual([4]));
    fireEvent.click(screen.getByTestId('viewer-close'));
    await waitFor(() => expect(screen.queryByTestId('viewer')).toBeNull());
    fireEvent.click(within(screen.getByRole('status')).getByRole('button', { name: 'Undo' }));
    await waitFor(() => expect(notMe).toHaveBeenCalledWith(5, false));
    expect(document.activeElement).toBe(screen.getByTestId('photo-count'));
  });

  it('Not me is absent for All photos and for link photos', async () => {
    const photos = vi.fn(async () => page([tile(4), tile(5)]));
    show(mockGuestApi({ photos, previewUrl: (id) => `/preview/${id}` }));
    await openPhoto(4);
    expect(screen.getByTestId('not-me').textContent).toBe('Not me');
    fireEvent.click(screen.getByTestId('viewer-close'));
    await waitFor(() => expect(screen.queryByTestId('viewer')).toBeNull());

    fireEvent.click(screen.getByTestId('tab-all'));
    await waitFor(() => expect(photos).toHaveBeenLastCalledWith(expect.objectContaining({ scope: 'all' })));
    await openPhoto(4);
    expect(screen.queryByTestId('not-me')).toBeNull();
    cleanup();

    show(mockGuestApi({ photos, previewUrl: (id) => `/preview/${id}` }), { linkLabel: 'Photos picked for you', hasSelfie: false });
    await waitFor(() => expect(photos).toHaveBeenLastCalledWith(expect.objectContaining({ scope: 'link' })));
    await openPhoto(5);
    expect(screen.queryByTestId('not-me')).toBeNull();
  });
});

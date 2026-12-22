import type { EventPublic, PhotoPage, SelfieStatus } from '@photofinder/shared';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/preact';
import { App, CLOSED_POLL_MS, HEARTBEAT_MS } from './app';
import { ApiError, LINK_GONE, type GuestApi } from './api';
import { closedText } from './lib/closed';
import { MOCK_LINK, mockGuestApi } from './mock';

// jsdom has no canvas: skip the real re-encode.
vi.mock('./lib/selfie', async (importOriginal) => {
  const orig = await importOriginal<typeof import('./lib/selfie')>();
  return { ...orig, fileToJpeg: vi.fn(async () => new Blob(['jpeg'], { type: 'image/jpeg' })) };
});

const baseEvent: EventPublic = {
  slug: 'asha-rohan',
  name: 'Asha & Rohan',
  has_cover: false,
  status: 'open',
  entry_fields: { phone: 'hidden', email: 'hidden' },
  theme: 'ledger',
  allow_all_photos: true,
  download_mode: 'originals',
  session: null,
};

function withEvent(patch: Partial<EventPublic> = {}): Pick<GuestApi, 'event'> {
  return { event: vi.fn(async () => ({ ...baseEvent, ...patch })) };
}

const signedIn = { session: { name: 'Mia', has_selfie: true } };
// 14 March 2027.
const EXPIRED_AT = 1805000000;

function page(ids: number[], total = ids.length, next: number | null = null): PhotoPage {
  return { items: ids.map((id) => ({ id, width: 600, height: 400, score: 0.5 })), total, next_offset: next };
}

function range(from: number, n: number): number[] {
  return Array.from({ length: n }, (_, i) => from + i);
}

let observers: FakeIO[] = [];
class FakeIO {
  constructor(public cb: IntersectionObserverCallback) {
    observers.push(this);
  }
  observe() {}
  unobserve() {}
  disconnect() {}
  fire() {
    this.cb([{ isIntersecting: true } as IntersectionObserverEntry], this as unknown as IntersectionObserver);
  }
}

function fill(testId: string, value: string) {
  fireEvent.input(screen.getByTestId(testId), { target: { value } });
}

function chooseFile() {
  const input = screen.getByTestId('selfie-file') as HTMLInputElement;
  const file = new File(['x'], 'me.jpg', { type: 'image/jpeg' });
  Object.defineProperty(input, 'files', { value: [file], configurable: true });
  fireEvent.change(input);
}

beforeEach(() => {
  observers = [];
  vi.stubGlobal('IntersectionObserver', FakeIO);
  localStorage.clear();
});

// Fake only the timers, so promises and Preact's render queue still flush on their own.
function useFakeClock() {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval'] });
}

async function advance(ms: number) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
}

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.location.hash = '';
});

it('lets a contributor reach an empty browsable album without a selfie', async () => {
  const photos = vi.fn(async () => page([]));
  const session = { name: 'Mia', has_selfie: false };
  render(<App api={mockGuestApi({ ...withEvent({ session, uploads_open: true }), photos })} />);
  fireEvent.click(await screen.findByText('Browse and add photos'));
  await screen.findByTestId('empty-upload');
  expect(photos).toHaveBeenCalledWith(expect.objectContaining({ scope: 'all' }));
});

it('keeps My photos in the phone dock before a selfie and returns to highlights after cancelling', async () => {
  vi.stubGlobal('matchMedia', () => ({ matches: true, addEventListener() {}, removeEventListener() {} }));
  const photos = vi.fn(async () => page([9]));
  render(<App api={mockGuestApi({
    ...withEvent({ allow_all_photos: false, highlights: true, session: { name: 'Mia', has_selfie: false } }), photos,
  })} />);
  const mine = await screen.findByRole('tab', { name: 'My photos' });
  expect(mine.closest('nav')).toBeTruthy();
  expect(screen.getByTestId('tab-highlights').getAttribute('aria-selected')).toBe('true');
  fireEvent.click(mine);
  fireEvent.click(await screen.findByText('Back to photos'));
  await screen.findByTestId('photo-tile');
  expect(photos).toHaveBeenLastCalledWith(expect.objectContaining({ scope: 'highlights' }));
  expect(screen.getByRole('tab', { name: 'My photos' })).toBeTruthy();
});

it('lets a guest cancel selfie search and return to the only published collection', async () => {
  const api = mockGuestApi({
    ...withEvent({ allow_all_photos: false, highlights: true, session: { name: 'Mia', has_selfie: false } }),
    photos: async () => page([9]),
  });
  render(<App api={api} />);
  await screen.findByTestId('highlights-heading');
  fireEvent.click(screen.getByTestId('find-me'));
  fireEvent.click(await screen.findByText('Back to photos'));
  await screen.findByTestId('highlights-heading');
  expect(await screen.findAllByTestId('photo-tile')).toHaveLength(1);
});

describe('gallery-only mode', () => {
  it('opens the selected highlights directly when the full gallery is private', async () => {
    const photos = vi.fn(async () => page([4, 9]));
    render(<App api={mockGuestApi({
      ...withEvent({ gallery_only: true, allow_all_photos: false, highlights: true, session: { name: 'Ann', has_selfie: false } }),
      photos,
    })} />);
    await screen.findByTestId('highlights-heading');
    expect(await screen.findAllByTestId('photo-tile')).toHaveLength(2);
    expect(photos).toHaveBeenCalledWith(expect.objectContaining({ scope: 'highlights' }));
    expect(screen.queryByTestId('tab-all')).toBeNull();
  });

  it('opens All photos after sign-in and omits selfie controls', async () => {
    const photos = vi.fn(async () => page([1]));
    const enter = async () => ({ name: 'Mia', has_selfie: false });
    render(<App api={mockGuestApi({ ...withEvent({ gallery_only: true }), photos, enter })} />);
    await screen.findByText(/Selfie search is off/);
    fill('enter-name', 'Mia');
    fill('enter-password', 'rose');
    fireEvent.click(screen.getByTestId('enter-submit'));
    await screen.findByTestId('all-heading');
    await waitFor(() => expect(photos).toHaveBeenCalled());
    expect(screen.queryByTestId('find-me')).toBeNull();
    expect(screen.queryByTestId('selfie-file')).toBeNull();
  });

  it('explains when a private link is required without soliciting credentials', async () => {
    render(<App api={mockGuestApi(withEvent({ gallery_only: true, allow_all_photos: false }))} />);
    await screen.findByText(/Ask the host for a personal or family link/);
    expect(screen.queryByTestId('enter-submit')).toBeNull();
  });

  it('opens an existing link session even when All photos is disabled', async () => {
    const session = { name: 'Mia', has_selfie: false, link_label: 'Family' };
    render(<App api={mockGuestApi({ ...withEvent({ gallery_only: true, allow_all_photos: false, session }), photos: async () => page([1]) })} />);
    await screen.findByTestId('link-heading');
    expect(screen.queryByTestId('find-me')).toBeNull();
  });
});

describe('landing', () => {
  it('shows the event name and blocks submit without a name', async () => {
    const enter = vi.fn();
    render(<App api={mockGuestApi({ ...withEvent(), enter })} />);
    expect(await screen.findByRole('heading', { name: 'Asha & Rohan' })).toBeTruthy();
    fill('enter-password', 'rose');
    fireEvent.click(screen.getByTestId('enter-submit'));
    expect(enter).not.toHaveBeenCalled();
    expect(screen.getByTestId('enter-name').getAttribute('aria-invalid')).toBe('true');
  });

  it('applies the event theme before displaying the guest form', async () => {
    render(<App api={mockGuestApi(withEvent({ theme: 'limon' }))} />);
    await screen.findByTestId('enter-submit');
    expect(document.documentElement.dataset.theme).toBe('limon');
  });

  it('shows the cover image only when has_cover', async () => {
    const withCover = mockGuestApi(withEvent({ has_cover: true }));
    const first = render(<App api={withCover} />);
    await screen.findByRole('heading', { name: 'Asha & Rohan' });
    expect(first.container.querySelector(`img[src="${withCover.coverUrl()}"]`)).not.toBeNull();
    first.unmount();

    const without = mockGuestApi(withEvent({ has_cover: false }));
    const second = render(<App api={without} />);
    await screen.findByRole('heading', { name: 'Asha & Rohan' });
    expect(second.container.querySelector(`img[src="${without.coverUrl()}"]`)).toBeNull();
  });

  it('insets a cover narrower than the screen at its natural width, and keeps a wide one edge to edge', async () => {
    const api = mockGuestApi(withEvent({ has_cover: true }));
    vi.spyOn(window, 'innerWidth', 'get').mockReturnValue(1440);
    const loadWith = (img: HTMLImageElement, width: number) => {
      Object.defineProperty(img, 'naturalWidth', { value: width, configurable: true });
      fireEvent.load(img);
    };

    const small = render(<App api={api} />);
    await screen.findByRole('heading', { name: 'Asha & Rohan' });
    loadWith(small.container.querySelector(`img[src="${api.coverUrl()}"]`) as HTMLImageElement, 250);
    const cover = screen.getByTestId('cover');
    await waitFor(() => expect(cover.classList.contains('is-inset')).toBe(true));
    expect((cover.querySelector('.cover-frame') as HTMLElement).style.maxWidth).toBe('250px');
    small.unmount();

    const wide = render(<App api={api} />);
    await screen.findByRole('heading', { name: 'Asha & Rohan' });
    loadWith(wide.container.querySelector(`img[src="${api.coverUrl()}"]`) as HTMLImageElement, 2400);
    await waitFor(() => expect(screen.getByTestId('cover')).toBeTruthy());
    expect(screen.getByTestId('cover').classList.contains('is-inset')).toBe(false);
  });

  it('shows the Keepsake mark in the ornament, behind the event name', async () => {
    const { container } = render(<App api={mockGuestApi(withEvent())} />);
    await screen.findByRole('heading', { name: 'Asha & Rohan' });
    const mark = container.querySelector('.ornament img.ornament-mark') as HTMLImageElement;
    expect(mark).not.toBeNull();
    expect(mark.getAttribute('alt')).toBe('');
  });

  it('shows only the contact boxes the event asks for', async () => {
    const enter = vi.fn(async () => ({ name: 'Mia', has_selfie: false }));
    const first = render(<App api={mockGuestApi({ ...withEvent({ entry_fields: { phone: 'required', email: 'optional' } }), enter })} />);
    expect(await screen.findByLabelText('Phone number')).toBeTruthy();
    expect(screen.getByLabelText('Email address (optional)')).toBeTruthy();
    fill('enter-name', 'Mia');
    fill('enter-password', 'rose');
    fireEvent.click(screen.getByTestId('enter-submit'));
    expect(enter).not.toHaveBeenCalled();
    expect(screen.getByTestId('enter-phone').getAttribute('aria-invalid')).toBe('true');
    expect(document.activeElement).toBe(screen.getByTestId('enter-phone'));
    fill('enter-phone', '+91 98765 43210');
    fireEvent.click(screen.getByTestId('enter-submit'));
    await waitFor(() => expect(enter).toHaveBeenCalledWith({ name: 'Mia', phone: '+91 98765 43210', password: 'rose' }));
    first.unmount();

    render(<App api={mockGuestApi({ ...withEvent(), enter })} />);
    await screen.findByTestId('enter-name');
    expect(screen.queryByTestId('enter-phone')).toBeNull();
    expect(screen.queryByTestId('enter-email')).toBeNull();
    fill('enter-name', 'Mia');
    fill('enter-password', 'rose');
    fireEvent.click(screen.getByTestId('enter-submit'));
    await waitFor(() => expect(enter).toHaveBeenLastCalledWith({ name: 'Mia', password: 'rose' }));
  });

  it('prefills the password from #pw=', async () => {
    window.location.hash = '#pw=rose%20garden';
    render(<App api={mockGuestApi(withEvent())} />);
    const pw = (await screen.findByTestId('enter-password')) as HTMLInputElement;
    expect(pw.value).toBe('rose garden');
  });

  it('shows "That password isn\'t right." on wrong_password', async () => {
    const enter = vi.fn(async () => {
      throw new ApiError(401, 'wrong_password', 'wrong password');
    });
    render(<App api={mockGuestApi({ ...withEvent(), enter })} />);
    await screen.findByTestId('enter-name');
    fill('enter-name', 'Mia');
    fill('enter-password', 'nope');
    fireEvent.click(screen.getByTestId('enter-submit'));
    expect((await screen.findByTestId('enter-error')).textContent).toBe("That password isn't right.");
  });

  it('shows the wait in minutes and blames the network on rate_limited', async () => {
    const enter = vi.fn(async () => {
      throw new ApiError(429, 'rate_limited', 'slow down', 420);
    });
    render(<App api={mockGuestApi({ ...withEvent(), enter })} />);
    await screen.findByTestId('enter-name');
    fill('enter-name', 'Mia');
    fill('enter-password', 'nope');
    fireEvent.click(screen.getByTestId('enter-submit'));
    expect((await screen.findByTestId('enter-error')).textContent).toBe(
      'Too many tries from this network — please wait 7 minutes.',
    );
  });

  it('shows the unknown-link message for a 404 event', async () => {
    const event = vi.fn(async () => {
      throw new ApiError(404, 'not_found', 'not found');
    });
    render(<App api={mockGuestApi({ event })} />);
    expect(await screen.findByText("This link doesn't match an event.")).toBeTruthy();
  });

  it('leads with the celebration, not the selfie', async () => {
    render(<App api={mockGuestApi(withEvent())} />);
    await screen.findByRole('heading', { name: 'Asha & Rohan' });
    expect(document.querySelector('.tagline')?.textContent).toBe(
      'See the photos from the celebration. Yours are picked out for you.',
    );
  });

  it('shows the closed message for a closed event', async () => {
    render(<App api={mockGuestApi(withEvent({ status: 'closed' }))} />);
    expect(await screen.findByText('This event is closed.')).toBeTruthy();
    expect(screen.queryByTestId('enter-submit')).toBeNull();
  });

  it('shows the closed date when the event has expired', async () => {
    render(<App api={mockGuestApi(withEvent({ ...signedIn, expires_at: EXPIRED_AT, expired: true }))} />);
    const text = closedText(EXPIRED_AT);
    expect(text.startsWith('This album closed on ')).toBe(true);
    expect(await screen.findByText(text)).toBeTruthy();
    expect(screen.getByText('Asha & Rohan')).toBeTruthy();
    expect(screen.queryByTestId('enter-submit')).toBeNull();
    expect(screen.queryByTestId('photo-tile')).toBeNull();
  });

  it('a closed event says closed even when its link has also expired', async () => {
    render(<App api={mockGuestApi(withEvent({ status: 'closed', expires_at: EXPIRED_AT, expired: true }))} />);
    expect(await screen.findByText('This event is closed.')).toBeTruthy();
  });

  it('an event_expired answer to entering shows the closed view', async () => {
    const event = vi
      .fn()
      .mockResolvedValueOnce(baseEvent)
      .mockResolvedValue({ ...baseEvent, expires_at: EXPIRED_AT, expired: true });
    const enter = vi.fn(async () => {
      throw new ApiError(410, 'event_expired', 'This album has closed.');
    });
    render(<App api={mockGuestApi({ event, enter })} />);
    await screen.findByTestId('enter-submit');
    fill('enter-name', 'Mia');
    fill('enter-password', 'rose');
    fireEvent.click(screen.getByTestId('enter-submit'));
    expect(await screen.findByText(closedText(EXPIRED_AT))).toBeTruthy();
    expect(event).toHaveBeenCalledTimes(2);
  });
});

describe('closed view recovers when the host reopens', () => {
  const expired = { ...baseEvent, ...signedIn, expires_at: EXPIRED_AT, expired: true };
  const reopened = { ...baseEvent, ...signedIn, expires_at: null, expired: false };

  it('returns to the gallery once the link is extended, one request per 30 s', async () => {
    useFakeClock();
    const event = vi.fn().mockResolvedValueOnce(expired).mockResolvedValueOnce(expired).mockResolvedValue(reopened);
    render(<App api={mockGuestApi({ event, photos: async () => page([1, 2]) })} />);
    await advance(0);
    expect(screen.getByText(closedText(EXPIRED_AT))).toBeTruthy();
    expect(event).toHaveBeenCalledTimes(1);

    await advance(CLOSED_POLL_MS - 1);
    expect(event).toHaveBeenCalledTimes(1);
    await advance(1);
    expect(event).toHaveBeenCalledTimes(2);
    // Still expired: the closed view stays.
    expect(screen.getByText(closedText(EXPIRED_AT))).toBeTruthy();

    await advance(CLOSED_POLL_MS);
    expect(event).toHaveBeenCalledTimes(3);
    expect(screen.queryByText(closedText(EXPIRED_AT))).toBeNull();
    expect(screen.getAllByTestId('photo-tile')).toHaveLength(2);

    // Open again: no more event reads.
    await advance(CLOSED_POLL_MS * 3);
    expect(event).toHaveBeenCalledTimes(3);
  });

  it('polls a closed event too, and shows the gallery when it opens', async () => {
    useFakeClock();
    const event = vi
      .fn()
      .mockResolvedValueOnce({ ...baseEvent, ...signedIn, status: 'closed' })
      .mockResolvedValue({ ...baseEvent, ...signedIn });
    render(<App api={mockGuestApi({ event, photos: async () => page([1]) })} />);
    await advance(0);
    expect(screen.getByText('This event is closed.')).toBeTruthy();
    await advance(CLOSED_POLL_MS);
    expect(screen.getAllByTestId('photo-tile')).toHaveLength(1);
  });

  it('goes to the sign-in form when the session did not survive', async () => {
    useFakeClock();
    const event = vi.fn().mockResolvedValueOnce(expired).mockResolvedValue({ ...reopened, session: null });
    render(<App api={mockGuestApi({ event })} />);
    await advance(0);
    await advance(CLOSED_POLL_MS);
    expect(screen.getByTestId('enter-name')).toBeTruthy();
  });

  it('keeps the closed view and keeps polling when a poll fails', async () => {
    useFakeClock();
    const event = vi
      .fn()
      .mockResolvedValueOnce(expired)
      .mockRejectedValueOnce(new Error('offline'))
      .mockResolvedValue(reopened);
    render(<App api={mockGuestApi({ event, photos: async () => page([1]) })} />);
    await advance(0);
    await advance(CLOSED_POLL_MS);
    expect(screen.getByText(closedText(EXPIRED_AT))).toBeTruthy();
    await advance(CLOSED_POLL_MS);
    expect(screen.getAllByTestId('photo-tile')).toHaveLength(1);
  });

  it('stops polling on unmount', async () => {
    useFakeClock();
    const event = vi.fn().mockResolvedValue(expired);
    const { unmount } = render(<App api={mockGuestApi({ event })} />);
    await advance(0);
    unmount();
    await advance(CLOSED_POLL_MS * 3);
    expect(event).toHaveBeenCalledTimes(1);
  });

  it('does not poll for other messages', async () => {
    useFakeClock();
    const event = vi.fn(async () => {
      throw new ApiError(404, 'not_found', 'Not found');
    });
    render(<App api={mockGuestApi({ event })} />);
    await advance(0);
    await advance(CLOSED_POLL_MS * 2);
    expect(event).toHaveBeenCalledTimes(1);
  });
});

it('asks a folder visitor for their name, also after their session ends', async () => {
  const enter = vi.fn(async () => ({ name: 'Mia', has_selfie: false, link_label: 'Family' }));
  const photos = vi.fn(async (): Promise<PhotoPage> => page([1]));
  render(<App api={mockGuestApi({
    folder: true, ...withEvent({ passwordless: true, allow_all_photos: false, gallery_only: true }), enter, photos,
  })} />);
  await screen.findByTestId('enter-name');
  expect(screen.queryByTestId('enter-password')).toBeNull();
  fireEvent.click(screen.getByTestId('enter-submit'));
  expect(enter).not.toHaveBeenCalled();
  fill('enter-name', 'Mia');
  photos.mockRejectedValueOnce(new ApiError(401, 'signed_out', 'The host signed you out.'));
  fireEvent.click(screen.getByTestId('enter-submit'));
  expect(await screen.findByTestId('signed-out')).toBeTruthy();
  fireEvent.click(screen.getByTestId('enter-submit'));
  expect(await screen.findByTestId('photo-tile')).toBeTruthy();
  expect(enter).toHaveBeenLastCalledWith({ name: 'Mia', password: '' });
  expect(screen.getByRole('heading', { name: 'Family' })).toBeTruthy();
});

it('shows a field the host started to require, for an open form and after a sign-out', async () => {
  let required = false;
  const event = vi.fn(async () => ({ ...baseEvent, entry_fields: { phone: required ? 'required' : 'hidden', email: 'hidden' } as const }));
  const enter = vi.fn(async (req: { phone?: string }) => {
    if (required && !req.phone) throw new ApiError(422, 'phone_required', '');
    return { name: 'Mia', has_selfie: true };
  });
  const photos = vi.fn(async (): Promise<PhotoPage> => { throw new ApiError(401, 'signed_out', ''); });
  render(<App api={mockGuestApi({ event, enter, photos })} />);
  await screen.findByTestId('enter-name');
  fill('enter-name', 'Mia');
  fill('enter-password', 'rose');
  required = true;
  fireEvent.click(screen.getByTestId('enter-submit'));
  fireEvent.input(await screen.findByTestId('enter-phone'), { target: { value: '98765 43210' } });
  expect((screen.getByTestId('enter-name') as HTMLInputElement).value).toBe('Mia');
  fireEvent.click(screen.getByTestId('enter-submit'));
  expect(await screen.findByTestId('signed-out')).toBeTruthy();
  expect(await screen.findByTestId('enter-phone')).toBeTruthy();
  expect((screen.getByTestId('enter-name') as HTMLInputElement).value).toBe('Mia');
});

it('opens a shared folder directly for a returning guest and offers selfie search from the phone dock', async () => {
  vi.stubGlobal('matchMedia', () => ({ matches: true, addEventListener() {}, removeEventListener() {} }));
  useFakeClock();
  const photos = vi.fn(async ({ scope }: { scope: string }) => page(scope === 'link' ? [1, 2] : [2]));
  const session = { name: 'Mia', has_selfie: false, link_label: 'Family' };
  render(<App api={mockGuestApi({
    folder: true, ...withEvent({ session, allow_all_photos: false, uploads_open: true }), photos,
    uploadSelfie: async () => ({ ticket: 't' }),
    selfieStatus: async () => ({ state: 'done', match_count: 1 }),
  })} />);
  await advance(0);
  const dock = screen.getByRole('navigation', { name: 'Gallery' });
  expect(Array.from(dock.querySelectorAll('[role=tab]'), t => t.textContent)).toEqual(['Highlights', 'My photos', 'Shared']);
  expect(screen.getByTestId('add-photos').textContent).toBe('Upload');
  expect(screen.getByTestId('tab-link').getAttribute('aria-selected')).toBe('true');
  fireEvent.click(screen.getByTestId('tab-highlights'));
  await advance(0);
  expect(photos).toHaveBeenLastCalledWith(expect.objectContaining({ scope: 'highlights' }));
  fireEvent.click(screen.getByTestId('tab-mine'));
  chooseFile();
  await advance(0);
  expect(screen.getByTestId('tab-mine').getAttribute('aria-selected')).toBe('true');
  expect(photos).toHaveBeenLastCalledWith(expect.objectContaining({ scope: 'mine' }));
  expect(screen.getAllByTestId('photo-tile')).toHaveLength(1);
  fireEvent.click(screen.getByTestId('tab-link'));
  await advance(0);
  expect(screen.getAllByTestId('photo-tile')).toHaveLength(2);
});

describe('selfie', () => {
  it('goes landing -> selfie -> queue position -> gallery', async () => {
    const statuses: SelfieStatus[] = [
      { state: 'queued', position: 2 },
      { state: 'processing' },
      { state: 'done', match_count: 3 },
    ];
    const selfieStatus = vi.fn(async () => statuses.shift() ?? { state: 'done' as const, match_count: 3 });
    const uploadSelfie = vi.fn(async () => ({ ticket: 't1' }));
    const photos = vi.fn(async () => page([1, 2, 3]));
    const enter = vi.fn(async () => ({ name: 'Mia', has_selfie: false }));
    useFakeClock();
    render(<App api={mockGuestApi({ ...withEvent(), enter, uploadSelfie, selfieStatus, photos })} />);
    await advance(0);

    fill('enter-name', 'Mia');
    fill('enter-password', 'rose');
    fireEvent.click(screen.getByTestId('enter-submit'));
    await advance(0);

    expect(screen.getByRole('heading', { name: 'Choose a photo of yourself' })).toBeTruthy();
    chooseFile();
    await advance(0);
    expect(screen.getByTestId('selfie-status').textContent).toBe("You're #2 in line");
    expect(uploadSelfie).toHaveBeenCalledTimes(1);
    await advance(1000);
    expect(screen.getByTestId('selfie-status').textContent).toBe('Finding your photos…');
    await advance(1000);
    const tiles = screen.getAllByTestId('photo-tile');
    expect(tiles).toHaveLength(3);
    expect(tiles[0].getAttribute('data-photo-id')).toBe('1');
    expect(photos).toHaveBeenCalledWith(expect.objectContaining({ scope: 'mine', offset: 0, adjust: 0 }));
  });

  it('shows the no-face message and stays on the selfie screen', async () => {
    const selfieStatus = vi.fn(async (): Promise<SelfieStatus> => ({ state: 'failed', reason: 'no_face' }));
    render(
      <App
        api={mockGuestApi({
          ...withEvent({ session: { name: 'Mia', has_selfie: false } }),
          uploadSelfie: async () => ({ ticket: 't' }),
          selfieStatus,
        })}
      />,
    );
    await screen.findByRole('heading', { name: 'Choose a photo of yourself' });
    chooseFile();
    expect(await screen.findByText("We couldn't find a face. Try again in good light.")).toBeTruthy();
    expect(screen.getByRole('heading', { name: 'Choose a photo of yourself' })).toBeTruthy();
    expect(screen.getByTestId('selfie-file')).toBeTruthy();
  });

  it('without a camera, leads with choosing a photo and shows no empty frame', async () => {
    const { container } = render(
      <App api={mockGuestApi(withEvent({ session: { name: 'Mia', has_selfie: false } }))} />,
    );
    await screen.findByRole('heading', { name: 'Choose a photo of yourself' });
    expect(screen.getByText(/Choose a clear photo with just your face\./)).toBeTruthy();
    expect(screen.getByText(/never stored/)).toBeTruthy();
    const label = screen.getByTestId('selfie-file').closest('label')!;
    expect(label.textContent).toBe('Choose photo');
    expect(container.querySelector('.frame')).toBeNull();
    expect(container.querySelector('video')).toBeNull();
    expect(screen.queryByTestId('selfie-capture')).toBeNull();
  });

  it('with a live camera, offers both taking a selfie and uploading', async () => {
    const stream = { getTracks: () => [{ stop: vi.fn() }] } as unknown as MediaStream;
    vi.stubGlobal('navigator', { ...navigator, mediaDevices: { getUserMedia: vi.fn(async () => stream) } });
    vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue(undefined);
    render(<App api={mockGuestApi(withEvent({ session: { name: 'Mia', has_selfie: false } }))} />);
    expect(await screen.findByTestId('selfie-capture')).toBeTruthy();
    expect(screen.getByRole('heading', { name: 'Take a selfie to find your photos' })).toBeTruthy();
    expect(screen.getByTestId('selfie-file').closest('label')!.textContent).toBe('Upload a photo instead');
  });

  it('resumes straight into the gallery when session.has_selfie', async () => {
    const enter = vi.fn();
    render(<App api={mockGuestApi({ ...withEvent(signedIn), enter, photos: async () => page([7, 8]) })} />);
    expect(await screen.findAllByTestId('photo-tile')).toHaveLength(2);
    expect(enter).not.toHaveBeenCalled();
  });

  it('asks for a selfie again when session exists but has_selfie is false', async () => {
    render(<App api={mockGuestApi(withEvent({ session: { name: 'Mia', has_selfie: false } }))} />);
    expect(await screen.findByRole('heading', { name: 'Choose a photo of yourself' })).toBeTruthy();
    expect(screen.queryByTestId('enter-name')).toBeNull();
  });
});

describe('gallery', () => {
  it('shows a "Your photos" heading instead of a one-choice switch when allow_all_photos is false', async () => {
    render(<App api={mockGuestApi({ ...withEvent({ ...signedIn, allow_all_photos: false }), photos: async () => page([1]) })} />);
    await screen.findAllByTestId('photo-tile');
    expect(screen.getByRole('heading', { name: 'Your photos' })).toBeTruthy();
    expect(screen.getByTestId('mine-heading')).toBeTruthy();
    expect(screen.queryByRole('tablist')).toBeNull();
    expect(screen.queryByTestId('tab-mine')).toBeNull();
    expect(screen.queryByTestId('tab-all')).toBeNull();
  });

  it('shows the switch, not the heading, when both views exist', async () => {
    render(<App api={mockGuestApi({ ...withEvent(signedIn), photos: async () => page([1]) })} />);
    await screen.findAllByTestId('photo-tile');
    expect(screen.getByRole('tablist')).toBeTruthy();
    expect(screen.getByTestId('tab-mine').getAttribute('aria-selected')).toBe('true');
    expect(screen.queryByTestId('mine-heading')).toBeNull();
  });

  it('switches to All photos', async () => {
    const photos = vi.fn(async (q: { scope: string }) => (q.scope === 'all' ? page([1, 2, 3, 4]) : page([1])));
    render(<App api={mockGuestApi({ ...withEvent(signedIn), photos })} />);
    await screen.findAllByTestId('photo-tile');
    fireEvent.click(screen.getByTestId('tab-all'));
    await waitFor(() => expect(screen.getAllByTestId('photo-tile')).toHaveLength(4));
    expect(screen.queryByTestId('show-more')).toBeNull();
  });

  it('hides Select and download controls when download_mode is none', async () => {
    render(
      <App api={mockGuestApi({ ...withEvent({ ...signedIn, download_mode: 'none' }), photos: async () => page([1, 2]) })} />,
    );
    const tiles = await screen.findAllByTestId('photo-tile');
    expect(screen.queryByTestId('select-toggle')).toBeNull();
    expect(screen.queryByTestId('select-all')).toBeNull();
    expect(screen.queryByTestId('download-selected')).toBeNull();
    fireEvent.click(tiles[0]);
    expect(await screen.findByTestId('viewer')).toBeTruthy();
    expect(screen.queryByTestId('viewer-download')).toBeNull();
  });

  it('opens the viewer and moves between photos', async () => {
    const api = mockGuestApi({ ...withEvent(signedIn), photos: async () => page([4, 5, 6]) });
    render(<App api={api} />);
    const tiles = await screen.findAllByTestId('photo-tile');
    fireEvent.click(tiles[1]);
    const viewer = await screen.findByTestId('viewer');
    const current = () => viewer.querySelector(`img[src="${api.previewUrl(5)}"]`);
    expect(current()).not.toBeNull();
    expect(screen.getByTestId('viewer-download').getAttribute('href')).toBe(api.downloadUrl(5));
    fireEvent.click(screen.getByTestId('viewer-next'));
    await waitFor(() => expect(screen.getByTestId('viewer-download').getAttribute('href')).toBe(api.downloadUrl(6)));
    fireEvent.keyDown(window, { key: 'ArrowLeft' });
    await waitFor(() => expect(screen.getByTestId('viewer-download').getAttribute('href')).toBe(api.downloadUrl(5)));
    fireEvent.keyDown(window, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByTestId('viewer')).toBeNull());
  });

  it('keeps focus inside the viewer, starting on Close, and returns it to the photo', async () => {
    render(<App api={mockGuestApi({ ...withEvent(signedIn), photos: async () => page([4, 5, 6]) })} />);
    const tiles = await screen.findAllByTestId('photo-tile');
    tiles[0].focus();
    fireEvent.click(tiles[0]);
    const viewer = await screen.findByTestId('viewer');
    const close = screen.getByTestId('viewer-close');
    expect(document.activeElement).toBe(close);
    // The page behind is inert while the viewer is open.
    expect(screen.getByTestId('photo-count').closest('[inert]')).not.toBeNull();
    expect(viewer.closest('[inert]')).toBeNull();

    // Shift+Tab from the first control wraps to the last (Next; Previous is disabled at the start).
    fireEvent.keyDown(close, { key: 'Tab', shiftKey: true });
    expect(document.activeElement).toBe(screen.getByTestId('viewer-next'));
    // Tab from the last wraps to the first.
    fireEvent.keyDown(document.activeElement!, { key: 'Tab' });
    expect(document.activeElement).toBe(close);

    fireEvent.keyDown(window, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByTestId('viewer')).toBeNull());
    expect(document.activeElement).toBe(screen.getAllByTestId('photo-tile')[0]);
    expect(document.querySelector('[inert]')).toBeNull();
  });

  it('Show more re-fetches with adjust+1 and disables at +2', async () => {
    const photos = vi.fn(async () => page([1, 2]));
    render(<App api={mockGuestApi({ ...withEvent(signedIn), photos })} />);
    await screen.findAllByTestId('photo-tile');
    expect(photos).toHaveBeenLastCalledWith(expect.objectContaining({ scope: 'mine', adjust: 0, offset: 0 }));

    fireEvent.click(screen.getByTestId('show-more'));
    await waitFor(() => expect(photos).toHaveBeenLastCalledWith(expect.objectContaining({ adjust: 1, offset: 0 })));
    fireEvent.click(screen.getByTestId('show-more'));
    await waitFor(() => expect(photos).toHaveBeenLastCalledWith(expect.objectContaining({ adjust: 2, offset: 0 })));
    await waitFor(() => expect((screen.getByTestId('show-more') as HTMLButtonElement).disabled).toBe(true));
    expect((screen.getByTestId('show-fewer') as HTMLButtonElement).disabled).toBe(false);
    expect(localStorage.getItem('pf-adjust:asha-rohan')).toBe('2');
  });

  it('starts from the stored adjust', async () => {
    localStorage.setItem('pf-adjust:asha-rohan', '-2');
    const photos = vi.fn(async () => page([1]));
    render(<App api={mockGuestApi({ ...withEvent(signedIn), photos })} />);
    await screen.findAllByTestId('photo-tile');
    expect(photos).toHaveBeenLastCalledWith(expect.objectContaining({ adjust: -2 }));
    expect((screen.getByTestId('show-fewer') as HTMLButtonElement).disabled).toBe(true);
  });

  it('shows the empty state when no photos match', async () => {
    render(<App api={mockGuestApi({ ...withEvent(signedIn), photos: async () => page([]) })} />);
    expect(
      await screen.findByText(
        'No photos of you yet. Try "Show more", or check back later if photos are still being added.',
      ),
    ).toBeTruthy();
  });

  it('Select all uses photoIds and Download selected posts ids', async () => {
    const photoIds = vi.fn(async () => ({ ids: [1, 2, 3, 4, 5, 6] }));
    const api = mockGuestApi({ ...withEvent(signedIn), photos: async () => page([1, 2]), photoIds });
    let submitted: HTMLFormElement | null = null;
    vi.spyOn(HTMLFormElement.prototype, 'submit').mockImplementation(function (this: HTMLFormElement) {
      submitted = this;
    });
    render(<App api={api} />);
    await screen.findAllByTestId('photo-tile');
    fireEvent.click(screen.getByTestId('select-toggle'));
    fireEvent.click(screen.getByTestId('select-all'));
    await waitFor(() => expect(screen.getByTestId('selected-count').textContent).toContain('6'));
    expect(photoIds).toHaveBeenCalledWith('mine', 0);
    expect(screen.getByTestId('download-selected').textContent).toBe('Download selected (6)');
    fireEvent.click(screen.getByTestId('download-selected'));

    expect(submitted).not.toBeNull();
    const form = submitted! as HTMLFormElement;
    expect(form.getAttribute('action')).toBe(api.zipUrl());
    expect(form.method.toLowerCase()).toBe('post');
    expect((form.querySelector('input[name=ids]') as HTMLInputElement).value).toBe('1,2,3,4,5,6');
  });

  it('toggles tiles in select mode instead of opening the viewer', async () => {
    render(<App api={mockGuestApi({ ...withEvent(signedIn), photos: async () => page([1, 2, 3]) })} />);
    const tiles = await screen.findAllByTestId('photo-tile');
    fireEvent.click(screen.getByTestId('select-toggle'));
    fireEvent.click(tiles[0]);
    fireEvent.click(tiles[2]);
    await waitFor(() => expect(screen.getByTestId('download-selected').textContent).toBe('Download selected (2)'));
    expect(screen.queryByTestId('viewer')).toBeNull();
  });

  it('an event_expired error from a list call shows the closed view', async () => {
    const event = vi
      .fn()
      .mockResolvedValueOnce({ ...baseEvent, ...signedIn })
      .mockResolvedValue({ ...baseEvent, expires_at: EXPIRED_AT, expired: true });
    const photos = vi.fn(async (): Promise<PhotoPage> => {
      throw new ApiError(410, 'event_expired', 'This album has closed.');
    });
    render(<App api={mockGuestApi({ event, photos })} />);
    expect(await screen.findByText(closedText(EXPIRED_AT))).toBeTruthy();
    expect(event).toHaveBeenCalledTimes(2);
    expect(screen.queryByTestId('photo-tile')).toBeNull();
    expect(screen.queryByTestId('enter-submit')).toBeNull();
  });

  it('hides download controls when downloads have closed', async () => {
    render(
      <App
        api={mockGuestApi({ ...withEvent({ ...signedIn, downloads_closed: true }), photos: async () => page([1, 2]) })}
      />,
    );
    const tiles = await screen.findAllByTestId('photo-tile');
    expect(screen.queryByTestId('select-toggle')).toBeNull();
    expect(screen.queryByTestId('select-all')).toBeNull();
    expect(screen.queryByTestId('download-selected')).toBeNull();
    expect(screen.getByTestId('downloads-closed').textContent).toBe('Downloads for this album have closed.');
    fireEvent.click(tiles[0]);
    expect(await screen.findByTestId('viewer')).toBeTruthy();
    expect(screen.queryByTestId('viewer-download')).toBeNull();
  });

  it('returns to landing on a 401 from photos', async () => {
    const photos = vi.fn(async () => {
      throw new ApiError(401, 'unauthorized', 'unauthorized');
    });
    render(<App api={mockGuestApi({ ...withEvent(signedIn), photos })} />);
    expect(await screen.findByTestId('enter-name')).toBeTruthy();
    expect(screen.queryByTestId('photo-tile')).toBeNull();
    // An unknown session gets the plain prompt, instead of the form as if nothing happened.
    expect(screen.getByTestId('signed-out').textContent).toBe('Please sign in again.');
  });

  it('says the host signed the guest out', async () => {
    const photos = vi.fn(async () => {
      throw new ApiError(401, 'signed_out', 'signed out');
    });
    render(<App api={mockGuestApi({ ...withEvent(signedIn), photos })} />);
    expect(await screen.findByTestId('enter-name')).toBeTruthy();
    expect(screen.getByTestId('signed-out').textContent).toBe(
      'The host signed you out. Contact the host if you need access again.',
    );
  });

  it('refreshes an expired selfie session even with an unchanged photo revision', async () => {
    let expired = false;
    const api = mockGuestApi({
      event: async () => ({ ...baseEvent, session: { name: 'Mia', has_selfie: !expired } }),
      heartbeat: async (_page, expectSelfie) => expired && expectSelfie ? 'selfie_expired' : 7,
      photos: async () => page([1]),
    });
    useFakeClock();
    render(<App api={api} />);
    await advance(0);
    expect(screen.getByTestId('photo-tile')).toBeTruthy();
    expired = true;
    await advance(HEARTBEAT_MS);
    expect(screen.queryByTestId('photo-tile')).toBeNull();
    expect(screen.getByTestId('selfie-file')).toBeTruthy();
  });

  it('says the event password changed, on the next heartbeat', async () => {
    let refuse = false;
    const heartbeat = vi.fn(async () => {
      if (refuse) throw new ApiError(401, 'password_changed', 'changed');
      return null;
    });
    useFakeClock();
    render(<App api={mockGuestApi({ event: async () => refuse ? baseEvent : { ...baseEvent, ...signedIn }, heartbeat, photos: async () => page([1]) })} />);
    await advance(0);
    expect(screen.getAllByTestId('photo-tile')).toHaveLength(1);
    refuse = true;
    await advance(HEARTBEAT_MS);
    expect(screen.getByTestId('enter-name')).toBeTruthy();
    expect(screen.getByTestId('signed-out').textContent).toBe(
      'The event password changed. Ask the host for the new password.',
    );
  });

  it('shows the sign-out reason even when the event is now locked', async () => {
    const photos = vi.fn(async () => {
      throw new ApiError(401, 'signed_out', 'signed out');
    });
    render(<App api={mockGuestApi({ ...withEvent({ ...signedIn, status: 'locked' }), photos })} />);
    expect((await screen.findByTestId('signed-out')).textContent).toBe(
      'The host signed you out. Contact the host if you need access again.',
    );
    expect(screen.getByText("This event isn't accepting new guests.")).toBeTruthy();
  });

  it('loads the next page when the sentinel intersects', async () => {
    const photos = vi.fn(async (q: { offset: number }) =>
      q.offset === 0 ? page(range(1, 60), 150, 60) : page(range(61, 60), 150, 120),
    );
    render(<App api={mockGuestApi({ ...withEvent(signedIn), photos })} />);
    expect(await screen.findAllByTestId('photo-tile')).toHaveLength(60);
    await waitFor(() => expect(observers.length).toBeGreaterThan(0));
    observers[observers.length - 1].fire();
    await waitFor(() => expect(photos).toHaveBeenCalledWith(expect.objectContaining({ offset: 60, limit: 60 })));
    await waitFor(() => expect(screen.getAllByTestId('photo-tile')).toHaveLength(120));
  });
});

describe('fix round 1: no dead ends', () => {
  const RETAKE = 'Something interrupted the search. Please take your selfie again.';

  async function enterWith(enter: GuestApi['enter'], name: string, phone = '') {
    const event = withEvent({ entry_fields: { phone: 'optional', email: 'optional' } });
    render(<App api={mockGuestApi({ ...event, enter })} />);
    await screen.findByTestId('enter-name');
    fill('enter-name', name);
    if (phone) fill('enter-phone', phone);
    fill('enter-password', 'rose');
    fireEvent.click(screen.getByTestId('enter-submit'));
  }

  it('limits name to 80, phone and email to 120 characters', async () => {
    render(<App api={mockGuestApi(withEvent({ entry_fields: { phone: 'optional', email: 'optional' } }))} />);
    expect((await screen.findByTestId('enter-name')).getAttribute('maxlength')).toBe('80');
    for (const id of ['enter-phone', 'enter-email']) expect(screen.getByTestId(id).getAttribute('maxlength')).toBe('120');
  });

  it('blocks a too-long name or phone before calling enter', async () => {
    const enter = vi.fn(async () => ({ name: 'x', has_selfie: false }));
    await enterWith(enter, 'n'.repeat(81), '1'.repeat(121));
    expect(enter).not.toHaveBeenCalled();
    expect(screen.getByText('That name is too long.')).toBeTruthy();
    expect(screen.getByText('Please enter a valid phone number.')).toBeTruthy();
    expect(screen.getByTestId('enter-name').getAttribute('aria-invalid')).toBe('true');
  });

  it('shows the server message for invalid', async () => {
    const enter = vi.fn(async () => {
      throw new ApiError(422, 'invalid', 'That name is too long.');
    });
    await enterWith(enter, 'Mia');
    expect((await screen.findByTestId('enter-error')).textContent).toBe('That name is too long.');
  });

  it('shows a specific fallback for invalid without a message', async () => {
    const enter = vi.fn(async () => {
      throw new ApiError(422, 'invalid', '');
    });
    await enterWith(enter, 'Mia');
    expect((await screen.findByTestId('enter-error')).textContent).toBe(
      'Please check your details, then try again.',
    );
  });

  it('falls back to Your photos when All photos is turned off mid-session', async () => {
    const photos = vi.fn(async (q: { scope: string }) => {
      if (q.scope === 'all') throw new ApiError(403, 'all_photos_disabled', 'off');
      return page([1, 2]);
    });
    render(<App api={mockGuestApi({ ...withEvent(signedIn), photos })} />);
    await screen.findAllByTestId('photo-tile');
    fireEvent.click(screen.getByTestId('tab-all'));
    await waitFor(() => expect(screen.queryByTestId('tab-all')).toBeNull());
    // Spoken (role=status) and shown; the switch gives way to the heading.
    expect(screen.getByRole('status').textContent).toBe('All photos is no longer available. Showing your photos.');
    expect(screen.getByRole('heading', { name: 'Your photos' })).toBeTruthy();
    expect(screen.queryByTestId('tab-mine')).toBeNull();
    await waitFor(() => expect(screen.getAllByTestId('photo-tile')).toHaveLength(2));
    expect(photos).toHaveBeenLastCalledWith(expect.objectContaining({ scope: 'mine' }));
    expect(screen.queryByText('Try again')).toBeNull();
  });

  it('falls back to Your photos when Select all hits all_photos_disabled', async () => {
    const photoIds = vi.fn(async () => {
      throw new ApiError(403, 'all_photos_disabled', 'off');
    });
    const photos = vi.fn(async () => page([1, 2]));
    render(<App api={mockGuestApi({ ...withEvent(signedIn), photos, photoIds })} />);
    await screen.findAllByTestId('photo-tile');
    fireEvent.click(screen.getByTestId('tab-all'));
    await waitFor(() => expect(photos).toHaveBeenLastCalledWith(expect.objectContaining({ scope: 'all' })));
    fireEvent.click(screen.getByTestId('select-toggle'));
    fireEvent.click(screen.getByTestId('select-all'));
    await waitFor(() => expect(screen.queryByTestId('tab-all')).toBeNull());
    expect(screen.getByText('All photos is no longer available. Showing your photos.')).toBeTruthy();
  });

  it('downloads a single photo by plain navigation, not fetch', async () => {
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);
    const api = mockGuestApi({ ...withEvent(signedIn), photos: async () => page([1, 2]) });
    render(<App api={api} />);
    const tiles = await screen.findAllByTestId('photo-tile');
    fireEvent.click(tiles[1]);
    const dl = await screen.findByTestId('viewer-download');
    expect(dl.tagName).toBe('A');
    expect(dl.getAttribute('href')).toBe(api.downloadUrl(2));
    expect(dl.hasAttribute('download')).toBe(true);
    // fireEvent returns false when a handler called preventDefault().
    expect(fireEvent.click(dl)).toBe(true);
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it('asks for a retake when the ticket is unknown (404)', async () => {
    const selfieStatus = vi.fn(async (): Promise<SelfieStatus> => {
      throw new ApiError(404, 'not_found', 'not found');
    });
    render(
      <App
        api={mockGuestApi({
          ...withEvent({ session: { name: 'Mia', has_selfie: false } }),
          uploadSelfie: async () => ({ ticket: 't' }),
          selfieStatus,
        })}
      />,
    );
    await screen.findByRole('heading', { name: 'Choose a photo of yourself' });
    chooseFile();
    expect(await screen.findByText(RETAKE)).toBeTruthy();
    expect(screen.queryByText("This link doesn't match an event.")).toBeNull();
    expect(screen.queryByTestId('selfie-status')).toBeNull();
    expect((screen.getByTestId('selfie-file') as HTMLInputElement).disabled).toBe(false);
  });

  it('rides out a server restart mid-queue, then asks for a retake', async () => {
    const steps: (SelfieStatus | ApiError)[] = [
      { state: 'queued', position: 1 },
      new ApiError(0, 'network', ''),
      new ApiError(502, 'http_502', ''),
      new ApiError(404, 'not_found', 'not found'),
    ];
    const selfieStatus = vi.fn(async (): Promise<SelfieStatus> => {
      const next = steps.shift()!;
      if (next instanceof ApiError) throw next;
      return next;
    });
    useFakeClock();
    render(
      <App
        api={mockGuestApi({
          ...withEvent({ session: { name: 'Mia', has_selfie: false } }),
          uploadSelfie: async () => ({ ticket: 't' }),
          selfieStatus,
        })}
      />,
    );
    await advance(0);
    chooseFile();
    await advance(0);
    expect(screen.getByTestId('selfie-status').textContent).toBe("You're #1 in line");
    await advance(1000); // network error: keep waiting
    await advance(1000); // tunnel 502 while the server restarts: keep waiting
    expect(screen.getByTestId('selfie-status')).toBeTruthy();
    await advance(2000); // server is back but forgot the ticket (second miss waits 2 s)
    expect(screen.getByText(RETAKE)).toBeTruthy();
    expect(screen.queryByTestId('selfie-status')).toBeNull();
    expect(selfieStatus).toHaveBeenCalledTimes(4);
  });

  it('gives up with a connection message after about a minute of failed polls', async () => {
    const selfieStatus = vi.fn(async (): Promise<SelfieStatus> => {
      throw new ApiError(0, 'network', '');
    });
    useFakeClock();
    render(
      <App
        api={mockGuestApi({
          ...withEvent({ session: { name: 'Mia', has_selfie: false } }),
          uploadSelfie: async () => ({ ticket: 't' }),
          selfieStatus,
        })}
      />,
    );
    await advance(0);
    chooseFile();
    await advance(64_000);
    expect(screen.getByText("We can't reach the gallery. Check your connection and try again.")).toBeTruthy();
    expect(screen.queryByTestId('selfie-status')).toBeNull();
  });

  it('Try again after a failed Show more restarts the list instead of appending', async () => {
    let failNext = false;
    const photos = vi.fn(async (q: { offset: number; adjust: number }) => {
      if (failNext) {
        failNext = false;
        throw new ApiError(500, 'internal', 'boom');
      }
      return q.adjust === 0 ? page(range(1, 60), 100, 60) : page(range(200, 5));
    });
    render(<App api={mockGuestApi({ ...withEvent(signedIn), photos })} />);
    expect(await screen.findAllByTestId('photo-tile')).toHaveLength(60);
    failNext = true;
    fireEvent.click(screen.getByTestId('show-more'));
    const retry = await screen.findByText('Try again');
    fireEvent.click(retry);
    await waitFor(() => expect(screen.getAllByTestId('photo-tile')).toHaveLength(5));
    expect(photos).toHaveBeenLastCalledWith(expect.objectContaining({ adjust: 1, offset: 0 }));
  });
});

describe('busy tunnel (429 from Cloudflare)', () => {
  it('keeps polling through 429s, backing off, and finishes the search', async () => {
    const steps: (SelfieStatus | ApiError)[] = [
      { state: 'queued', position: 3 },
      new ApiError(429, 'http_429', ''),
      new ApiError(429, 'http_429', ''),
      new ApiError(429, 'http_429', ''),
      { state: 'done', match_count: 2 },
    ];
    const selfieStatus = vi.fn(async (): Promise<SelfieStatus> => {
      const next = steps.shift()!;
      if (next instanceof ApiError) throw next;
      return next;
    });
    const photos = vi.fn(async () => page([1, 2]));
    useFakeClock();
    render(
      <App
        api={mockGuestApi({
          ...withEvent({ session: { name: 'Mia', has_selfie: false } }),
          uploadSelfie: async () => ({ ticket: 't' }),
          selfieStatus,
          photos,
        })}
      />,
    );
    await advance(0);
    chooseFile();
    await advance(0);
    expect(screen.getByTestId('selfie-status').textContent).toBe("You're #3 in line");
    await advance(1000); // 429: wait 1 s
    expect(selfieStatus).toHaveBeenCalledTimes(2);
    await advance(1000); // 429: wait 2 s
    expect(selfieStatus).toHaveBeenCalledTimes(3);
    await advance(1000);
    expect(selfieStatus).toHaveBeenCalledTimes(3); // still backing off
    await advance(1000); // 429: wait 4 s
    expect(screen.getByTestId('selfie-status')).toBeTruthy();
    await advance(4000);
    expect(selfieStatus).toHaveBeenCalledTimes(5);
    vi.useRealTimers();
    expect(await screen.findAllByTestId('photo-tile')).toHaveLength(2);
  });

  it('honours Retry-After while polling', async () => {
    const steps: (SelfieStatus | ApiError)[] = [new ApiError(429, 'http_429', '', 5), { state: 'done', match_count: 0 }];
    const selfieStatus = vi.fn(async (): Promise<SelfieStatus> => {
      const next = steps.shift()!;
      if (next instanceof ApiError) throw next;
      return next;
    });
    useFakeClock();
    render(
      <App
        api={mockGuestApi({
          ...withEvent({ session: { name: 'Mia', has_selfie: false } }),
          uploadSelfie: async () => ({ ticket: 't' }),
          selfieStatus,
        })}
      />,
    );
    await advance(0);
    chooseFile();
    await advance(0);
    await advance(4900);
    expect(selfieStatus).toHaveBeenCalledTimes(1);
    await advance(200);
    expect(selfieStatus).toHaveBeenCalledTimes(2);
  });

  it('shows a busy message, not a generic error, when entering hits the tunnel limit', async () => {
    const enter = vi.fn(async () => {
      throw new ApiError(429, 'http_429', '');
    });
    render(<App api={mockGuestApi({ ...withEvent(), enter })} />);
    await screen.findByTestId('enter-name');
    fill('enter-name', 'Mia');
    fill('enter-password', 'rose');
    fireEvent.click(screen.getByTestId('enter-submit'));
    expect((await screen.findByTestId('enter-error')).textContent).toBe(
      'Lots of guests are here right now. Please try again in a moment.',
    );
  });
});

describe('photos withdrawn by the owner', () => {
  /** A signed-in guest whose "Your photos" holds ids 1-5; the owner changes what is shared after the first beat. */
  function setup(
    opts: { ids?: number[]; revs?: 'change' | 'same'; photos?: GuestApi['photos']; photoIds?: GuestApi['photoIds'] } = {},
  ) {
    const photos = vi.fn(opts.photos ?? (async () => page([1, 2, 3, 4, 5], 5, null)));
    const photoIds = vi.fn(opts.photoIds ?? (async () => ({ ids: opts.ids ?? [1, 2, 4, 5] })));
    let beats = 0;
    const heartbeat = vi.fn(async () => {
      beats += 1;
      return opts.revs === 'same' || beats === 1 ? 1 : 2;
    });
    useFakeClock();
    const view = render(<App api={mockGuestApi({ ...withEvent(signedIn), photos, photoIds, heartbeat })} />);
    return { photos, photoIds, heartbeat, view };
  }

  async function ownerChangesSharing() {
    await advance(HEARTBEAT_MS);
    await advance(0);
  }

  const tile = (id: number) => document.querySelector(`[data-photo-id="${id}"]`) as HTMLElement | null;
  const viewerCount = () => document.querySelector('.viewer-count')?.textContent?.replace(/\s+/g, ' ').trim();

  it('updates Highlights on a sharing revision and closes its selection when disabled', async () => {
    useFakeClock();
    let rev = 1;
    let uploads = false;
    const api = mockGuestApi({
      event: async () => ({ ...baseEvent, ...signedIn, highlights: rev === 2 }),
      photos: async () => page([1]),
      photoIds: async () => ({ ids: [1] }),
      heartbeat: async (_page, _selfie, onUploads) => {
        onUploads?.(uploads);
        return rev;
      },
    });
    render(<App api={api} />);
    await advance(0);
    expect(screen.queryByTestId('tab-highlights')).toBeNull();
    rev++;
    await ownerChangesSharing();
    fireEvent.click(screen.getByTestId('tab-highlights'));
    await advance(0);
    uploads = true;
    await ownerChangesSharing();
    expect(screen.getByTestId('add-photos')).toBeTruthy();
    expect(screen.getByTestId('tab-highlights').getAttribute('aria-selected')).toBe('true');
    fireEvent.click(screen.getByTestId('select-toggle'));
    expect(screen.getByTestId('select-all')).toBeTruthy();
    rev++;
    await ownerChangesSharing();
    expect(screen.queryByTestId('tab-highlights')).toBeNull();
    expect(screen.queryByTestId('select-all')).toBeNull();
    expect(screen.getByTestId('tab-all').getAttribute('aria-selected')).toBe('true');
  });

  it('removes a photo the owner stopped sharing, without a reload', async () => {
    const { photos, photoIds } = setup();
    await advance(0);
    expect(screen.getAllByTestId('photo-tile')).toHaveLength(5);

    await ownerChangesSharing();
    expect(photoIds).toHaveBeenCalledWith('mine', 0);
    expect(screen.getAllByTestId('photo-tile')).toHaveLength(4);
    expect(tile(3)).toBeNull();
    expect(screen.getByTestId('photo-count').textContent).toBe('4 photos');
    expect(photos).toHaveBeenCalledTimes(1);
  });

  it('follows or closes the viewer', async () => {
    const first = setup();
    await advance(0);
    fireEvent.click(tile(4)!);
    await advance(0);
    expect(viewerCount()).toBe('4 of 5');
    await ownerChangesSharing();
    expect(screen.getByTestId('viewer')).toBeTruthy();
    expect(viewerCount()).toBe('3 of 4');
    first.view.unmount();
    vi.useRealTimers();

    setup();
    await advance(0);
    fireEvent.click(tile(3)!);
    await advance(0);
    expect(screen.getByTestId('viewer')).toBeTruthy();
    await ownerChangesSharing();
    expect(screen.queryByTestId('viewer')).toBeNull();
    expect(screen.getAllByTestId('photo-tile')).toHaveLength(4);
  });

  it('starts over when photos come back', async () => {
    const { photos } = setup({ ids: [1, 9, 2, 3, 4, 5] });
    await advance(0);
    expect(photos).toHaveBeenCalledTimes(1);
    await ownerChangesSharing();
    expect(photos).toHaveBeenCalledTimes(2);
    expect(photos).toHaveBeenLastCalledWith(expect.objectContaining({ scope: 'mine', offset: 0 }));
  });

  it('retries a failed refresh on a later heartbeat with the same revision', async () => {
    let calls = 0;
    const { photoIds } = setup({
      photoIds: async () => {
        calls += 1;
        if (calls === 1) throw new Error('network down');
        return { ids: [1, 2, 4, 5] };
      },
    });
    await advance(0);
    await ownerChangesSharing();
    expect(photoIds).toHaveBeenCalledTimes(1);
    expect(tile(3)).not.toBeNull();

    // The next beat repeats revision 2: the refresh runs again and this time lands.
    await ownerChangesSharing();
    expect(photoIds).toHaveBeenCalledTimes(2);
    expect(tile(3)).toBeNull();
    expect(screen.getAllByTestId('photo-tile')).toHaveLength(4);

    // Once applied, the same revision does not refresh again.
    await ownerChangesSharing();
    expect(photoIds).toHaveBeenCalledTimes(2);
  });

  it('drops withdrawn photos even when the restart after a re-share fails', async () => {
    let calls = 0;
    const { photos } = setup({
      ids: [1, 9, 2, 4, 5],
      photos: async () => {
        calls += 1;
        if (calls === 2) throw new Error('network down');
        return calls === 1 ? page([1, 2, 3, 4, 5]) : page([1, 9, 2, 4, 5]);
      },
    });
    await advance(0);
    await ownerChangesSharing();
    expect(photos).toHaveBeenCalledTimes(2);
    expect(tile(3)).toBeNull();
    expect(screen.getAllByTestId('photo-tile').map((t) => Number(t.getAttribute('data-photo-id')))).toEqual([1, 2, 4, 5]);

    // The next beat tries again and brings in the re-shared photo.
    await ownerChangesSharing();
    expect(photos).toHaveBeenCalledTimes(3);
    expect(screen.getAllByTestId('photo-tile').map((t) => Number(t.getAttribute('data-photo-id')))).toEqual([1, 9, 2, 4, 5]);
  });

  it('a Select all answered before a refresh does not select a withdrawn photo', async () => {
    let answer!: (r: { ids: number[] }) => void;
    let calls = 0;
    setup({
      photoIds: () => {
        calls += 1;
        // The first call is Select all, whose answer (made before the change) arrives late.
        if (calls === 1) return new Promise((r) => (answer = r));
        return Promise.resolve({ ids: [1, 2, 4, 5] });
      },
    });
    await advance(0);
    fireEvent.click(screen.getByTestId('select-toggle'));
    fireEvent.click(screen.getByTestId('select-all'));
    await ownerChangesSharing();
    expect(tile(3)).toBeNull();

    await act(async () => answer({ ids: [1, 2, 3, 4, 5] }));
    await advance(0);
    expect(screen.getByTestId('selected-count').textContent).toBe('4 selected');
    expect(screen.getByTestId('download-selected').textContent).toBe('Download selected (4)');
  });

  it('a Select all answered after a tab change is dropped', async () => {
    let answer!: (r: { ids: number[] }) => void;
    const photoIds = vi.fn(() => new Promise<{ ids: number[] }>((r) => (answer = r)));
    render(<App api={mockGuestApi({ ...withEvent(signedIn), photos: async () => page([1, 2, 3]), photoIds })} />);
    await screen.findAllByTestId('photo-tile');
    fireEvent.click(screen.getByTestId('select-toggle'));
    fireEvent.click(screen.getByTestId('select-all'));
    fireEvent.click(screen.getByTestId('tab-all'));
    fireEvent.click(await screen.findByTestId('select-toggle'));
    await act(async () => answer({ ids: [1, 2, 3] }));
    await waitFor(() => expect(screen.getByTestId('selected-count').textContent).toBe('Tap photos to select'));
  });

  it('ignores the first revision it sees', async () => {
    const { photoIds, heartbeat } = setup({ revs: 'same' });
    await advance(0);
    await ownerChangesSharing();
    await ownerChangesSharing();
    expect(heartbeat.mock.calls.length).toBeGreaterThanOrEqual(3);
    expect(photoIds).not.toHaveBeenCalled();
  });
});

describe('person links', () => {
  /** Opens the page at the event's address with `?k=token`, as a shared person link does. */
  function openWithLink(token: string) {
    window.history.replaceState(null, '', `/e/asha-rohan/?k=${token}`);
  }
  afterEach(() => {
    window.history.replaceState(null, '', '/');
  });

  async function signIn(password = 'rose') {
    await screen.findByTestId('enter-name');
    fill('enter-name', 'Mia');
    fill('enter-password', password);
    fireEvent.click(screen.getByTestId('enter-submit'));
  }

  it('a link in the address is sent with event and enter', async () => {
    openWithLink('tok-1');
    const event = vi.fn(async () => ({ ...baseEvent, link_ok: true }));
    const enter = vi.fn(async () => ({ name: 'Mia', has_selfie: false, link_label: 'Photos picked for you' }));
    render(<App api={mockGuestApi({ event, enter, photos: async () => page([1]) })} />);
    await screen.findByTestId('enter-name');
    expect(event).toHaveBeenCalledWith('tok-1');
    // The token read when the page opened is the one used, whatever the address says later.
    window.history.replaceState(null, '', '/e/asha-rohan/');
    await signIn();
    await waitFor(() => expect(enter).toHaveBeenCalledWith({ name: 'Mia', password: 'rose', link: 'tok-1' }));
  });

  it('a dead link shows its message', async () => {
    // Dead when the page opens, before the guest is in: the message, and a way on to the album.
    openWithLink('gone');
    const enter = vi.fn(async () => ({ name: 'Mia', has_selfie: false }));
    const first = render(<App api={mockGuestApi({ enter })} />);
    expect(await screen.findByText(LINK_GONE)).toBeTruthy();
    expect(screen.queryByTestId('enter-name')).toBeNull();
    // The address keeps the token until the guest moves on.
    expect(window.location.search).toBe('?k=gone');
    fireEvent.click(screen.getByRole('button', { name: 'Continue to the album' }));
    // The usual sign-in, password and all, with the link forgotten.
    await signIn('demo');
    await waitFor(() => expect(enter).toHaveBeenCalledWith({ name: 'Mia', password: 'demo' }));
    expect(window.location.search).toBe('');
    first.unmount();

    // Revoked between opening the page and entering: the same message and the same way on.
    openWithLink(MOCK_LINK);
    const refused = vi.fn(async () => {
      throw new ApiError(410, 'link_gone', LINK_GONE);
    });
    render(<App api={mockGuestApi({ enter: refused })} />);
    await signIn('demo');
    expect(await screen.findByText(LINK_GONE)).toBeTruthy();
    expect(screen.queryByTestId('enter-name')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Continue to the album' }));
    expect(await screen.findByTestId('enter-name')).toBeTruthy();
    expect(window.location.search).toBe('');
  });

  it('a guest who is already in takes a live link and lands on its photos', async () => {
    // "Grandma": in through the general link without a selfie, then her own link on the same phone.
    openWithLink('tok-grandma');
    const event = vi.fn(async (k?: string) => ({
      ...baseEvent,
      session: { name: 'Grandma', has_selfie: false },
      ...(k ? { link_ok: true } : {}),
    }));
    const attachLink = vi.fn(async () => ({ name: 'Grandma', has_selfie: false, link_label: 'Greta Green' }));
    const photos = vi.fn(async (q: { scope: string }) => (q.scope === 'link' ? page([4, 5]) : page([1, 2, 3])));
    const first = render(<App api={mockGuestApi({ event, attachLink, photos })} />);
    expect(await screen.findAllByTestId('photo-tile')).toHaveLength(2);
    expect(attachLink).toHaveBeenCalledWith('tok-grandma');
    expect(screen.getByTestId('tab-link').getAttribute('aria-selected')).toBe('true');
    expect(screen.getByTestId('tab-link').textContent).toContain('Greta Green');
    expect(window.location.search).toBe('');
    first.unmount();

    // A shared tablet that holds another link's session: the new link replaces it.
    openWithLink('tok-other');
    const other = vi.fn(async (k?: string) => ({
      ...baseEvent,
      session: { name: 'Grandpa', has_selfie: true, link_label: 'Grandpa' },
      ...(k ? { link_ok: true } : {}),
    }));
    const replace = vi.fn(async () => ({ name: 'Grandpa', has_selfie: true, link_label: 'Greta Green' }));
    const second = render(<App api={mockGuestApi({ event: other, attachLink: replace, photos })} />);
    await waitFor(() => expect(screen.getByTestId('tab-link').textContent).toContain('Greta Green'));
    expect(replace).toHaveBeenCalledWith('tok-other');
    expect(screen.getByTestId('tab-link').getAttribute('aria-selected')).toBe('true');
    second.unmount();

    // Revoked between the two requests: said once, and the visit goes on as before.
    openWithLink('tok-raced');
    const raced = vi.fn(async () => {
      throw new ApiError(410, 'link_gone', LINK_GONE);
    });
    render(
      <App
        api={mockGuestApi({
          event: async (k?: string) => ({ ...baseEvent, ...signedIn, ...(k ? { link_ok: true } : {}) }),
          attachLink: raced,
          photos: async () => page([1, 2]),
        })}
      />,
    );
    expect(await screen.findAllByTestId('photo-tile')).toHaveLength(2);
    expect(raced).toHaveBeenCalled();
    expect(screen.getByRole('status').textContent).toBe(LINK_GONE);
    expect(screen.queryByTestId('tab-link')).toBeNull();
    expect(window.location.search).toBe('');
  });

  it('a dead link does not stop a guest who is already in', async () => {
    // With a selfie: the gallery, the sentence once as a toast, and the token gone from the address.
    openWithLink('gone');
    const event = vi.fn(async (k?: string) => ({ ...baseEvent, ...signedIn, ...(k ? { link_ok: false } : {}) }));
    const first = render(<App api={mockGuestApi({ event, photos: async () => page([1, 2]) })} />);
    expect(await screen.findAllByTestId('photo-tile')).toHaveLength(2);
    expect(screen.getByRole('status').textContent).toBe(LINK_GONE);
    expect(window.location.search).toBe('');
    expect(screen.getByTestId('tab-mine').getAttribute('aria-selected')).toBe('true');
    first.unmount();

    // Without a selfie: the selfie screen, saying why.
    openWithLink('gone');
    render(<App api={mockGuestApi(withEvent({ session: { name: 'Mia', has_selfie: false }, link_ok: false }))} />);
    expect(await screen.findByRole('heading', { name: 'Choose a photo of yourself' })).toBeTruthy();
    expect(screen.getByTestId('selfie-notice').textContent).toBe(LINK_GONE);
    expect(window.location.search).toBe('');
  });

  it('a link that dies mid-visit leaves the guest what else they may see', async () => {
    const label = { link_label: 'Photos picked for you' };
    const photos = vi.fn(async (q: { scope: string }): Promise<PhotoPage> => {
      if (q.scope === 'link') throw new ApiError(410, 'link_gone', LINK_GONE);
      return q.scope === 'all' ? page([7, 8, 9]) : page([1, 2]);
    });

    // With a selfie: their own photos, and the link's tab gone.
    const withSelfie = render(<App api={mockGuestApi({ ...withEvent({ session: { name: 'Mia', has_selfie: true, ...label } }), photos })} />);
    await waitFor(() => expect(screen.getAllByTestId('photo-tile')).toHaveLength(2));
    expect(screen.queryByTestId('tab-link')).toBeNull();
    expect(screen.getByTestId('tab-mine').getAttribute('aria-selected')).toBe('true');
    expect(screen.getByRole('status').textContent).toBe(LINK_GONE);
    withSelfie.unmount();

    // Without a selfie, All photos on: All photos, with "Find my photos".
    const browsing = render(<App api={mockGuestApi({ ...withEvent({ session: { name: 'Mia', has_selfie: false, ...label } }), photos })} />);
    await waitFor(() => expect(screen.getAllByTestId('photo-tile')).toHaveLength(3));
    expect(screen.getByRole('heading', { name: 'All photos' })).toBeTruthy();
    expect(screen.getByRole('status').textContent).toBe(LINK_GONE);
    fireEvent.click(screen.getByTestId('find-me'));
    // The selfie screen has a way back to the album.
    fireEvent.click(await screen.findByRole('button', { name: 'Back to photos' }));
    await waitFor(() => expect(screen.getAllByTestId('photo-tile')).toHaveLength(3));
    browsing.unmount();

    // Without a selfie, All photos off: the selfie screen, saying why.
    render(
      <App api={mockGuestApi({ ...withEvent({ allow_all_photos: false, session: { name: 'Mia', has_selfie: false, ...label } }), photos })} />,
    );
    expect(await screen.findByRole('heading', { name: 'Choose a photo of yourself' })).toBeTruthy();
    expect(screen.getByTestId('selfie-notice').textContent).toBe(LINK_GONE);
    expect(screen.queryByRole('button', { name: 'Back to photos' })).toBeNull();
  });

  it('a dead link is handled once, however many answers say so', async () => {
    const gone = () => new ApiError(410, 'link_gone', LINK_GONE);
    const photos = vi.fn(async (q: { scope: string }): Promise<PhotoPage> => {
      if (q.scope === 'link') throw gone();
      return page([1, 2]);
    });
    // The heartbeat brings a second 410 just after the first was dealt with.
    const heartbeat = vi.fn(() => new Promise<number | null>((_, reject) => setTimeout(() => reject(gone()), 30)));
    render(
      <App
        api={mockGuestApi({
          ...withEvent({ session: { name: 'Mia', has_selfie: true, link_label: 'Photos picked for you' } }),
          photos,
          heartbeat,
        })}
      />,
    );
    await waitFor(() => expect(screen.getAllByTestId('photo-tile')).toHaveLength(2));
    await waitFor(() => expect(heartbeat).toHaveBeenCalled());
    await act(async () => {
      await new Promise((r) => setTimeout(r, 80));
    });
    expect(screen.getAllByRole('status')).toHaveLength(1);
    // One new gallery: its own photos are asked for once.
    expect(photos.mock.calls.filter(([q]) => q.scope === 'mine')).toHaveLength(1);
  });

  it('a selfie screen reached through no_selfie offers no way back', async () => {
    // A guest without a selfie, browsing All photos after their link died.
    const photos = vi.fn(async (q: { scope: string }): Promise<PhotoPage> => {
      if (q.scope === 'link') throw new ApiError(410, 'link_gone', LINK_GONE);
      return page([7, 8]);
    });
    render(
      <App api={mockGuestApi({ ...withEvent({ session: { name: 'Mia', has_selfie: false, link_label: 'Photos picked for you' } }), photos })} />,
    );
    await waitFor(() => expect(screen.getAllByTestId('photo-tile')).toHaveLength(2));
    // The server then asks for a selfie: Back would only come straight back here.
    photos.mockRejectedValueOnce(new ApiError(409, 'no_selfie', 'Take a selfie to find your photos.'));
    // Any list call can say it; coming back to the album makes one.
    fireEvent.click(screen.getByTestId('find-me'));
    fireEvent.click(await screen.findByRole('button', { name: 'Back to photos' }));
    expect(await screen.findByRole('heading', { name: 'Choose a photo of yourself' })).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Back to photos' })).toBeNull();
  });

  it("a link visitor lands on the link's photos without a selfie", async () => {
    openWithLink(MOCK_LINK);
    const api = mockGuestApi();
    const photos = vi.spyOn(api, 'photos');
    render(<App api={api} />);
    // The token stays in the address until the guest is in through it.
    await screen.findByTestId('enter-name');
    expect(window.location.search).toBe(`?k=${MOCK_LINK}`);
    await signIn('demo');
    const tab = await screen.findByTestId('tab-link');
    expect(window.location.search).toBe('');
    expect(tab.textContent).toBe('Photos picked for you');
    expect(tab.getAttribute('aria-selected')).toBe('true');
    await waitFor(() => expect(screen.getAllByTestId('photo-tile').length).toBeGreaterThan(0));
    expect(photos).toHaveBeenCalledWith(expect.objectContaining({ scope: 'link' }));
    expect(photos).not.toHaveBeenCalledWith(expect.objectContaining({ scope: 'mine' }));
    // No selfie yet: no "Your photos" to show, and no selfie step on the way in.
    expect(screen.queryByTestId('tab-mine')).toBeNull();
    expect(screen.queryByTestId('selfie-file')).toBeNull();

    // "Find my photos" leads to the selfie screen as usual, and back.
    fireEvent.click(screen.getByTestId('find-me'));
    expect(await screen.findByRole('heading', { name: 'Choose a photo of yourself' })).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: 'Back to photos' }));
    expect((await screen.findByTestId('tab-link')).getAttribute('aria-selected')).toBe('true');
  });
});

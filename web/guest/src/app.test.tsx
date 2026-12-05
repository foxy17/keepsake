import type { EventPublic, PhotoPage, SelfieStatus } from '@photofinder/shared';
import { fireEvent, render, screen, waitFor } from '@testing-library/preact';
import { App } from './app';
import { ApiError, type GuestApi } from './api';
import { mockGuestApi } from './mock';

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
  require_contact: false,
  allow_all_photos: true,
  download_mode: 'originals',
  session: null,
};

function withEvent(patch: Partial<EventPublic> = {}): Pick<GuestApi, 'event'> {
  return { event: vi.fn(async () => ({ ...baseEvent, ...patch })) };
}

const signedIn = { session: { name: 'Mia', has_selfie: true } };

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

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.location.hash = '';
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

  it('requires contact only when the event requires it', async () => {
    const enter = vi.fn(async () => ({ name: 'Mia', has_selfie: false }));
    const first = render(<App api={mockGuestApi({ ...withEvent({ require_contact: true }), enter })} />);
    expect(await screen.findByLabelText('Phone or email')).toBeTruthy();
    fill('enter-name', 'Mia');
    fill('enter-password', 'rose');
    fireEvent.click(screen.getByTestId('enter-submit'));
    expect(enter).not.toHaveBeenCalled();
    expect(screen.getByTestId('enter-contact').getAttribute('aria-invalid')).toBe('true');
    first.unmount();

    render(<App api={mockGuestApi({ ...withEvent(), enter })} />);
    expect(await screen.findByLabelText('Phone or email (optional)')).toBeTruthy();
    fill('enter-name', 'Mia');
    fill('enter-password', 'rose');
    fireEvent.click(screen.getByTestId('enter-submit'));
    await waitFor(() => expect(enter).toHaveBeenCalledWith({ name: 'Mia', contact: null, password: 'rose' }));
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

  it('shows the retry seconds on rate_limited', async () => {
    const enter = vi.fn(async () => {
      throw new ApiError(429, 'rate_limited', 'slow down', 42);
    });
    render(<App api={mockGuestApi({ ...withEvent(), enter })} />);
    await screen.findByTestId('enter-name');
    fill('enter-name', 'Mia');
    fill('enter-password', 'nope');
    fireEvent.click(screen.getByTestId('enter-submit'));
    expect((await screen.findByTestId('enter-error')).textContent).toBe('Too many tries. Try again in 42 s.');
  });

  it('shows the unknown-link message for a 404 event', async () => {
    const event = vi.fn(async () => {
      throw new ApiError(404, 'not_found', 'not found');
    });
    render(<App api={mockGuestApi({ event })} />);
    expect(await screen.findByText("This link doesn't match an event.")).toBeTruthy();
  });

  it('shows the closed message for a closed event', async () => {
    render(<App api={mockGuestApi(withEvent({ status: 'closed' }))} />);
    expect(await screen.findByText('This event is closed.')).toBeTruthy();
    expect(screen.queryByTestId('enter-submit')).toBeNull();
  });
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
    render(<App api={mockGuestApi({ ...withEvent(), enter, uploadSelfie, selfieStatus, photos })} />);

    await screen.findByTestId('enter-name');
    fill('enter-name', 'Mia');
    fill('enter-password', 'rose');
    fireEvent.click(screen.getByTestId('enter-submit'));

    expect(await screen.findByRole('heading', { name: 'Take a selfie to find your photos' })).toBeTruthy();
    chooseFile();
    await waitFor(() => expect(screen.getByTestId('selfie-status').textContent).toBe("You're #2 in line"));
    expect(uploadSelfie).toHaveBeenCalledTimes(1);
    const tiles = await screen.findAllByTestId('photo-tile', {}, { timeout: 4000 });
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
    await screen.findByRole('heading', { name: 'Take a selfie to find your photos' });
    chooseFile();
    expect(await screen.findByText("We couldn't find a face. Try again in good light.")).toBeTruthy();
    expect(screen.getByRole('heading', { name: 'Take a selfie to find your photos' })).toBeTruthy();
    expect(screen.getByTestId('selfie-file')).toBeTruthy();
  });

  it('resumes straight into the gallery when session.has_selfie', async () => {
    const enter = vi.fn();
    render(<App api={mockGuestApi({ ...withEvent(signedIn), enter, photos: async () => page([7, 8]) })} />);
    expect(await screen.findAllByTestId('photo-tile')).toHaveLength(2);
    expect(enter).not.toHaveBeenCalled();
  });

  it('asks for a selfie again when session exists but has_selfie is false', async () => {
    render(<App api={mockGuestApi(withEvent({ session: { name: 'Mia', has_selfie: false } }))} />);
    expect(await screen.findByRole('heading', { name: 'Take a selfie to find your photos' })).toBeTruthy();
    expect(screen.queryByTestId('enter-name')).toBeNull();
  });
});

describe('gallery', () => {
  it('hides the All photos tab when allow_all_photos is false', async () => {
    render(<App api={mockGuestApi({ ...withEvent({ ...signedIn, allow_all_photos: false }), photos: async () => page([1]) })} />);
    await screen.findAllByTestId('photo-tile');
    expect(screen.getByTestId('tab-mine')).toBeTruthy();
    expect(screen.queryByTestId('tab-all')).toBeNull();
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
    const photoIds = vi.fn(async () => ({ ids: [1, 2, 3] }));
    const api = mockGuestApi({ ...withEvent(signedIn), photos: async () => page([1, 2]), photoIds });
    let submitted: HTMLFormElement | null = null;
    vi.spyOn(HTMLFormElement.prototype, 'submit').mockImplementation(function (this: HTMLFormElement) {
      submitted = this;
    });
    render(<App api={api} />);
    await screen.findAllByTestId('photo-tile');
    fireEvent.click(screen.getByTestId('select-toggle'));
    fireEvent.click(screen.getByTestId('select-all'));
    await waitFor(() => expect(screen.getByTestId('selected-count').textContent).toContain('3'));
    expect(photoIds).toHaveBeenCalledWith('mine', 0);
    expect(screen.getByTestId('download-selected').textContent).toBe('Download selected (3)');
    fireEvent.click(screen.getByTestId('download-selected'));

    expect(submitted).not.toBeNull();
    const form = submitted! as HTMLFormElement;
    expect(form.getAttribute('action')).toBe(api.zipUrl());
    expect(form.method.toLowerCase()).toBe('post');
    expect((form.querySelector('input[name=ids]') as HTMLInputElement).value).toBe('1,2,3');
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

  it('returns to landing on a 401 from photos', async () => {
    const photos = vi.fn(async () => {
      throw new ApiError(401, 'unauthorized', 'unauthorized');
    });
    render(<App api={mockGuestApi({ ...withEvent(signedIn), photos })} />);
    expect(await screen.findByTestId('enter-name')).toBeTruthy();
    expect(screen.queryByTestId('photo-tile')).toBeNull();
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

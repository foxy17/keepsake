import type { EventPublic } from '@photofinder/shared';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/preact';
import { ApiError, type GuestApi, type PhotosRequest } from './api';
import { App } from './app';
import { MOCK_LINK, mockGuestApi } from './mock';

// The family views and person links in the guest app, against the mock server.

// jsdom has no canvas: skip the real re-encode.
vi.mock('./lib/selfie', async (importOriginal) => {
  const orig = await importOriginal<typeof import('./lib/selfie')>();
  return { ...orig, fileToJpeg: vi.fn(async () => new Blob(['jpeg'], { type: 'image/jpeg' })) };
});

class FakeIO {
  observe() {}
  unobserve() {}
  disconnect() {}
}

function layout(phone: boolean) {
  vi.stubGlobal('matchMedia', (query: string) => ({ matches: phone, media: query, addEventListener() {}, removeEventListener() {} }));
}

/**
 * The mock with its selfie search answered at once: the mock reports "done" on its fifth poll,
 * so each status call here polls it five times.
 */
function quickSelfies(api: GuestApi): GuestApi {
  return {
    ...api,
    selfieStatus: async (ticket) => {
      let status = await api.selfieStatus(ticket);
      for (let i = 1; i < 5; i++) status = await api.selfieStatus(ticket);
      return status;
    },
  };
}

/** A guest already in, with a selfie and `members` family members. */
async function guest({ members = 0, settings = {}, link }: { members?: number; settings?: Partial<EventPublic>; link?: string } = {}) {
  const api = quickSelfies(mockGuestApi({}, settings));
  await api.enter({ name: 'Mia', contact: null, password: 'demo', ...(link ? { link } : {}) });
  if (!link) {
    await api.uploadSelfie(new Blob(['me']));
    await api.selfieStatus('t');
  }
  for (let i = 0; i < members; i++) {
    await api.uploadSelfie(new Blob(['them']), { member: true });
    await api.selfieStatus('t');
  }
  return api;
}

function chooseFile() {
  const input = screen.getByTestId('selfie-file') as HTMLInputElement;
  Object.defineProperty(input, 'files', { value: [new File(['x'], 'them.jpg', { type: 'image/jpeg' })], configurable: true });
  fireEvent.change(input);
}

const pressed = (testId: string) => screen.getByTestId(testId).getAttribute('aria-pressed');

async function openMenu() {
  fireEvent.click(await screen.findByRole('button', { name: 'Album menu' }));
  return screen.findByRole('dialog', { name: 'Album menu' });
}

beforeEach(() => {
  vi.stubGlobal('IntersectionObserver', FakeIO);
  layout(false);
  localStorage.clear();
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('family views', () => {
  it('Add a family member appears only with the setting and a selfie', async () => {
    // Setting on, selfie taken: in the desktop header, and in the phone menu.
    render(<App api={await guest()} />);
    expect((await screen.findByTestId('add-family')).textContent).toBe('Add a family member');
    cleanup();
    layout(true);
    render(<App api={await guest()} />);
    expect(within(await openMenu()).getByTestId('add-family').textContent).toBe('Add a family member');
    cleanup();

    // Setting off.
    layout(false);
    render(<App api={await guest({ settings: { guest_family: false } })} />);
    await screen.findAllByTestId('photo-tile');
    expect(screen.queryByTestId('add-family')).toBeNull();
    cleanup();
    layout(true);
    render(<App api={await guest({ settings: { guest_family: false } })} />);
    expect(within(await openMenu()).queryByTestId('add-family')).toBeNull();
    cleanup();

    // No selfie: a link visitor is offered "Find my photos" instead.
    layout(false);
    render(<App api={await guest({ link: MOCK_LINK })} />);
    await screen.findAllByTestId('photo-tile');
    expect(screen.queryByTestId('add-family')).toBeNull();
    expect(screen.getByTestId('find-me').textContent).toBe('Find my photos');
    cleanup();
    layout(true);
    render(<App api={await guest({ link: MOCK_LINK })} />);
    const tab = await screen.findByRole('tab', { name: 'My photos' });
    expect(tab.closest('nav')).toBeTruthy();
    expect(screen.queryByTestId('add-family')).toBeNull();
    fireEvent.click(tab);
    expect(await screen.findByTestId('selfie-file')).toBeTruthy();
  });

  it('adding a member sends member and reveals the switch', async () => {
    const api = await guest();
    const uploadSelfie = vi.spyOn(api, 'uploadSelfie');
    render(<App api={api} />);
    await screen.findAllByTestId('photo-tile');
    expect(screen.queryByRole('group', { name: 'Whose photos' })).toBeNull();

    fireEvent.click(screen.getByTestId('add-family'));
    expect(await screen.findByRole('heading', { name: 'Take a photo of your family member' })).toBeTruthy();
    chooseFile();
    await waitFor(() => expect(uploadSelfie).toHaveBeenCalledWith(expect.any(Blob), { member: true }));

    const who = await screen.findByRole('group', { name: 'Whose photos' });
    expect(within(who).getAllByRole('button').map((b) => b.textContent)).toEqual(['Me', 'My family', 'All of us together']);
    // Straight to the photos the member is in.
    expect(pressed('who-family')).toBe('true');
    expect(screen.getByTestId('tab-mine').getAttribute('aria-selected')).toBe('true');
  });

  it('the switch lists family and together', async () => {
    const api = await guest({ members: 1 });
    const photos = vi.spyOn(api, 'photos');
    const photoIds = vi.spyOn(api, 'photoIds');
    render(<App api={api} />);
    await screen.findByRole('group', { name: 'Whose photos' });
    expect(pressed('who-mine')).toBe('true');
    await waitFor(() => expect(photos).toHaveBeenLastCalledWith(expect.objectContaining({ scope: 'mine' })));

    fireEvent.click(screen.getByTestId('who-family'));
    await waitFor(() => expect(photos).toHaveBeenLastCalledWith(expect.objectContaining({ scope: 'family', offset: 0, adjust: 0 })));
    expect(pressed('who-family')).toBe('true');
    expect(pressed('who-mine')).toBe('false');

    fireEvent.click(screen.getByTestId('who-together'));
    await waitFor(() => expect(photos).toHaveBeenLastCalledWith(expect.objectContaining({ scope: 'together', offset: 0, adjust: 0 })));

    // Show more works in every view.
    fireEvent.click(screen.getByTestId('show-more'));
    await waitFor(() => expect(photos).toHaveBeenLastCalledWith(expect.objectContaining({ scope: 'together', adjust: 1 })));

    // Select all there takes every frame, as in Your photos.
    fireEvent.click(screen.getByTestId('select-toggle'));
    fireEvent.click(screen.getByTestId('select-all'));
    await waitFor(() => expect(photoIds).toHaveBeenCalledWith('together', 1));
    const every = (await api.photoIds('together', 1)).ids.length;
    await waitFor(() => expect(screen.getByTestId('download-selected').textContent).toBe(`Download selected (${every})`));
  });

  it('Remove family members goes back to Me', async () => {
    const api = await guest({ members: 2 });
    const clearFamily = vi.spyOn(api, 'clearFamily');
    const photos = vi.spyOn(api, 'photos');
    render(<App api={api} />);
    fireEvent.click(await screen.findByTestId('who-together'));
    await waitFor(() => expect(photos).toHaveBeenLastCalledWith(expect.objectContaining({ scope: 'together' })));

    // It asks first; Cancel changes nothing.
    fireEvent.click(screen.getByTestId('clear-family'));
    const ask = await screen.findByRole('dialog', { name: 'Remove all family members?' });
    expect(ask.textContent).toContain('You will need to take their photos again.');
    fireEvent.click(within(ask).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Remove all family members?' })).toBeNull());
    expect(clearFamily).not.toHaveBeenCalled();
    expect(pressed('who-together')).toBe('true');

    fireEvent.click(screen.getByTestId('clear-family'));
    fireEvent.click(within(await screen.findByRole('dialog', { name: 'Remove all family members?' })).getByRole('button', { name: 'Remove' }));
    await waitFor(() => expect(clearFamily).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(screen.queryByRole('group', { name: 'Whose photos' })).toBeNull());
    // The button that asked is gone: focus is on the count.
    await waitFor(() => expect(document.activeElement).toBe(screen.getByTestId('photo-count')));
    await waitFor(() => expect(photos).toHaveBeenLastCalledWith(expect.objectContaining({ scope: 'mine' })));
    expect(screen.queryByTestId('clear-family')).toBeNull();
    expect(screen.getByTestId('add-family')).toBeTruthy();
    expect(screen.getByTestId('tab-mine').getAttribute('aria-selected')).toBe('true');
  });

  it('no element anywhere offers a list of people', async () => {
    // Words that would only appear beside a list of people or faces.
    const PEOPLE_WORDS = /\b(people|persons?|faces?|members? list)\b/i;
    const LINK_LABEL = 'Photos picked for you';
    function check(where: string) {
      const text = document.body.textContent ?? '';
      expect(text, where).not.toMatch(PEOPLE_WORDS);
      expect(document.querySelector('[role="list"], [role="listbox"], select, ul, ol'), where).toBeNull();
      expect(document.querySelector('img[src*="crop"], img[src*="face"]'), where).toBeNull();
    }
    /** The link's label is the only name a guest sees, and only as the title of its photos. */
    function labelOnlyAsTitle(where: string) {
      for (const el of screen.queryAllByText(LINK_LABEL)) {
        expect(el.closest('[data-testid="tab-link"], .gallery-heading'), where).not.toBeNull();
      }
    }

    for (const phone of [false, true]) {
      layout(phone);
      const api = await guest({ members: 1 });
      render(<App api={api} />);
      await screen.findAllByTestId('photo-tile');
      check(`own photos, phone ${phone}`);
      for (const who of ['who-family', 'who-together']) {
        fireEvent.click(screen.getByTestId(who));
        await waitFor(() => expect(pressed(who)).toBe('true'));
        await screen.findAllByTestId('photo-tile');
        check(`${who}, phone ${phone}`);
      }
      fireEvent.click(screen.getAllByTestId('photo-tile')[0]);
      await screen.findByTestId('viewer');
      check(`viewer, phone ${phone}`);
      fireEvent.click(screen.getByTestId('not-me'));
      await screen.findByRole('button', { name: 'Undo' });
      check(`Not me, phone ${phone}`);
      fireEvent.click(screen.getByTestId('viewer-close'));
      if (phone) {
        await openMenu();
        check('menu');
        fireEvent.click(screen.getByRole('button', { name: 'Close' }));
      }
      fireEvent.click(screen.getByTestId('tab-all'));
      await screen.findAllByTestId('photo-tile');
      check(`all photos, phone ${phone}`);
      cleanup();

      const visitor = await guest({ link: MOCK_LINK });
      render(<App api={visitor} />);
      await screen.findAllByTestId('photo-tile');
      check(`link visitor, phone ${phone}`);
      labelOnlyAsTitle(`link visitor, phone ${phone}`);
      fireEvent.click(screen.getAllByTestId('photo-tile')[0]);
      await screen.findByTestId('viewer');
      check(`link viewer, phone ${phone}`);
      labelOnlyAsTitle(`link viewer, phone ${phone}`);
      cleanup();
    }
  });
});

describe('family views when the server says no', () => {
  /** The guest's family views answer with `code`; every other list as usual. */
  async function refusing(code: 'family_off' | 'no_family') {
    const api = await guest({ members: 1 });
    const photos = api.photos;
    const spy = vi.spyOn(api, 'photos').mockImplementation(async (q: PhotosRequest) => {
      if (q.scope === 'family' || q.scope === 'together') {
        throw code === 'family_off'
          ? new ApiError(403, 'family_off', 'Adding family members is turned off for this album.')
          : new ApiError(409, 'no_family', 'Add a family member first.');
      }
      return photos(q);
    });
    render(<App api={api} />);
    fireEvent.click(await screen.findByTestId('who-family'));
    return spy;
  }

  it('family_off goes back to Me and takes the family controls away, for good', async () => {
    const photos = await refusing('family_off');
    expect((await screen.findByRole('status')).textContent).toBe('Adding family members is turned off for this album.');
    await waitFor(() => expect(screen.queryByRole('group', { name: 'Whose photos' })).toBeNull());
    await waitFor(() => expect(photos).toHaveBeenLastCalledWith(expect.objectContaining({ scope: 'mine' })));
    expect(screen.queryByTestId('add-family')).toBeNull();
    expect(screen.queryByTestId('clear-family')).toBeNull();
    // A new gallery (back from the selfie screen) still knows.
    fireEvent.click(screen.getByTestId('retake'));
    fireEvent.click(await screen.findByRole('button', { name: 'Back to photos' }));
    await screen.findAllByTestId('photo-tile');
    expect(screen.queryByTestId('add-family')).toBeNull();
    expect(screen.queryByRole('group', { name: 'Whose photos' })).toBeNull();
  });

  it('family_off keeps what the gallery read again about the event', async () => {
    const api = await guest({ members: 1 });
    render(<App api={api} />);
    await screen.findByRole('group', { name: 'Whose photos' });
    // Downloads close mid-visit: the gallery reads the event again.
    const read = api.event;
    vi.spyOn(api, 'event').mockImplementation(async (k) => ({ ...(await read(k)), downloads_closed: true }));
    vi.spyOn(api, 'photoIds').mockRejectedValue(new ApiError(403, 'downloads_closed', 'Downloads have closed.'));
    fireEvent.click(screen.getByTestId('select-toggle'));
    fireEvent.click(screen.getByTestId('select-all'));
    await waitFor(() => expect(screen.queryByTestId('select-toggle')).toBeNull());
    // Then family members are turned off: downloads stay closed.
    const photos = api.photos;
    const spy = vi.spyOn(api, 'photos').mockImplementation(async (q: PhotosRequest) => {
      if (q.scope === 'family') throw new ApiError(403, 'family_off', 'Adding family members is turned off for this album.');
      return photos(q);
    });
    fireEvent.click(screen.getByTestId('who-family'));
    await waitFor(() => expect(screen.queryByRole('group', { name: 'Whose photos' })).toBeNull());
    await waitFor(() => expect(spy).toHaveBeenLastCalledWith(expect.objectContaining({ scope: 'mine' })));
    await screen.findAllByTestId('photo-tile');
    expect(screen.queryByTestId('add-family')).toBeNull();
    expect(screen.queryByTestId('select-toggle')).toBeNull();
    expect(screen.getByTestId('downloads-closed')).toBeTruthy();
  });

  it('no_family (members forgotten) goes back to Me and offers adding them again', async () => {
    const photos = await refusing('no_family');
    expect((await screen.findByRole('status')).textContent).toBe('Add a family member to see these photos.');
    await waitFor(() => expect(screen.queryByRole('group', { name: 'Whose photos' })).toBeNull());
    await waitFor(() => expect(photos).toHaveBeenLastCalledWith(expect.objectContaining({ scope: 'mine' })));
    expect(screen.queryByTestId('clear-family')).toBeNull();
    expect(screen.getByTestId('add-family')).toBeTruthy();
  });
});

describe('the family member selfie', () => {
  it('a full family says so instead of starting the camera, and the entry goes', async () => {
    const getUserMedia = vi.fn();
    vi.stubGlobal('navigator', { ...navigator, mediaDevices: { getUserMedia } });
    const api = await guest({ members: 6 });
    render(<App api={api} />);
    fireEvent.click(await screen.findByTestId('add-family'));
    expect((await screen.findByTestId('family-full')).textContent).toBe('You have added as many family members as this album allows.');
    expect(screen.queryByTestId('selfie-file')).toBeNull();
    expect(getUserMedia).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: 'Back to photos' }));
    await screen.findAllByTestId('photo-tile');
    // The album's limit is known now: no entry to a screen that would only refuse.
    expect(screen.queryByTestId('add-family')).toBeNull();
    expect(screen.getByTestId('clear-family')).toBeTruthy();
  });

  it('family_full from the upload shows on the selfie screen', async () => {
    const api = await guest({ members: 1 });
    vi.spyOn(api, 'uploadSelfie').mockRejectedValue(
      new ApiError(409, 'family_full', 'You have added as many family members as this album allows.'),
    );
    render(<App api={api} />);
    fireEvent.click(await screen.findByTestId('add-family'));
    await screen.findByRole('heading', { name: 'Take a photo of your family member' });
    chooseFile();
    expect((await screen.findByTestId('family-full')).textContent).toBe('You have added as many family members as this album allows.');
    expect(screen.queryByTestId('selfie-file')).toBeNull();
  });

  it('member is sent only in member mode', async () => {
    const api = await guest();
    const uploadSelfie = vi.spyOn(api, 'uploadSelfie');
    render(<App api={api} />);
    // The guest's own selfie again: no member.
    fireEvent.click(await screen.findByTestId('retake'));
    await screen.findByRole('heading', { name: 'Choose a photo of yourself' });
    chooseFile();
    await waitFor(() => expect(uploadSelfie).toHaveBeenCalledTimes(1));
    expect(uploadSelfie.mock.calls[0]).toHaveLength(1);
    await screen.findAllByTestId('photo-tile');

    fireEvent.click(screen.getByTestId('add-family'));
    await screen.findByRole('heading', { name: 'Take a photo of your family member' });
    chooseFile();
    await waitFor(() => expect(uploadSelfie).toHaveBeenCalledTimes(2));
    expect(uploadSelfie.mock.calls[1][1]).toEqual({ member: true });
  });

  it('a member photo uses the back camera, shown unmirrored', async () => {
    const stream = { getTracks: () => [{ stop: vi.fn() }] } as unknown as MediaStream;
    const getUserMedia = vi.fn(async () => stream);
    vi.stubGlobal('navigator', { ...navigator, mediaDevices: { getUserMedia } });
    vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue(undefined);
    render(<App api={await guest()} />);
    fireEvent.click(await screen.findByTestId('add-family'));
    expect(await screen.findByTestId('selfie-capture')).toBeTruthy();
    expect(getUserMedia).toHaveBeenCalledWith({ video: { facingMode: 'environment' }, audio: false });
    expect(document.querySelector('main.selfie')!.classList.contains('is-member')).toBe(true);

    // The guest's own selfie keeps the front camera.
    fireEvent.click(screen.getByRole('button', { name: 'Back to photos' }));
    fireEvent.click(await screen.findByTestId('retake'));
    await waitFor(() => expect(getUserMedia).toHaveBeenLastCalledWith({ video: { facingMode: 'user' }, audio: false }));
    expect(document.querySelector('main.selfie')!.classList.contains('is-member')).toBe(false);
  });
});

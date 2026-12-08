import { ApiError, errorMessage, httpGuestApi, LINK_GONE } from './api';
import { MOCK_DISK_FULL, MOCK_LINK, mockGuestApi } from './mock';

const JPEG_HEAD = [0xff, 0xd8, 0xff, 0xe0, 0, 0x10, 0x4a, 0x46, 0x49, 0x46, 0, 1];
const HEIC_HEAD = [0, 0, 0, 0x18, 0x66, 0x74, 0x79, 0x70, 0x68, 0x65, 0x69, 0x63];

/** Records every request and answers each with `body` as JSON (204 when it is null). */
function recordFetch(body: unknown = {}) {
  const calls: { url: string; init?: RequestInit }[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, init?: RequestInit) => {
      calls.push({ url, init });
      return body === null ? new Response(null, { status: 204 }) : new Response(JSON.stringify(body), { status: 200 });
    }),
  );
  return calls;
}

afterEach(() => vi.unstubAllGlobals());

describe('the Phase 2 guest API', () => {
  it('sends the link token, show_hidden, member and Not me as the server expects', async () => {
    const api = httpGuestApi('party');
    let calls = recordFetch({ slug: 'party' });
    await api.event();
    await api.event('t0k/en');
    expect(calls.map((c) => c.url)).toEqual(['/e/party/api/event', '/e/party/api/event?k=t0k%2Fen']);

    calls = recordFetch({ items: [], total: 0, next_offset: null });
    await api.photos({ scope: 'all', offset: 0, limit: 60, adjust: 0 });
    await api.photos({ scope: 'family', offset: 60, limit: 60, adjust: 1, showHidden: true });
    expect(calls.map((c) => c.url)).toEqual([
      '/e/party/api/photos?scope=all&offset=0&limit=60&adjust=0',
      '/e/party/api/photos?scope=family&offset=60&limit=60&adjust=1&show_hidden=true',
    ]);

    calls = recordFetch({ ids: [] });
    await api.photoIds('link', 0);
    await api.photoIds('all', 0, false);
    expect(calls.map((c) => c.url)).toEqual([
      '/e/party/api/photo-ids?scope=link&adjust=0',
      '/e/party/api/photo-ids?scope=all&adjust=0&show_hidden=false',
    ]);

    calls = recordFetch({ ticket: 't' });
    await api.uploadSelfie(new Blob(['x']));
    await api.uploadSelfie(new Blob(['x']), { member: true });
    expect(calls.map((c) => c.url)).toEqual(['/e/party/api/selfie', '/e/party/api/selfie?member=1']);

    calls = recordFetch({ count: 1, max: 6 });
    expect(await api.family()).toEqual({ count: 1, max: 6 });
    await api.clearFamily();
    expect(calls.map((c) => [c.url, c.init?.method ?? 'GET'])).toEqual([
      ['/e/party/api/family', 'GET'],
      ['/e/party/api/family/clear', 'POST'],
    ]);

    calls = recordFetch({ name: 'Mia', has_selfie: false, link_label: 'Greta' });
    expect(await api.attachLink('t0k')).toMatchObject({ link_label: 'Greta' });
    expect([calls[0].url, calls[0].init?.method]).toEqual(['/e/party/api/link', 'POST']);
    expect(JSON.parse(String(calls[0].init?.body))).toEqual({ link: 't0k' });

    calls = recordFetch(null);
    await api.notMe(42, true);
    expect(calls[0].url).toBe('/e/party/api/not-me');
    expect(JSON.parse(String(calls[0].init?.body))).toEqual({ photo_id: 42, not_me: true });
  });

  it('has guest-facing text for the new refusals', () => {
    expect(errorMessage(new ApiError(410, 'link_gone', ''))).toBe(LINK_GONE);
    expect(LINK_GONE).toBe('This link is no longer active. Ask the hosts for a new one.');
    for (const code of ['family_off', 'no_family', 'family_full']) {
      expect(errorMessage(new ApiError(409, code, ''))).not.toBe('Something went wrong. Please try again.');
    }
  });
});

describe('the mock guest API', () => {
  async function signedIn(link?: string) {
    const api = mockGuestApi();
    await api.enter({ name: 'Mia', contact: null, password: 'demo', link });
    return api;
  }

  it('takes a JPEG by its first bytes, whatever the browser says its type is', async () => {
    const api = await signedIn();
    const jpeg = new Blob([new Uint8Array(JPEG_HEAD)], { type: '' });
    await expect(api.uploadPhoto(jpeg, 'IMG_1.jpg')).resolves.toMatchObject({ used: 1 });
    const heic = new Blob([new Uint8Array(HEIC_HEAD)], { type: 'image/jpeg' });
    await expect(api.uploadPhoto(heic, 'IMG_2.jpg')).rejects.toMatchObject({ status: 415, code: 'unsupported_type' });
  });

  it('lets a guest who is already in take the live link, and refuses a full disk', async () => {
    const api = await signedIn();
    await expect(api.attachLink('gone')).rejects.toMatchObject({ status: 410, code: 'link_gone' });
    expect(await api.attachLink(MOCK_LINK)).toMatchObject({ name: 'Mia', link_label: 'Photos picked for you' });
    expect((await api.event()).session?.link_label).toBe('Photos picked for you');
    await expect(api.photoIds('link', 0)).resolves.toBeTruthy();
    const jpeg = new Blob([new Uint8Array(JPEG_HEAD)], { type: '' });
    await expect(api.uploadPhoto(jpeg, MOCK_DISK_FULL)).rejects.toMatchObject({ status: 503, code: 'storage_full' });
  });

  it('collapses bursts in All photos and counts every frame', async () => {
    const api = await signedIn();
    const page = await api.photos({ scope: 'all', offset: 0, limit: 200, adjust: 0 });
    expect(page.all_count).toBe(150);
    expect(page.total).toBe(150 - 12);
    expect(page.items[0]).toMatchObject({ id: 1, similar: [{ id: 2 }, { id: 3 }] });
    expect(page.items[0].similar?.[0].similar).toBeUndefined();
    expect((await api.photoIds('all', 0)).ids).toEqual(page.items.map((i) => i.id));
  });

  it('hides hidden shots only outside the guest own lists, and shows them on request', async () => {
    const api = mockGuestApi({}, { cleanup: 'collapse_hide' });
    await api.enter({ name: 'Mia', contact: null, password: 'demo' });
    const hidden = [3, 13, 23, 33, 43, 53];
    const page = await api.photos({ scope: 'all', offset: 0, limit: 200, adjust: 0 });
    expect([page.hidden_count, page.all_count, page.total]).toEqual([6, 150, 150 - 6 - 6]);
    expect(page.items[0]).toMatchObject({ id: 1, similar: [{ id: 2 }] });
    const shown = await api.photos({ scope: 'all', offset: 0, limit: 200, adjust: 0, showHidden: true });
    expect(shown.items[0].similar).toEqual([expect.objectContaining({ id: 2 }), expect.objectContaining({ id: 3, hidden: true })]);
    expect(shown.hidden_count).toBe(6);
    const mine = await api.photos({ scope: 'mine', offset: 0, limit: 200, adjust: 2 });
    expect(mine.hidden_count).toBe(0);
    const everyMine = (await api.photoIds('mine', 2)).ids;
    const listed = mine.items.flatMap((i) => [i.id, ...(i.similar ?? []).map((x) => x.id)]);
    expect(listed.sort((a, b) => a - b)).toEqual([...everyMine].sort((a, b) => a - b));
    expect((await api.photoIds('all', 0)).ids.some((id) => hidden.includes(id))).toBe(false);
  });

  it('lists every photo as before with cleanup off', async () => {
    const api = mockGuestApi({}, { cleanup: 'off' });
    await api.enter({ name: 'Mia', contact: null, password: 'demo' });
    const page = await api.photos({ scope: 'all', offset: 0, limit: 200, adjust: 0 });
    expect(Object.keys(page).sort()).toEqual(['items', 'next_offset', 'total']);
    expect(page.total).toBe(150);
    expect(Object.keys(page.items[0]).sort()).toEqual(['height', 'id', 'score', 'width']);
  });

  it('adds family members and lists the family views', async () => {
    const api = await signedIn();
    await expect(api.uploadSelfie(new Blob(['x']), { member: true })).rejects.toMatchObject({ code: 'no_selfie' });
    await api.uploadSelfie(new Blob(['x']));
    for (let i = 0; i < 5; i++) await api.selfieStatus('t');
    await expect(api.photos({ scope: 'family', offset: 0, limit: 60, adjust: 0 })).rejects.toMatchObject({ code: 'no_family' });
    await api.uploadSelfie(new Blob(['x']), { member: true });
    for (let i = 0; i < 5; i++) await api.selfieStatus('t');
    expect(await api.family()).toEqual({ count: 1, max: 6 });
    expect((await api.event()).session?.family_count).toBe(1);
    const mine = (await api.photoIds('mine', 0)).ids;
    const family = (await api.photoIds('family', 0)).ids;
    const together = (await api.photoIds('together', 0)).ids;
    expect(family.length).toBeGreaterThan(mine.length);
    expect(together.every((id) => mine.includes(id) && family.includes(id))).toBe(true);
    expect(await api.clearFamily()).toEqual({ count: 0, max: 6 });
  });

  it('puts a collapsed burst where its shown frame sorts', async () => {
    const api = await signedIn();
    // At adjust +2 the guest's list holds frame 43 (rank 12) well above its burst's best frame 41 (rank 29).
    const ids = (await api.photoIds('mine', 2)).ids;
    expect(ids.indexOf(43)).toBeLessThan(ids.indexOf(41));
    const page = await api.photos({ scope: 'mine', offset: 0, limit: 200, adjust: 2 });
    const tile = page.items.find((i) => i.id === 41);
    expect(tile?.similar?.map((x) => x.id)).toContain(43);
    const positions = page.items.map((i) => ids.indexOf(i.id));
    expect(positions).toEqual([...positions].sort((a, b) => a - b));
  });

  it('refuses the family views in the contract order', async () => {
    const off = mockGuestApi({}, { guest_family: false });
    await off.enter({ name: 'Mia', contact: null, password: 'demo' });
    for (const scope of ['family', 'together'] as const) {
      await expect(off.photos({ scope, offset: 0, limit: 10, adjust: 0 })).rejects.toMatchObject({ status: 403, code: 'family_off' });
      await expect(off.photoIds(scope, 0)).rejects.toMatchObject({ status: 403, code: 'family_off' });
    }
    const api = await signedIn();
    for (const scope of ['family', 'together'] as const) {
      await expect(api.photos({ scope, offset: 0, limit: 10, adjust: 0 })).rejects.toMatchObject({ status: 409, code: 'no_selfie' });
      await expect(api.photoIds(scope, 0)).rejects.toMatchObject({ status: 409, code: 'no_selfie' });
    }
    await api.uploadSelfie(new Blob(['x']));
    for (let i = 0; i < 5; i++) await api.selfieStatus('t');
    for (const scope of ['family', 'together'] as const) {
      await expect(api.photos({ scope, offset: 0, limit: 10, adjust: 0 })).rejects.toMatchObject({ status: 409, code: 'no_family' });
    }
  });

  it('Not me takes a photo out of the guest own lists only', async () => {
    const api = await signedIn();
    const [first] = (await api.photoIds('mine', 0)).ids;
    await api.notMe(first, true);
    expect((await api.photoIds('mine', 0)).ids).not.toContain(first);
    await api.notMe(first, false);
    expect((await api.photoIds('mine', 0)).ids).toContain(first);
  });

  it('opens a live link and refuses a dead one', async () => {
    const api = mockGuestApi();
    expect((await api.event(MOCK_LINK)).link_ok).toBe(true);
    expect((await api.event('nope')).link_ok).toBe(false);
    expect((await api.event()).link_ok).toBeUndefined();
    await expect(api.enter({ name: 'Mia', contact: null, password: 'demo', link: 'nope' })).rejects.toMatchObject({
      status: 410,
      code: 'link_gone',
    });
    const linked = await signedIn(MOCK_LINK);
    expect((await linked.event()).session?.link_label).toBe('Photos picked for you');
    expect((await linked.photos({ scope: 'link', offset: 0, limit: 10, adjust: 0 })).items.length).toBeGreaterThan(0);
    await expect((await signedIn()).photos({ scope: 'link', offset: 0, limit: 10, adjust: 0 })).rejects.toMatchObject({ status: 404 });
  });
});

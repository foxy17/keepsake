import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiError, errorText, httpAdminApi } from './api';
import { mockAdminApi } from './mock';

/** Records every request and answers each with `body` as JSON (204 when it is null). */
function recordFetch(body: unknown = {}) {
  const calls: { url: string; method: string; body: unknown }[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string, init?: RequestInit) => {
      calls.push({ url, method: init?.method ?? 'GET', body: init?.body === undefined ? undefined : JSON.parse(String(init.body)) });
      return body === null ? new Response(null, { status: 204 }) : new Response(JSON.stringify(body), { status: 200 });
    }),
  );
  return calls;
}

afterEach(() => vi.unstubAllGlobals());

describe('the Phase 2 admin API', () => {
  it('builds the rows of the Admin HTTP table', async () => {
    const api = httpAdminApi();
    const calls = recordFetch({});
    await api.people(4);
    await api.regroupPeople(4);
    await api.patchPerson(4, 9, { name: null });
    await api.personPhotos(4, 9);
    await api.personPhotos(4, 9, { group: 'with_others', with: [2, 3], mainOnly: true, offset: 60, limit: 30 });
    await api.personPhotos(4, 9, { with: [], mainOnly: false });
    await api.personFaces(4, 9, { offset: 10 });
    await api.mergePeople(4, 1, [2, 3]);
    await api.splitFaces(4, { face_ids: [5], to: 'person', person_id: 7 });
    await api.patchFamily(4, 2, { status: 'accepted' });
    await api.links(4);
    await api.createLink(4, { kind: 'family', target_id: 2 });
    await api.revokeLink(4, 3);
    await api.setUnhidden(4, [8, 9], true);
    expect(calls).toEqual([
      { url: '/admin/api/events/4/people', method: 'GET', body: undefined },
      { url: '/admin/api/events/4/people/regroup', method: 'POST', body: undefined },
      { url: '/admin/api/events/4/people/9', method: 'PATCH', body: { name: null } },
      { url: '/admin/api/events/4/people/9/photos', method: 'GET', body: undefined },
      {
        url: '/admin/api/events/4/people/9/photos?group=with_others&with=2%2C3&main_only=true&offset=60&limit=30',
        method: 'GET',
        body: undefined,
      },
      { url: '/admin/api/events/4/people/9/photos?main_only=false', method: 'GET', body: undefined },
      { url: '/admin/api/events/4/people/9/faces?offset=10', method: 'GET', body: undefined },
      { url: '/admin/api/events/4/people/merge', method: 'POST', body: { into: 1, from: [2, 3] } },
      { url: '/admin/api/events/4/people/split', method: 'POST', body: { face_ids: [5], to: 'person', person_id: 7 } },
      { url: '/admin/api/events/4/families/2', method: 'PATCH', body: { status: 'accepted' } },
      { url: '/admin/api/events/4/links', method: 'GET', body: undefined },
      { url: '/admin/api/events/4/links', method: 'POST', body: { kind: 'family', target_id: 2 } },
      { url: '/admin/api/events/4/links/3/revoke', method: 'POST', body: undefined },
      { url: '/admin/api/events/4/photos/unhide', method: 'POST', body: { photo_ids: [8, 9], unhidden: true } },
    ]);
    expect(api.faceCropUrl(4, 77)).toBe('/admin/api/events/4/faces/77/crop');

    const none = recordFetch(null);
    await expect(api.markDistinct(4, 1, 2)).resolves.toBeUndefined();
    expect(none).toEqual([{ url: '/admin/api/events/4/people/distinct', method: 'POST', body: { a: 1, b: 2 } }]);
  });

  it('has text for the link refusals', () => {
    expect(errorText(new ApiError(409, 'links_off', ''))).toBe('Person links are turned off for this event.');
    expect(errorText(new ApiError(409, 'family_not_accepted', ''))).toBe('Accept this family before sharing it.');
  });
});

describe('the mock admin API', () => {
  it('has people, suggestions, families and a link for event 1', async () => {
    const api = mockAdminApi();
    const list = await api.people(1);
    expect(list.people).toHaveLength(10);
    expect(list.people.filter((p) => p.is_couple).map((p) => p.name)).toEqual(['Asha', 'Rohan']);
    expect(list.people.filter((p) => p.hidden)).toHaveLength(1);
    expect(list.suggestions.length).toBeGreaterThan(0);
    expect(list.families.map((f) => f.status)).toEqual(['suggested', 'accepted', 'dismissed']);
    expect(list.ungrouped_faces).toBeGreaterThan(0);
    for (const p of list.people) expect(p.photo_count).toBeLessThanOrEqual(p.face_count);
    const [link] = await api.links(1);
    expect(link).toMatchObject({ kind: 'person', target_id: 3, label: 'Priya', revoked: false, visits: 2 });
    expect(link.path.startsWith('/e/asha-rohan/?k=')).toBe(true);
    expect((await api.people(2)).people).toEqual([]);
  });

  it('regroups for a little while', async () => {
    const api = mockAdminApi();
    expect((await api.regroupPeople(1)).regrouping).toBe(true);
    let polls = 0;
    while ((await api.people(1)).regrouping) polls++;
    expect(polls).toBeGreaterThan(0);
  });

  it('merges, splits and filters a person photos', async () => {
    const api = mockAdminApi();
    const before = (await api.people(1)).people;
    const five = before.find((p) => p.id === 5)!;
    const six = before.find((p) => p.id === 6)!;
    const merged = await api.mergePeople(1, 5, [6]);
    expect(merged.face_count).toBe(five.face_count + six.face_count);
    const after = await api.people(1);
    expect(after.people.some((p) => p.id === 6)).toBe(false);
    expect(after.suggestions.some((s) => s.a === 6 || s.b === 6)).toBe(false);
    await expect(api.mergePeople(1, 5, [5])).rejects.toMatchObject({ status: 422 });

    const faces = await api.personFaces(1, 5, { limit: 2 });
    const split = await api.splitFaces(1, { face_ids: faces.items.map((f) => f.face_id), to: 'new' });
    const fresh = (await api.personFaces(1, split.person_id!)).items;
    expect(fresh.map((f) => f.face_id)).toEqual(faces.items.map((f) => f.face_id));
    await expect(api.splitFaces(1, { face_ids: [fresh[0].face_id], to: 'person' })).rejects.toMatchObject({ status: 422 });
    expect((await api.splitFaces(1, { face_ids: [fresh[0].face_id], to: 'nobody' })).person_id).toBeNull();

    const all = await api.personPhotos(1, 1, { mainOnly: false, limit: 300 });
    const main = await api.personPhotos(1, 1, { limit: 300 });
    expect(all.total).toBeGreaterThan(main.total);
    const alone = await api.personPhotos(1, 1, { group: 'alone', limit: 300 });
    const withRohan = await api.personPhotos(1, 1, { with: [2], limit: 300 });
    expect(alone.total).toBeLessThan(main.total);
    expect(withRohan.items.some((p) => alone.items.some((a) => a.id === p.id))).toBe(false);
  });

  it('shares people and accepted families only, and only while links are on', async () => {
    const api = mockAdminApi();
    await expect(api.createLink(1, { kind: 'family', target_id: 1 })).rejects.toMatchObject({ code: 'family_not_accepted' });
    const family = await api.createLink(1, { kind: 'family', target_id: 2 });
    expect(family).toMatchObject({ label: 'The Kapoors', visits: 0, revoked: false });
    const person = await api.createLink(1, { kind: 'person', target_id: 5 });
    expect(person.label).toBe('Photos picked for you');
    expect((await api.revokeLink(1, person.id)).revoked).toBe(true);
    const ev = await api.event(1);
    await api.patchEvent(1, { features: { ...ev.features, person_links: false } });
    await expect(api.createLink(1, { kind: 'person', target_id: 1 })).rejects.toMatchObject({ code: 'links_off' });
  });

  it('shows a hidden photo again', async () => {
    const api = mockAdminApi();
    const hidden = (await api.eventPhotos(1, { filter: 'hidden' })).items;
    expect(hidden.length).toBeGreaterThan(0);
    expect(await api.setUnhidden(1, [hidden[0].id, 4], true)).toEqual({ changed: 1 });
    const again = (await api.eventPhotos(1, { filter: 'hidden' })).items[0];
    expect(again).toMatchObject({ id: hidden[0].id, hidden: true, unhidden: true });
    expect(await api.setUnhidden(1, [hidden[0].id], false)).toEqual({ changed: 1 });
    expect((await api.eventPhotos(1, { filter: 'hidden' })).items[0].unhidden).toBeUndefined();
  });
});

import type { EventPublic, GuestSessionInfo, GuestUploads, PhotoItem, PhotoPage, Scope, SelfieStatus } from '@photofinder/shared';
import { ApiError, type GuestApi, LINK_GONE } from './api';
import { isJpegOrPng } from './lib/uploadQueue';

// An in-memory GuestApi for tests and `npm run dev:mock`. The password is `demo`. Uploads are
// open: 50 photos per guest of at most 40 MB, JPEG or PNG (decided by the first bytes, as the
// server does). Bursts collapse ("+N similar"): photos 1 to 60 come in bursts of three every
// ten photos (1-3, 11-13, ...), led by the first frame; the third frame is a hidden shot.
// Guests may add up to 6 family members. `?k=demo-link` (MOCK_LINK) is a live person link
// labelled "Photos picked for you"; any other token is dead. A guest who is already in takes the
// link with `attachLink`. A photo named `disk-full.jpg` (MOCK_DISK_FULL) is refused as if the
// server's disk were nearly full.

const PHOTO_COUNT = 150;
const MOCK_PASSWORD = 'demo';
const UPLOAD_LIMIT = 50;
const UPLOAD_MAX_BYTES = 40 * 1024 * 1024;
const FAMILY_MAX = 6;
export const MOCK_LINK = 'demo-link';
const LINK_LABEL = 'Photos picked for you';
export const MOCK_DISK_FULL = 'disk-full.jpg';

const PALETTES: [string, string, string][] = [
  ['#f6dcc4', '#c4785e', '#8e4b3a'],
  ['#fbe7c9', '#dd9d68', '#a15f37'],
  ['#ecdcd4', '#a77474', '#6e4545'],
  ['#dce6dd', '#7f9e8c', '#4d6b5a'],
  ['#f2e3d3', '#b38d72', '#76573f'],
  ['#e1e4f0', '#8e92b8', '#585c85'],
  ['#f7e8bd', '#d29e4f', '#93652a'],
  ['#ecd8e4', '#ad7393', '#764863'],
];

function dims(id: number): { w: number; h: number } {
  return id % 3 === 0 ? { w: 1000, h: 1500 } : { w: 1500, h: 1000 };
}

function svgUrl(svg: string): string {
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

function person(x: number, base: number, s: number, fill: string): string {
  const head = s * 0.16;
  return (
    `<circle cx="${x}" cy="${base - s * 0.78}" r="${head}" fill="${fill}"/>` +
    `<rect x="${x - s * 0.24}" y="${base - s * 0.58}" width="${s * 0.48}" height="${s * 0.62}" rx="${s * 0.2}" fill="${fill}"/>`
  );
}

function photoSvg(id: number, scale: number): string {
  const { w, h } = dims(id);
  const [light, mid, dark] = PALETTES[id % PALETTES.length];
  const people = 1 + (id % 3);
  const s = Math.min(w, h) * 0.5;
  let figures = '';
  for (let i = 0; i < people; i++) {
    figures += person(w * ((i + 1) / (people + 1)) + ((id * 13) % 40) - 20, h * 0.98, s, dark);
  }
  const sunX = (w * (((id * 7) % 10) + 1)) / 12;
  return svgUrl(
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}" width="${Math.round(w * scale)}" height="${Math.round(h * scale)}">` +
      `<defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="${light}"/><stop offset="1" stop-color="${mid}"/></linearGradient></defs>` +
      `<rect width="${w}" height="${h}" fill="url(#g)"/>` +
      `<circle cx="${sunX}" cy="${h * 0.28}" r="${Math.min(w, h) * 0.14}" fill="#fff" opacity=".45"/>` +
      `<path d="M0 ${h * 0.7} Q ${w * 0.35} ${h * 0.55} ${w} ${h * 0.68} V ${h} H 0 Z" fill="${dark}" opacity=".25"/>` +
      figures +
      `<text x="${w * 0.04}" y="${h * 0.08}" font-family="system-ui,sans-serif" font-size="${Math.min(w, h) * 0.06}" fill="#fff" opacity=".85">${id}</text>` +
      `</svg>`,
  );
}

function coverSvg(): string {
  const w = 1600;
  const h = 1000;
  return svgUrl(
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}" width="${w}" height="${h}">` +
      `<defs><linearGradient id="c" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#f4d9c2"/><stop offset=".55" stop-color="#d79a7c"/><stop offset="1" stop-color="#8c4f45"/></linearGradient></defs>` +
      `<rect width="${w}" height="${h}" fill="url(#c)"/>` +
      `<circle cx="1180" cy="330" r="190" fill="#fff" opacity=".35"/>` +
      `<path d="M0 760 Q 520 600 ${w} 720 V ${h} H 0 Z" fill="#6f3a33" opacity=".35"/>` +
      person(700, 980, 560, '#5b2f2a') +
      person(900, 980, 600, '#4a2622') +
      `</svg>`,
  );
}

// Pseudo-random but stable ranking: "your photos" are the best-ranked ids.
const RANKED = Array.from({ length: PHOTO_COUNT }, (_, i) => i + 1).sort(
  (a, b) => ((a * 7919) % 151) - ((b * 7919) % 151),
);

function mineIds(adjust: number): number[] {
  return RANKED.slice(0, 24 + 8 * Math.max(-2, Math.min(2, adjust)));
}

function allIds(): number[] {
  return RANKED.slice().sort((a, b) => a - b);
}

function item(id: number, score: number | null): PhotoItem {
  const { w, h } = dims(id);
  return { id, width: w, height: h, score };
}

/** The first photo of id's burst, or null when it is in none. */
function burstOf(id: number): number | null {
  return id <= 60 && (id - 1) % 10 < 3 ? id - ((id - 1) % 10) : null;
}

function isHiddenShot(id: number): boolean {
  return burstOf(id) !== null && (id - 1) % 10 === 2;
}

/** Photos of the guest's family members: a stable set of 30 that overlaps the guest's own. */
function familyIds(adjust: number): number[] {
  return RANKED.slice(12, 42 + 4 * Math.max(-2, Math.min(2, adjust)));
}

/** The link's photos, by id. */
function linkIds(): number[] {
  return allIds().filter((id) => id % 4 === 1);
}

/**
 * The guest lists' cleanup, as the server does it. Hidden shots leave lists that are not the
 * guest's own (with `showHidden` they stay, marked), but a burst never disappears whole. The
 * remaining frames of a burst become one tile led by its best frame (here the burst's first
 * photo) or else the first listed; `similar` holds the rest in list order. A tile sits where its
 * lead sorts in the list.
 */
function collapse(ids: number[], score: (id: number) => number | null, mode: EventPublic['cleanup'], own: boolean, showHidden: boolean, ungrouped: boolean, best: boolean) {
  const hiding = mode === 'collapse_hide' && !own;
  const hidden = new Set(
    hiding
      ? ids.filter((id) => isHiddenShot(id) && ids.some((o) => burstOf(o) === burstOf(id) && !isHiddenShot(o)))
      : [],
  );
  const rows = !best && showHidden ? ids : ids.filter((id) => !hidden.has(id));
  const collapsing = best || (!ungrouped && mode !== undefined && mode !== 'off');
  const groups: number[][] = [];
  const groupOf = new Map<number, number[]>();
  for (const id of rows) {
    const burst = collapsing ? burstOf(id) : null;
    const group = burst === null ? undefined : groupOf.get(burst);
    if (group) {
      group.push(id);
      continue;
    }
    const fresh = [id];
    groups.push(fresh);
    if (burst !== null) groupOf.set(burst, fresh);
  }
  const toItem = (id: number) => {
    const it = item(id, score(id));
    if (hidden.has(id)) it.hidden = true;
    return it;
  };
  const position = new Map(ids.map((id, i) => [id, i]));
  const tiles = groups
    .map((group) => {
      const lead = group.find((id) => id === burstOf(id)) ?? group[0];
      const tile = toItem(lead);
      const rest = group.filter((id) => id !== lead);
      if (!best && rest.length > 0) tile.similar = rest.map(toItem);
      return tile;
    })
    .sort((a, b) => position.get(a.id)! - position.get(b.id)!);
  if (best) return { tiles, hiddenCount: 0, allCount: tiles.length };
  return { tiles, hiddenCount: hidden.size, allCount: ids.length };
}

const delay = (ms: number) =>
  import.meta.env.MODE === 'test' ? Promise.resolve() : new Promise<void>((r) => setTimeout(r, ms));

/** `settings` changes the mock event (for example `cleanup` or `guest_family`); `overrides` replace methods. */
export function mockGuestApi(overrides: Partial<GuestApi> = {}, settings: Partial<EventPublic> = {}): GuestApi {
  let session: GuestSessionInfo | null = null;
  let polls = 0;
  let uploadsUsed = 0;
  let nextUploadId = 1;
  let familyCount = 0;
  /** The selfie being searched is of a family member. */
  let addingMember = false;
  let viaLink = false;
  const notMe = new Set<number>();

  const event: EventPublic = {
    slug: 'demo',
    name: 'Asha & Rohan',
    has_cover: true,
    status: 'open',
    entry_fields: { phone: 'hidden', email: 'hidden' },
    theme: 'ledger',
    allow_all_photos: true,
    download_mode: 'originals',
    session: null,
    uploads_open: true,
    guest_family: true,
    cleanup: 'collapse',
    ...settings,
  };
  const uploadsInfo = (): GuestUploads => ({
    open: event.uploads_open === true,
    used: uploadsUsed,
    limit: UPLOAD_LIMIT,
    max_bytes: UPLOAD_MAX_BYTES,
  });

  const own = (scope: Scope) => scope === 'mine' || scope === 'family' || scope === 'together';
  /** Every frame of a list, in list order (before cleanup). */
  const listIds = (scope: Scope, adjust: number): number[] => {
    switch (scope) {
      case 'family_album':
      case 'highlights':
        return [];
      case 'all':
        return allIds();
      case 'link':
        if (!viaLink) throw new ApiError(404, 'not_found', 'Not found.');
        return linkIds();
      case 'mine':
        return mineIds(adjust).filter((id) => !notMe.has(id));
      case 'family':
      case 'together': {
        if (!event.guest_family) throw new ApiError(403, 'family_off', 'Adding family members is turned off for this album.');
        if (!session?.has_selfie) throw new ApiError(409, 'no_selfie', 'Take a selfie to find your photos.');
        if (familyCount === 0) throw new ApiError(409, 'no_family', 'Add a family member first.');
        const mine = mineIds(adjust);
        const family = familyIds(adjust);
        const ids = scope === 'family' ? [...new Set([...mine, ...family])] : mine.filter((id) => family.includes(id));
        return ids.filter((id) => !notMe.has(id));
      }
    }
  };
  const score = (scope: Scope, ids: number[]) => (id: number) => (own(scope) ? 0.8 - ids.indexOf(id) * 0.005 : null);

  const base: GuestApi = {
    async event(linkToken) {
      await delay(250);
      return { ...event, session, ...(linkToken !== undefined ? { link_ok: linkToken === MOCK_LINK } : {}) };
    },
    async enter(req) {
      await delay(500);
      if (!req.name.trim()) throw new ApiError(422, 'name_required', 'name required');
      if (req.password !== MOCK_PASSWORD) throw new ApiError(401, 'wrong_password', 'wrong password');
      if (req.link != null && req.link !== MOCK_LINK) throw new ApiError(410, 'link_gone', LINK_GONE);
      viaLink = req.link === MOCK_LINK;
      familyCount = 0;
      notMe.clear();
      session = { name: req.name.trim(), has_selfie: false, ...(viaLink ? { link_label: LINK_LABEL } : {}) };
      return session;
    },
    async attachLink(token) {
      await delay(200);
      if (!session) throw new ApiError(401, 'unauthorized', 'Please sign in again.');
      if (token !== MOCK_LINK) throw new ApiError(410, 'link_gone', LINK_GONE);
      viaLink = true;
      session = { ...session, link_label: LINK_LABEL };
      return session;
    },
    async uploadSelfie(_jpeg, opts = {}) {
      await delay(400);
      if (opts.member) {
        if (!event.guest_family) throw new ApiError(403, 'family_off', 'Adding family members is turned off for this album.');
        if (!session?.has_selfie) throw new ApiError(409, 'no_selfie', 'Take a selfie to find your photos.');
        if (familyCount >= FAMILY_MAX) throw new ApiError(409, 'family_full', 'You have added as many family members as this album allows.');
      }
      addingMember = opts.member === true;
      polls = 0;
      return { ticket: `mock-${Date.now()}` };
    },
    async selfieStatus(): Promise<SelfieStatus> {
      await delay(100);
      polls += 1;
      if (polls <= 3) return { state: 'queued', position: 4 - polls };
      if (polls === 4) return { state: 'processing' };
      if (polls === 5 && addingMember) {
        familyCount++;
        if (session) session = { ...session, family_count: familyCount };
        return { state: 'done', match_count: familyIds(0).length };
      }
      if (polls === 5 && session) session = { ...session, has_selfie: true };
      return { state: 'done', match_count: addingMember ? familyIds(0).length : mineIds(0).length };
    },
    async photos({ scope, offset, limit, adjust, showHidden = false, ungrouped = false, best = false }): Promise<PhotoPage> {
      await delay(300);
      const ids = listIds(scope, adjust);
      const { tiles, hiddenCount, allCount } = collapse(ids, score(scope, ids), event.cleanup, own(scope), showHidden, ungrouped, best);
      const slice = tiles.slice(offset, offset + limit);
      const end = offset + slice.length;
      const page: PhotoPage = { items: slice, total: tiles.length, next_offset: end < tiles.length ? end : null };
      if (event.cleanup !== undefined && event.cleanup !== 'off') Object.assign(page, { hidden_count: hiddenCount, all_count: allCount });
      return page;
    },
    async photoIds(scope, adjust, showHidden = false, ungrouped = false, best = false) {
      await delay(200);
      const ids = listIds(scope, adjust);
      if (!best && own(scope)) return { ids };
      return { ids: collapse(ids, () => null, event.cleanup, own(scope), showHidden, ungrouped, best).tiles.map((t) => t.id) };
    },
    async family() {
      await delay(100);
      return { count: familyCount, max: FAMILY_MAX };
    },
    async clearFamily() {
      await delay(100);
      familyCount = 0;
      if (session) session = { ...session, family_count: 0 };
      return { count: 0, max: FAMILY_MAX };
    },
    async notMe(photoId, value) {
      await delay(100);
      if (value) notMe.add(photoId);
      else notMe.delete(photoId);
    },
    async heartbeat() {
      return null;
    },
    thumbUrl: (id) => photoSvg(id, 0.26),
    previewUrl: (id) => photoSvg(id, 1),
    downloadUrl: (id) => photoSvg(id, 1),
    zipUrl: () => 'about:blank#mock-zip',
    coverUrl: () => coverSvg(),
    async uploads() {
      await delay(150);
      return uploadsInfo();
    },
    async uploadPhoto(file, name, opts = {}) {
      const { signal, onProgress } = opts;
      if (!event.uploads_open) throw new ApiError(403, 'uploads_off', 'Adding photos is turned off for this album.');
      if (uploadsUsed >= UPLOAD_LIMIT) throw new ApiError(409, 'upload_limit', 'You have added as many photos as this album allows.');
      if (name === MOCK_DISK_FULL) throw new ApiError(503, 'storage_full', 'There is no room for more photos right now.');
      if (file.size > UPLOAD_MAX_BYTES) throw new ApiError(413, 'too_large', 'This photo is too large.');
      if (!(await isJpegOrPng(file))) {
        throw new ApiError(415, 'unsupported_type', 'Only JPEG and PNG photos can be added.');
      }
      // Four progress steps, a quarter of the file each.
      for (let step = 1; step <= 4; step++) {
        if (signal?.aborted) throw new ApiError(0, 'aborted', '');
        await delay(200);
        onProgress?.(Math.round((file.size * step) / 4), file.size);
      }
      if (signal?.aborted) throw new ApiError(0, 'aborted', '');
      uploadsUsed++;
      return { id: nextUploadId++, used: uploadsUsed, limit: UPLOAD_LIMIT };
    },
  };

  return { ...base, ...overrides };
}

import type { EventPublic, GuestSessionInfo, GuestUploads, PhotoItem, SelfieStatus } from '@photofinder/shared';
import { ApiError, type GuestApi } from './api';

// An in-memory GuestApi for tests and `npm run dev:mock`. The password is `demo`. Uploads are
// open: 50 photos per guest of at most 40 MB, JPEG or PNG (decided by the blob's type here).

const PHOTO_COUNT = 150;
const MOCK_PASSWORD = 'demo';
const UPLOAD_LIMIT = 50;
const UPLOAD_MAX_BYTES = 40 * 1024 * 1024;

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

const delay = (ms: number) =>
  import.meta.env.MODE === 'test' ? Promise.resolve() : new Promise<void>((r) => setTimeout(r, ms));

export function mockGuestApi(overrides: Partial<GuestApi> = {}): GuestApi {
  let session: GuestSessionInfo | null = null;
  let polls = 0;
  let uploadsUsed = 0;
  let nextUploadId = 1;

  const event: EventPublic = {
    slug: 'demo',
    name: 'Asha & Rohan',
    has_cover: true,
    status: 'open',
    require_contact: false,
    theme: 'ledger',
    allow_all_photos: true,
    download_mode: 'originals',
    session: null,
    uploads_open: true,
  };
  const uploadsInfo = (): GuestUploads => ({
    open: event.uploads_open === true,
    used: uploadsUsed,
    limit: UPLOAD_LIMIT,
    max_bytes: UPLOAD_MAX_BYTES,
  });

  const base: GuestApi = {
    async event() {
      await delay(250);
      return { ...event, session };
    },
    async enter(req) {
      await delay(500);
      if (!req.name.trim()) throw new ApiError(422, 'name_required', 'name required');
      if (req.password !== MOCK_PASSWORD) throw new ApiError(401, 'wrong_password', 'wrong password');
      session = { name: req.name.trim(), has_selfie: false };
      return session;
    },
    async uploadSelfie() {
      await delay(400);
      polls = 0;
      return { ticket: `mock-${Date.now()}` };
    },
    async selfieStatus(): Promise<SelfieStatus> {
      await delay(100);
      polls += 1;
      if (polls <= 3) return { state: 'queued', position: 4 - polls };
      if (polls === 4) return { state: 'processing' };
      if (session) session = { ...session, has_selfie: true };
      return { state: 'done', match_count: mineIds(0).length };
    },
    async photos({ scope, offset, limit, adjust }) {
      await delay(300);
      const ids = scope === 'mine' ? mineIds(adjust) : allIds();
      const slice = ids.slice(offset, offset + limit);
      const end = offset + slice.length;
      return {
        items: slice.map((id, i) => item(id, scope === 'mine' ? 0.8 - (offset + i) * 0.005 : null)),
        total: ids.length,
        next_offset: end < ids.length ? end : null,
      };
    },
    async photoIds(scope, adjust) {
      await delay(200);
      return { ids: scope === 'mine' ? mineIds(adjust) : allIds() };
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
    async uploadPhoto(file, _name, opts = {}) {
      const { signal, onProgress } = opts;
      if (!event.uploads_open) throw new ApiError(403, 'uploads_off', 'Adding photos is turned off for this album.');
      if (uploadsUsed >= UPLOAD_LIMIT) throw new ApiError(409, 'upload_limit', 'You have added as many photos as this album allows.');
      if (file.size > UPLOAD_MAX_BYTES) throw new ApiError(413, 'too_large', 'This photo is too large.');
      if (file.type !== 'image/jpeg' && file.type !== 'image/png') {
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

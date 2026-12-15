import { appendFileSync, cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { type Browser, type BrowserContext, type Page, type Request, expect, test } from '@playwright/test';

// Phase 2 in one story: people, person and family links, family views, "Not me" and cleanup,
// on an event of its own ("Phase two", a temp copy of the sample folder). It runs after
// smoke.spec.ts and suite-phase1.spec.ts and never changes their events; alone, it sets the
// admin password itself.
//
// Every condition a flow depends on is seeded, so each flow has one expected result:
// - `00-burst/`: three byte-identical copies of one photo 1 s apart (a burst of 3; the folder
//   name sorts first, so its tile is the first in All photos);
// - `family/`: two photos that each put Tony Blair and Gerhard Schroeder side by side (a family
//   suggestion once George W Bush and Colin Powell are marked as the couple);
// - `blurred/`: one heavily blurred copy of a sample photo (hidden under "Collapse and hide").
test.describe.configure({ mode: 'serial' });

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..', '..', '..');
const assets = process.env.PF_ASSETS_DIR ? resolve(process.env.PF_ASSETS_DIR) : join(root, 'assets');
const SAMPLE_PHOTOS = join(assets, 'sample-event', 'photos');
const SELFIES = join(assets, 'sample-event', 'selfies');

const ADMIN = 'http://127.0.0.1:8480';
const GUEST = 'http://127.0.0.1:8481';
const ADMIN_PASSWORD = 'smoke-admin-1';
const EVENT_NAME = 'Phase two';
const SLUG = 'phase-two';
const EVENT_PASSWORD = 'phase-two-pw';
const API = `/e/${SLUG}/api`;

const BURST_DIR = '00-burst';
const BURST_SOURCE = 'George_W_Bush_0002.jpg';
const FAMILY_DIR = 'family';
const FAMILY_PAIRS: [string, string][] = [
  ['Tony_Blair_0002.jpg', 'Gerhard_Schroeder_0002.jpg'],
  ['Tony_Blair_0003.jpg', 'Gerhard_Schroeder_0003.jpg'],
];
const BLURRED_DIR = 'blurred';
const BLURRED_SOURCE = 'Ariel_Sharon_0004.jpg';
const BLURRED = `${BLURRED_DIR}/${BLURRED_SOURCE}`;
/** The sample event's photos, the burst trio, the two family photos and the blurred copy. */
const PHOTO_TOTAL = 293 + 3 + 2 + 1;

let adminCtx: BrowserContext;
let guestCtx: BrowserContext;
let admin: Page;
let guest: Page;
let eventId = 0;
let photoDir = '';
/** The sample people (LFW names) and the person each became, once indexing has grouped them. */
let who: Map<string, number> = new Map();

test.beforeAll(async ({ browser }) => {
  photoDir = mkdtempSync(join(tmpdir(), 'pf-phase2-photos-'));
  // File times kept: file-time photos form bursts only as near copies (the Strict dHash limit).
  cpSync(SAMPLE_PHOTOS, photoDir, { recursive: true, preserveTimestamps: true });

  mkdirSync(join(photoDir, BURST_DIR));
  const burstAt = new Date(2021, 5, 5, 14, 0, 0).getTime() / 1000;
  for (let i = 0; i < 3; i++) {
    const file = join(photoDir, BURST_DIR, `frame-${i + 1}.jpg`);
    cpSync(join(SAMPLE_PHOTOS, BURST_SOURCE), file);
    utimesSync(file, burstAt + i, burstAt + i);
  }

  adminCtx = await browser.newContext({ viewport: { width: 1280, height: 800 }, baseURL: ADMIN, locale: 'en-US' });
  guestCtx = await browser.newContext({ viewport: { width: 1280, height: 800 }, baseURL: GUEST, locale: 'en-US' });
  admin = await adminCtx.newPage();
  guest = await guestCtx.newPage();

  // The family photos and the blurred copy are drawn by the browser (no image library here).
  const scratch = await adminCtx.newPage();
  try {
    mkdirSync(join(photoDir, FAMILY_DIR));
    for (const [i, pair] of FAMILY_PAIRS.entries()) {
      const file = join(photoDir, FAMILY_DIR, `together-${i + 1}.jpg`);
      writeFileSync(file, await drawJpeg(scratch, pair.map((f) => join(SAMPLE_PHOTOS, f))));
      // Months apart from each other and from every other photo.
      const at = new Date(2020, i * 3, 1, 12, 0, 0).getTime() / 1000;
      utimesSync(file, at, at);
    }
    mkdirSync(join(photoDir, BLURRED_DIR));
    const blurred = join(photoDir, BLURRED);
    writeFileSync(blurred, await drawJpeg(scratch, [join(SAMPLE_PHOTOS, BLURRED_SOURCE)], 5));
    const at = new Date(2019, 0, 1, 12, 0, 0).getTime() / 1000;
    utimesSync(blurred, at, at);
  } finally {
    await scratch.close();
  }
});

test.afterAll(async () => {
  await adminCtx?.close();
  await guestCtx?.close();
  if (photoDir) rmSync(photoDir, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
});

/** The photos side by side as one JPEG, optionally blurred by `blurPx`. */
async function drawJpeg(page: Page, files: string[], blurPx = 0): Promise<Buffer> {
  const sources = files.map((f) => `data:image/jpeg;base64,${readFileSync(f).toString('base64')}`);
  const url = await page.evaluate(
    async ({ sources, blurPx }) => {
      const images = await Promise.all(
        sources.map(
          (src) =>
            new Promise<HTMLImageElement>((done, fail) => {
              const img = new Image();
              img.onload = () => done(img);
              img.onerror = () => fail(new Error('image did not load'));
              img.src = src;
            }),
        ),
      );
      const canvas = document.createElement('canvas');
      canvas.width = images.reduce((w, img) => w + img.naturalWidth, 0);
      canvas.height = Math.max(...images.map((img) => img.naturalHeight));
      const ctx = canvas.getContext('2d')!;
      ctx.fillStyle = '#808080';
      ctx.fillRect(0, 0, canvas.width, canvas.height);
      if (blurPx > 0) ctx.filter = `blur(${blurPx}px)`;
      let x = 0;
      for (const img of images) {
        ctx.drawImage(img, x, 0);
        x += img.naturalWidth;
      }
      return canvas.toDataURL('image/jpeg', 0.92);
    },
    { sources, blurPx },
  );
  return Buffer.from(url.slice(url.indexOf(',') + 1), 'base64');
}

const tiles = (page: Page) => page.getByTestId('photo-tile');
const tileOf = (page: Page, id: number) => page.locator(`[data-testid="photo-tile"][data-photo-id="${id}"]`);
const isBatchRequest = (url: string) => url.includes('/api/thumbs?ids=');
/** An address that names people, faces or face crops. */
const isPeopleRequest = (url: string) => /\/(people|faces|crop)(\/|\?|$)/i.test(new URL(url).pathname + new URL(url).search);

async function gridSettled(page: Page) {
  await expect(page.locator('.grid[aria-busy="true"]')).toHaveCount(0);
  await expect(page.locator('.is-refreshing')).toHaveCount(0);
}

/** The number in the guest's "<n> photos" line. */
async function photoCount(page: Page): Promise<number> {
  await expect(page.getByTestId('photo-count')).toHaveText(/^\d+ photos?$/);
  return Number((await page.getByTestId('photo-count').textContent())!.match(/\d+/)![0]);
}

/** Runs a guest action that loads `scope` from the top, waits for that answer and the grid. */
async function loadsList(page: Page, scope: string, action: () => Promise<void>) {
  const answered = page.waitForResponse((r) => {
    const u = new URL(r.url());
    return u.pathname.endsWith('/api/photos') && u.searchParams.get('scope') === scope && u.searchParams.get('offset') === '0';
  });
  await action();
  expect((await answered).ok()).toBe(true);
  await gridSettled(page);
}

/** Records the URL of every request the page makes, until `stop` is called. */
function recordRequests(page: Page | BrowserContext): { urls: string[]; stop(): void } {
  const urls: string[] = [];
  const add = (r: Request) => void urls.push(r.url());
  page.on('request', add);
  return { urls, stop: () => page.off('request', add) };
}

/** The entry names of a zip, from its central directory (no zip library needed). */
function zipNames(zip: Buffer): string[] {
  const eocd = zip.lastIndexOf(Buffer.from([0x50, 0x4b, 0x05, 0x06]));
  expect(eocd, 'end of central directory record').toBeGreaterThan(0);
  const total = zip.readUInt16LE(eocd + 10);
  let at = zip.readUInt32LE(eocd + 16);
  const names: string[] = [];
  while (zip.readUInt32LE(at) === 0x02014b50) {
    const nameLen = zip.readUInt16LE(at + 28);
    names.push(zip.subarray(at + 46, at + 46 + nameLen).toString('utf8'));
    at += 46 + nameLen + zip.readUInt16LE(at + 30) + zip.readUInt16LE(at + 32);
  }
  expect(names.length, 'central records match the EOCD count').toBe(total);
  return names;
}

// ------------------------------------------------------------------ the dashboard's API

interface Person {
  id: number;
  name: string | null;
  photo_count: number;
  face_count: number;
  hidden: boolean;
  is_couple: boolean;
  pinned: boolean;
  cover_face_id: number | null;
}
interface Family {
  id: number;
  name: string | null;
  status: 'suggested' | 'accepted' | 'dismissed';
  person_ids: number[];
}
interface PeopleList {
  people: Person[];
  families: Family[];
  regrouping: boolean;
}
interface Listed {
  id: number;
  rel_path: string;
  burst_id?: number | null;
  hidden?: boolean;
}

async function adminJson<T>(path: string): Promise<T> {
  const res = await admin.request.get(`/admin/api/events/${eventId}${path}`);
  expect(res.ok(), `${path}: ${res.status()}`).toBe(true);
  return res.json();
}

const peopleList = () => adminJson<PeopleList>('/people');

/** The people once no regroup is running (and, when asked, once there are at least `min`). */
async function settledPeople(min = 0): Promise<PeopleList> {
  let list: PeopleList | null = null;
  await expect
    .poll(
      async () => {
        list = await peopleList();
        return !list.regrouping && list.people.length >= min;
      },
      { timeout: 120_000, intervals: [500, 1_000, 2_000] },
    )
    .toBe(true);
  return list!;
}

/** A person's photos (all of them, or only those where they are a main subject). */
async function personPhotos(pid: number, mainOnly = false): Promise<Listed[]> {
  const all: Listed[] = [];
  let offset: number | null = 0;
  while (offset !== null) {
    const page: { items: Listed[]; next_offset?: number | null } = await adminJson(
      `/people/${pid}/photos?main_only=${mainOnly}&offset=${offset}&limit=200`,
    );
    all.push(...page.items);
    offset = page.next_offset ?? null;
  }
  return all;
}

async function personFaceIds(pid: number): Promise<number[]> {
  const page: { items: { face_id: number }[] } = await adminJson(`/people/${pid}/faces?offset=0&limit=200`);
  return page.items.map((f) => f.face_id);
}

/** Every photo of the event in the given filter, through every page. */
async function adminPhotos(filter: string): Promise<Listed[]> {
  const all: Listed[] = [];
  let offset: number | null = 0;
  while (offset !== null) {
    const page: { items: Listed[]; next_offset?: number | null } = await adminJson(
      `/photos?filter=${filter}&offset=${offset}&limit=200`,
    );
    all.push(...page.items);
    offset = page.next_offset ?? null;
  }
  return all;
}

/** The LFW name a sample photo's file is named after (`Tony_Blair_0002.jpg` is Tony_Blair). */
const lfwName = (relPath: string) => basename(relPath).match(/^(.+)_\d{4}\.jpg$/)?.[1] ?? null;

/** The LFW names in a person's photos, with how many photos each. */
async function namesOf(pid: number): Promise<Map<string, number>> {
  const counts = new Map<string, number>();
  for (const p of await personPhotos(pid)) {
    const name = lfwName(p.rel_path);
    if (name) counts.set(name, (counts.get(name) ?? 0) + 1);
  }
  return counts;
}

/** The person each sample person became: the one holding most of their photos, at least 12 of 24. */
async function identify(people: Person[]): Promise<Map<string, number>> {
  const best = new Map<string, { pid: number; n: number }>();
  for (const p of people) {
    for (const [name, n] of await namesOf(p.id)) {
      if (n > (best.get(name)?.n ?? 0)) best.set(name, { pid: p.id, n });
    }
  }
  const out = new Map<string, number>();
  for (const [name, { pid, n }] of best) if (n >= 12) out.set(name, pid);
  return out;
}

function personOf(name: string): number {
  const pid = who.get(name);
  expect(pid, `the sample person ${name} became a person`).toBeDefined();
  return pid!;
}

async function patchPerson(pid: number, patch: Record<string, unknown>) {
  const res = await admin.request.patch(`/admin/api/events/${eventId}/people/${pid}`, { data: patch });
  expect(res.ok(), await res.text()).toBe(true);
}

// ------------------------------------------------------------------ the dashboard's pages

/** The event's page in the dashboard, freshly loaded (a hash-only `goto` would keep the old data). */
async function openEvent(page = admin) {
  await page.goto(`/admin/#/events/${eventId}`);
  await page.reload();
  await expect(page.getByTestId('tab-indexing')).toBeVisible();
}

async function peopleTab() {
  await openEvent();
  await admin.getByTestId('tab-people').click();
  await expect(admin.getByTestId('people-grid')).toBeVisible();
}

/** Opens a person's page from the People tab. */
async function openPerson(pid: number) {
  await peopleTab();
  await admin.locator(`[data-testid="person-card"][data-person-id="${pid}"]`).click();
  await expect(admin.getByTestId('person-name')).toBeVisible();
}

/** Runs a settings change and waits for the server's answer and the note beside the control. */
async function saved(change: () => Promise<void>) {
  const patch = admin.waitForResponse((r) => r.request().method() === 'PATCH' && r.url().includes('/admin/api/events/'));
  await change();
  expect((await patch).ok()).toBe(true);
  await expect(admin.getByTestId('setting-saved')).toHaveText(/^(?!Not saved).+\.$/);
}

/** Creates a share link in `scope` (a person page, or a family card) and returns its path. */
async function createLink(scope: ReturnType<Page['locator']>): Promise<string> {
  const created = admin.waitForResponse((r) => r.request().method() === 'POST' && /\/links$/.test(new URL(r.url()).pathname));
  await scope.getByTestId('link-create').click();
  expect((await created).ok()).toBe(true);
  const address = scope.getByTestId('link-address').last();
  await expect(address).toHaveText(new RegExp(`^/e/${SLUG}/\\?k=[\\w-]+$`));
  return (await address.textContent())!;
}

// ------------------------------------------------------------------ guests

/** A new browser on the guest port that enters through `path` with the password only. */
async function enterThroughLink(browser: Browser, path: string, name: string): Promise<{ ctx: BrowserContext; page: Page }> {
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 }, baseURL: GUEST, locale: 'en-US' });
  const page = await ctx.newPage();
  await page.goto(path);
  await page.getByTestId('enter-name').fill(name);
  await page.getByTestId('enter-password').fill(EVENT_PASSWORD);
  await page.getByTestId('enter-submit').click();
  await expect(page.getByTestId('tab-link')).toHaveAttribute('aria-selected', 'true', { timeout: 30_000 });
  await gridSettled(page);
  return { ctx, page };
}

/** The ids `scope` lists for the guest of `page` (each tile's shown frame in `all` and `link`). */
async function guestIds(page: Page, scope: string, showHidden = false): Promise<number[]> {
  const res = await page.request.get(`${API}/photo-ids?scope=${scope}&adjust=0${showHidden ? '&show_hidden=true' : ''}`);
  expect(res.ok(), `${scope}: ${res.status()}`).toBe(true);
  return (await res.json()).ids;
}

/** The guest's All photos, freshly loaded. */
async function guestAll() {
  await guest.reload();
  await expect(guest.getByTestId('tab-all')).toBeVisible();
  await loadsList(guest, 'all', () => guest.getByTestId('tab-all').click());
}

/** The guest's own photos in the view `who` (Me, My family, All of us together). */
async function guestWho(view: 'mine' | 'family' | 'together') {
  const button = guest.getByTestId(`who-${view}`);
  if ((await button.getAttribute('aria-pressed')) !== 'true') await loadsList(guest, view, () => button.click());
  await expect(button).toHaveAttribute('aria-pressed', 'true');
  await gridSettled(guest);
}

test('phase two: the event is indexed and its people are grouped', async () => {
  test.setTimeout(15 * 60_000);
  const state = await (await admin.request.get('/admin/api/state')).json();
  if (state.needs_setup) {
    expect((await admin.request.post('/admin/api/setup', { data: { password: ADMIN_PASSWORD } })).ok()).toBe(true);
  } else if (!state.authenticated) {
    expect((await admin.request.post('/admin/api/login', { data: { password: ADMIN_PASSWORD } })).ok()).toBe(true);
  }

  await admin.goto('/admin/#/events');
  const create = admin.getByTestId('new-event');
  await expect(create.or(admin.getByTestId('event-create-name').filter({ visible: true }))).toBeVisible();
  if (await create.isVisible()) await create.click();
  await admin.getByTestId('event-create-name').fill(EVENT_NAME);
  await admin.getByTestId('event-create-folder').fill(photoDir);
  await admin.getByTestId('event-create-password').fill(EVENT_PASSWORD);
  await admin.getByTestId('event-create-submit').click();
  await expect(admin.getByTestId('event-create-error')).toHaveCount(0);
  const card = admin.getByTestId('event-card').filter({ hasText: EVENT_NAME });
  await expect(card).toContainText(`/e/${SLUG}/`);
  eventId = Number(await card.getAttribute('data-event-id'));
  await card.click();
  await expect(admin.getByRole('heading', { name: EVENT_NAME, exact: true })).toBeVisible();

  await expect(admin.getByTestId('index-start')).toBeEnabled({ timeout: 120_000 });
  await admin.getByTestId('index-start').click();
  const status = admin.getByTestId('index-status');
  await expect(status).toContainText('Done', { timeout: 12 * 60_000 });
  await expect(status).toContainText(`${PHOTO_TOTAL} photos`);

  const list = await settledPeople(5);
  who = await identify(list.people);
  const found = [...who.entries()].map(([name, pid]) => `${name}=${pid}`).join(', ');
  console.log(`Phase two: ${list.people.length} people, ${list.families.length} families before any correction; ${found}`);
  test.info().annotations.push({ type: 'people', description: `${list.people.length} people, ${list.families.length} families; ${found}` });
  for (const name of [
    'George_W_Bush',
    'Colin_Powell',
    'Tony_Blair',
    'Gerhard_Schroeder',
    'Donald_Rumsfeld',
    'Hugo_Chavez',
    'Ariel_Sharon',
    'Serena_Williams',
  ]) {
    personOf(name);
  }
  // Eight sample people, eight different people.
  expect(new Set(who.values()).size).toBe(8);

  // The burst trio is one burst of three.
  const trio = (await adminPhotos('in_burst')).filter((p) => p.rel_path.startsWith(`${BURST_DIR}/`));
  expect(trio).toHaveLength(3);
  expect(new Set(trio.map((p) => p.burst_id)).size).toBe(1);
});

test('admin: every event tab is reachable in the scrolling dock at 320 px', async () => {
  const phone = await adminCtx.newPage();
  try {
    await phone.setViewportSize({ width: 320, height: 720 });
    await openEvent(phone);
    const dock = phone.getByRole('tablist', { name: 'Event sections' });
    await expect(dock).toHaveClass(/event-dock/);
    const order = await dock.getByRole('tab').evaluateAll((els) => els.map((el) => el.getAttribute('data-testid')));
    // Uploads right after Photos, then People.
    expect(order).toEqual(['tab-indexing', 'tab-photos', 'tab-uploads', 'tab-people', 'tab-sharing', 'tab-settings', 'tab-guests']);
    // Seven sections do not fit at 320 px: the dock scrolls sideways, the page does not.
    expect(await dock.evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(true);
    for (const id of order) {
      const tab = phone.getByTestId(id!);
      await tab.scrollIntoViewIfNeeded();
      await tab.click();
      await expect(tab).toHaveAttribute('aria-selected', 'true');
      await expect(tab).toBeInViewport({ ratio: 0.9 });
      if (id === 'tab-people') await expect(phone.getByTestId('people-grid')).toBeVisible();
      if (id === 'tab-uploads') await expect(phone.getByTestId('uploads-filter')).toBeVisible();
      const width = await phone.evaluate(() => document.documentElement.scrollWidth);
      expect(width, `${id}: page width ${width}`).toBeLessThanOrEqual(320);
    }
  } finally {
    await phone.close();
  }
});

test('people: the tab lists people after indexing', async () => {
  const list = await settledPeople(5);
  await peopleTab();
  const cards = admin.getByTestId('person-card');
  await expect(cards).toHaveCount(list.people.length);
  expect(list.people.length).toBeGreaterThanOrEqual(5);
  for (const p of list.people) {
    const card = admin.locator(`[data-testid="person-card"][data-person-id="${p.id}"]`);
    await expect(card).toContainText(p.photo_count === 1 ? '1 photo' : `${p.photo_count} photos`);
    expect(p.cover_face_id, `person ${p.id} has a face picture`).not.toBeNull();
    const img = card.locator('img.face-crop');
    await img.scrollIntoViewIfNeeded();
    await expect.poll(() => img.evaluate((el: HTMLImageElement) => el.complete && el.naturalWidth)).toBe(160);
  }
});

test('people: merge and split', async () => {
  test.setTimeout(4 * 60_000);
  const before = await settledPeople();
  const chavez = before.people.find((p) => p.id === personOf('Hugo_Chavez'))!;
  const sharon = before.people.find((p) => p.id === personOf('Ariel_Sharon'))!;

  // Merge: the first person picked is kept.
  await peopleTab();
  await admin.getByTestId('people-select').click();
  await admin.locator(`[data-testid="person-card"][data-person-id="${chavez.id}"]`).click();
  await admin.locator(`[data-testid="person-card"][data-person-id="${sharon.id}"]`).click();
  await admin.getByTestId('people-merge').click();
  const merged = admin.waitForResponse((r) => r.url().endsWith('/people/merge'));
  await admin.getByRole('dialog', { name: 'Merge people?' }).getByTestId('dialog-confirm').click();
  expect((await merged).ok()).toBe(true);
  await expect(admin.getByTestId('person-card')).toHaveCount(before.people.length - 1);
  const afterMerge = await peopleList();
  expect(afterMerge.people).toHaveLength(before.people.length - 1);
  const kept = afterMerge.people.find((p) => p.id === chavez.id)!;
  expect(kept.photo_count).toBe(chavez.photo_count + sharon.photo_count);
  expect(afterMerge.people.some((p) => p.id === sharon.id)).toBe(false);

  // Split: one face of the merged person goes to someone new.
  await admin.locator(`[data-testid="person-card"][data-person-id="${chavez.id}"]`).click();
  const face = admin.getByTestId('person-face').first();
  const faceId = Number(await face.getAttribute('data-face-id'));
  await face.getByRole('checkbox').check();
  await admin.getByTestId('person-not-this').click();
  const dialog = admin.getByRole('dialog', { name: 'Not this person' });
  await expect(dialog.getByRole('radio', { name: 'Someone new' })).toBeChecked();
  const split = admin.waitForResponse((r) => r.url().endsWith('/people/split'));
  await dialog.getByTestId('dialog-confirm').click();
  const splitBody = await (await split).json();
  const newcomer: number = splitBody.person_id;
  expect(newcomer).toBeGreaterThan(0);
  await expect(admin.locator(`[data-testid="person-face"][data-face-id="${faceId}"]`)).toHaveCount(0);
  const afterSplit = await peopleList();
  expect(afterSplit.people).toHaveLength(afterMerge.people.length + 1);
  expect(afterMerge.people.some((p) => p.id === newcomer)).toBe(false);
  expect(await personFaceIds(newcomer)).toEqual([faceId]);

  // Regroup: both corrections are still there.
  await admin.getByTestId('person-back').click();
  const regroup = admin.waitForResponse((r) => r.url().endsWith('/people/regroup'));
  await admin.getByTestId('people-regroup').click();
  expect((await regroup).ok()).toBe(true);
  await settledPeople();
  await expect(admin.getByTestId('people-regroup')).toHaveText('Regroup', { timeout: 30_000 });
  const names = await namesOf(chavez.id);
  expect(names.get('Hugo_Chavez') ?? 0, 'Hugo Chavez stays in the merged person').toBeGreaterThanOrEqual(12);
  expect(names.get('Ariel_Sharon') ?? 0, 'Ariel Sharon stays in the merged person').toBeGreaterThanOrEqual(12);
  expect(await personFaceIds(newcomer)).toContain(faceId);
  const all = await peopleList();
  expect(all.people.some((p) => p.id === sharon.id)).toBe(false);
});

test('people: rename survives a rescan', async () => {
  test.setTimeout(5 * 60_000);
  const pid = personOf('Donald_Rumsfeld');
  await openPerson(pid);
  const renamed = admin.waitForResponse((r) => r.request().method() === 'PATCH' && r.url().endsWith(`/people/${pid}`));
  await admin.getByTestId('person-name').fill('Donald');
  await admin.getByTestId('person-name').press('Enter');
  expect((await renamed).ok()).toBe(true);
  expect((await peopleList()).people.find((p) => p.id === pid)!.name).toBe('Donald');

  // One of their files is written again with a different size: the rescan indexes it anew.
  const photo = (await personPhotos(pid)).find((p) => lfwName(p.rel_path) === 'Donald_Rumsfeld' && !p.rel_path.includes('/'))!;
  expect(photo).toBeDefined();
  const file = join(photoDir, photo.rel_path);
  const size = statSync(file).size;
  appendFileSync(file, Buffer.alloc(64));
  expect(statSync(file).size).toBe(size + 64);

  await openEvent();
  await admin.getByTestId('tab-indexing').click();
  await expect(admin.getByTestId('index-start')).toBeEnabled();
  await admin.getByTestId('index-start').click();
  // The photo has a new id once it was indexed again.
  const newId = async () => (await adminPhotos('all')).find((p) => p.rel_path === photo.rel_path)?.id;
  await expect.poll(async () => [undefined, photo.id].includes(await newId()), { timeout: 120_000 }).toBe(false);
  await expect.poll(async () => (await adminJson<{ state: string }>('/index')).state, { timeout: 120_000 }).toBe('done');
  const after = await settledPeople();

  const named = after.people.filter((p) => p.name === 'Donald');
  expect(named.map((p) => p.id)).toEqual([pid]);
  const now = (await personPhotos(pid)).find((p) => p.rel_path === photo.rel_path);
  expect(now, 'the touched photo is still theirs').toBeDefined();
  expect(now!.id).not.toBe(photo.id);
});

test("people: a person link opens that person's photos with only the password", async ({ browser }) => {
  const pid = personOf('Serena_Williams');
  await openPerson(pid);
  const path = await createLink(admin.locator('.person-page'));

  const { ctx, page } = await enterThroughLink(browser, path, 'Link Visitor');
  try {
    // No selfie was asked for: the link's photos are the first tab.
    await expect(page.getByTestId('selfie-file')).toHaveCount(0);
    await expect(page.getByTestId('tab-mine')).toHaveCount(0);
    const want = new Set((await personPhotos(pid, true)).map((p) => p.id));
    expect(want.size).toBeGreaterThanOrEqual(12);
    expect(await photoCount(page)).toBe(want.size);
    const shown = await guestIds(page, 'link');
    expect(shown.every((id) => want.has(id)), 'only that person\'s photos').toBe(true);
    const first = Number(await tiles(page).first().getAttribute('data-photo-id'));
    expect(want.has(first)).toBe(true);

    // Revoked: the open page says so the next time it asks for the link's photos.
    await admin.getByTestId('link-revoke').click();
    const revoked = admin.waitForResponse((r) => r.url().endsWith('/revoke'));
    await admin.getByRole('dialog', { name: 'Revoke this link?' }).getByTestId('dialog-confirm').click();
    expect((await revoked).ok()).toBe(true);
    await expect(admin.getByTestId('link-row').filter({ hasText: path })).toContainText('No longer works');

    expect((await page.request.get(`${API}/photos?scope=link&offset=0&limit=1&adjust=0`)).status()).toBe(410);
    await page.getByTestId('tab-all').click();
    await gridSettled(page);
    const gone = page.waitForResponse((r) => new URL(r.url()).searchParams.get('scope') === 'link');
    await page.getByTestId('tab-link').click();
    expect((await gone).status()).toBe(410);
    await expect(page.getByText('This link is no longer active.', { exact: false })).toBeVisible();
    await expect(page.getByTestId('tab-link')).toHaveCount(0);
  } finally {
    await ctx.close();
  }

  // Someone opening the dead link afresh is told so before any password.
  const fresh = await browser.newContext({ baseURL: GUEST });
  try {
    const page = await fresh.newPage();
    await page.goto(path);
    await expect(page.getByText('This link is no longer active.', { exact: false })).toBeVisible();
    await expect(page.getByTestId('continue')).toBeVisible();
    await expect(page.getByTestId('enter-password')).toHaveCount(0);
  } finally {
    await fresh.close();
  }
});

test('families: accept a suggestion and share it', async ({ browser }) => {
  test.setTimeout(4 * 60_000);
  const blair = personOf('Tony_Blair');
  const schroeder = personOf('Gerhard_Schroeder');
  // The couple, marked: the family photos tie the two people left.
  await patchPerson(personOf('George_W_Bush'), { is_couple: true });
  await openPerson(personOf('Colin_Powell'));
  const couple = admin.waitForResponse((r) => r.request().method() === 'PATCH' && r.url().includes('/people/'));
  // The box follows the server's answer, so it is clicked rather than checked.
  await admin.getByTestId('person-couple').click();
  expect((await couple).ok()).toBe(true);
  await expect(admin.getByTestId('person-couple')).toBeChecked();
  await admin.getByTestId('person-back').click();
  const regroup = admin.waitForResponse((r) => r.url().endsWith('/people/regroup'));
  await admin.getByTestId('people-regroup').click();
  expect((await regroup).ok()).toBe(true);
  const list = await settledPeople();
  const suggested = list.families.filter((f) => f.status === 'suggested');
  expect(suggested.map((f) => [...f.person_ids].sort((a, b) => a - b))).toEqual([[blair, schroeder].sort((a, b) => a - b)]);
  const familyId = suggested[0].id;

  await peopleTab();
  const card = admin.locator(`[data-testid="family-card"][data-family-id="${familyId}"]`);
  await expect(card).toHaveAttribute('data-status', 'suggested');
  const accepted = admin.waitForResponse((r) => r.request().method() === 'PATCH' && r.url().includes('/families/'));
  await card.getByRole('button', { name: 'Accept' }).click();
  expect((await accepted).ok()).toBe(true);
  await expect(card).toHaveAttribute('data-status', 'accepted');
  const named = admin.waitForResponse((r) => r.request().method() === 'PATCH' && r.url().includes('/families/'));
  await card.getByTestId('family-name').fill('The Test Family');
  await card.getByTestId('family-name').press('Enter');
  expect((await named).ok()).toBe(true);
  const path = await createLink(card);

  const want = new Set([...(await personPhotos(blair, true)), ...(await personPhotos(schroeder, true))].map((p) => p.id));
  const { ctx, page } = await enterThroughLink(browser, path, 'Family Visitor');
  try {
    await expect(page.getByTestId('tab-link')).toHaveText('The Test Family');
    await expect(page.getByTestId('selfie-file')).toHaveCount(0);
    expect(await photoCount(page)).toBe(want.size);
    const shown = await guestIds(page, 'link');
    expect(shown.every((id) => want.has(id)), "only the family's photos").toBe(true);
    // The two photos of them together are among them.
    const together = (await adminPhotos('all')).filter((p) => p.rel_path.startsWith(`${FAMILY_DIR}/`)).map((p) => p.id);
    expect(together).toHaveLength(2);
    for (const id of together) expect(want.has(id)).toBe(true);
  } finally {
    await ctx.close();
  }
});

test('families: a matched selfie opens the host family and disabling sharing withdraws it', async ({ browser }) => {
  await peopleTab();
  const first = personOf('George_W_Bush');
  const second = personOf('Colin_Powell');
  const memberPhotos = await personPhotos(second, true);
  const ownPhotos = await personPhotos(first, true);
  const searchImage = ownPhotos.find(p => p.rel_path.startsWith('George_W_Bush_'))!;
  const relative = memberPhotos.find(p => p.rel_path.startsWith('Colin_Powell_'))!;
  await admin.setViewportSize({ width: 320, height: 720 });
  await admin.getByRole('button', { name: 'Create family', exact: true }).click();
  const dialog = admin.getByRole('dialog');
  await expect(dialog).toBeVisible();
  expect(await dialog.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
  await dialog.getByLabel('Family name').fill('Sample family');
  for (const pid of [first, second]) await dialog.locator('[data-person-id="' + pid + '"]').click();
  const access = dialog.getByLabel('Share family photos by selfie');
  await expect(access).not.toBeChecked();
  await access.check();
  await dialog.getByRole('button', { name: 'Create family' }).click();
  const card = admin.getByTestId('family-card').filter({ hasText: 'Selfie sharing on' });
  await expect(card).toHaveCount(1);

  const eventUrl = '/admin/api/events/' + eventId;
  const previous = (await (await admin.request.get(eventUrl)).json()).allow_all_photos;
  const ctx = await browser.newContext({ viewport: { width: 320, height: 720 }, baseURL: GUEST });
  try {
    expect((await admin.request.patch(eventUrl, { data: { allow_all_photos: false } })).ok()).toBe(true);
    const page = await ctx.newPage();
    await page.goto('/e/' + SLUG + '/');
    await page.getByTestId('enter-name').fill('Family guest');
    await page.getByTestId('enter-password').fill(EVENT_PASSWORD);
    await page.getByTestId('enter-submit').click();
    await page.getByTestId('selfie-file').setInputFiles(join(photoDir, searchImage.rel_path));
    await expect(page.getByRole('navigation', { name: 'Gallery' }).getByTestId('tab-mine')).toHaveText('My photos');
    await page.getByRole('button', { name: 'Family photos', exact: true }).click();
    const ids = await guestIds(page, 'family_album');
    expect(new Set(ids)).toEqual(new Set([...ownPhotos, ...memberPhotos].map(p => p.id)));
    const url = API + '/photos/' + relative.id + '/preview';
    expect((await page.request.get(url)).status()).toBe(200);
    await card.getByRole('button', { name: 'Edit family' }).click();
    await access.uncheck();
    await dialog.getByRole('button', { name: 'Save changes' }).click();
    await expect(card).toHaveCount(0);
    expect((await page.request.get(url)).status()).toBe(404);
  } finally {
    await ctx.close();
    await admin.request.patch(eventUrl, { data: { allow_all_photos: previous } });
    await admin.setViewportSize({ width: 1280, height: 800 });
  }
});

test('guest: add a family member and switch views', async () => {
  test.setTimeout(3 * 60_000);
  await guest.goto(`/e/${SLUG}/`);
  await guest.getByTestId('enter-name').fill('Phase Two Guest');
  await guest.getByTestId('enter-password').fill(EVENT_PASSWORD);
  await guest.getByTestId('enter-submit').click();
  await guest.getByTestId('selfie-file').setInputFiles(join(SELFIES, 'George_W_Bush.jpg'));
  await expect(guest.getByTestId('tab-mine')).toHaveAttribute('aria-selected', 'true', { timeout: 30_000 });
  await gridSettled(guest);
  const me = await photoCount(guest);
  expect(me).toBeGreaterThan(0);

  await guest.getByTestId('add-family').click();
  await guest.getByTestId('selfie-file').setInputFiles(join(SELFIES, 'Colin_Powell.jpg'));
  // Straight to "My family" once the member's photo is in.
  await expect(guest.getByTestId('who-family')).toHaveAttribute('aria-pressed', 'true', { timeout: 30_000 });
  await gridSettled(guest);
  const family = await photoCount(guest);
  expect(family, '"My family" holds the member\'s photos too').toBeGreaterThan(me);

  await guestWho('together');
  const together = await photoCount(guest);
  expect(together).toBeLessThanOrEqual(me);
  await guestWho('mine');
  expect(await photoCount(guest)).toBe(me);
  const info = await (await guest.request.get(`${API}/family`)).json();
  expect(info.count).toBe(1);
});

test('guest: Not me removes a photo and Undo brings it back', async () => {
  await guestWho('mine');
  const count = await photoCount(guest);
  const first = tiles(guest).first();
  const id = Number(await first.getAttribute('data-photo-id'));
  await first.click();
  await expect(guest.getByTestId('viewer')).toBeVisible();
  const removed = guest.waitForResponse((r) => r.url().endsWith('/api/not-me'));
  await guest.getByTestId('not-me').click();
  expect((await removed).ok()).toBe(true);
  await expect(guest.getByText('Removed from your photos.')).toBeVisible();
  await expect(guest.getByTestId('photo-count')).toHaveText(`${count - 1} photos`);
  expect(await guestIds(guest, 'mine')).not.toContain(id);

  const undone = guest.waitForResponse((r) => r.url().endsWith('/api/not-me'));
  await guest.getByTestId('undo').click();
  expect((await undone).ok()).toBe(true);
  await expect(guest.getByTestId('photo-count')).toHaveText(`${count} photos`);
  expect(await guestIds(guest, 'mine')).toContain(id);
  if (await guest.getByTestId('viewer').isVisible()) await guest.getByTestId('viewer-close').click();
  await expect(tileOf(guest, id)).toHaveCount(1);
});

/** The burst trio's ids, in path order. */
async function trioIds(): Promise<number[]> {
  return (await adminPhotos('in_burst'))
    .filter((p) => p.rel_path.startsWith(`${BURST_DIR}/`))
    .sort((a, b) => a.rel_path.localeCompare(b.rel_path))
    .map((p) => p.id);
}

test('cleanup: a burst is one tile with +2 similar that opens in place', async () => {
  const trio = await trioIds();
  expect(trio).toHaveLength(3);
  await guestAll();
  // The trio's folder sorts first, so its tile is the first one.
  const cell = guest.locator('.tile-cell').first();
  const lead = Number(await cell.getByTestId('photo-tile').getAttribute('data-photo-id'));
  expect(trio).toContain(lead);
  expect(Number(await tiles(guest).first().getAttribute('data-photo-id'))).toBe(lead);
  const stack = cell.getByTestId('similar-stack');
  await expect(stack).toHaveText('+2 similar');
  for (const id of trio) if (id !== lead) await expect(tileOf(guest, id)).toHaveCount(0);
  const before = await tiles(guest).count();

  await stack.click();
  await expect(stack).toHaveText('Show fewer');
  await expect(stack).toHaveAttribute('aria-expanded', 'true');
  await expect(tiles(guest)).toHaveCount(before + 2);
  const opened = await tiles(guest).evaluateAll((els) => els.slice(0, 3).map((el) => Number(el.getAttribute('data-photo-id'))));
  expect([...opened].sort((a, b) => a - b)).toEqual([...trio].sort((a, b) => a - b));
  expect(opened[0]).toBe(lead);

  await stack.click();
  await expect(stack).toHaveText('+2 similar');
  await expect(tiles(guest)).toHaveCount(before);
});

test('cleanup: no extra request is made when it opens', async () => {
  const stack = guest.locator('.tile-cell').first().getByTestId('similar-stack');
  await expect(stack).toHaveText('+2 similar');
  const before = await tiles(guest).count();
  const requests = recordRequests(guest);
  try {
    await stack.click();
    await expect(tiles(guest)).toHaveCount(before + 2);
    await expect.poll(() => guest.locator('[data-testid="photo-tile"] img.is-loaded').count()).toBeGreaterThanOrEqual(3);
    await guest.waitForTimeout(1_000);
    // The frames rode in the list; at most their thumbnails are fetched, in a batch. (The
    // page's heartbeat may beat meanwhile; it names no photo.)
    const extra = requests.urls.filter((u) => !isBatchRequest(u) && !u.endsWith('/api/heartbeat'));
    expect(extra, 'requests besides thumbnail batches').toEqual([]);
  } finally {
    requests.stop();
  }
  await stack.click();
});

test('cleanup: select all in Your photos includes every frame of a collapsed burst', async () => {
  const trio = await trioIds();
  await guest.reload();
  await expect(guest.getByTestId('tab-mine')).toHaveAttribute('aria-selected', 'true');
  await gridSettled(guest);
  await guestWho('mine');
  // Every frame of the trio is one of the guest's photos, behind one tile.
  const mine = await guestIds(guest, 'mine');
  for (const id of trio) expect(mine).toContain(id);
  const shownTrio = await tiles(guest).evaluateAll(
    (els, ids) => els.map((el) => Number(el.getAttribute('data-photo-id'))).filter((id) => ids.includes(id)),
    trio,
  );
  expect(shownTrio, 'the trio is one tile').toHaveLength(1);
  const count = await photoCount(guest);
  expect(count).toBe(mine.length);

  await guest.getByTestId('select-toggle').click();
  await guest.getByTestId('select-all').click();
  await expect(guest.getByTestId('selected-count')).toHaveText(`${count} selected`);
  const download = guest.waitForEvent('download');
  await guest.getByTestId('download-selected').click();
  const zip = await download;
  const names = zipNames(readFileSync(await zip.path()));
  expect(names).toHaveLength(count);
  for (const frame of ['frame-1.jpg', 'frame-2.jpg', 'frame-3.jpg']) {
    expect(names.filter((n) => n.endsWith(frame)), frame).toHaveLength(1);
  }
});

test('cleanup: with Collapse and hide, Show hidden appears in All photos only when something is hidden', async () => {
  // Collapse (the default) hides nothing: no Show hidden.
  const blurred = (await adminPhotos('all')).find((p) => p.rel_path === BLURRED)!;
  expect(blurred).toBeDefined();
  await guestAll();
  await expect(guest.getByTestId('show-hidden')).toHaveCount(0);
  expect(await guestIds(guest, 'all')).toContain(blurred.id);

  await openEvent();
  await admin.getByTestId('tab-settings').click();
  await saved(async () => void (await admin.getByTestId('setting-cleanup').selectOption('collapse_hide')));
  // The blurred copy is hidden now.
  const hidden = await adminPhotos('hidden');
  expect(hidden.map((p) => p.rel_path)).toContain(BLURRED);

  await guestAll();
  const toggle = guest.getByTestId('show-hidden');
  await expect(toggle).toHaveText(/^Show hidden \(\d+\)$/);
  const hiddenCount = Number((await toggle.textContent())!.match(/\d+/)![0]);
  expect(hiddenCount).toBeGreaterThanOrEqual(1);
  expect(await guestIds(guest, 'all')).not.toContain(blurred.id);
  await expect(tileOf(guest, blurred.id)).toHaveCount(0);

  await loadsList(guest, 'all', () => toggle.click());
  await expect(toggle).toHaveAttribute('aria-pressed', 'true');
  expect(await guestIds(guest, 'all', true)).toContain(blurred.id);
  const tile = tileOf(guest, blurred.id);
  for (let i = 0; i < 10 && (await tile.count()) === 0; i++) {
    await tiles(guest).last().scrollIntoViewIfNeeded();
    await gridSettled(guest);
  }
  await expect(tile).toHaveAttribute('aria-label', /, hidden$/);
  await expect(tile.locator('.tile-hidden')).toHaveText('Hidden');

  // Back to Collapse: nothing is hidden, so no Show hidden.
  await saved(async () => void (await admin.getByTestId('setting-cleanup').selectOption('collapse')));
  await guestAll();
  await expect(guest.getByTestId('show-hidden')).toHaveCount(0);
  expect(await guestIds(guest, 'all')).toContain(blurred.id);
});

test('privacy: the guest page never requests a people or faces address', async ({ browser }) => {
  test.setTimeout(3 * 60_000);
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 }, baseURL: GUEST, locale: 'en-US' });
  const requests = recordRequests(ctx);
  try {
    const page = await ctx.newPage();
    await page.goto(`/e/${SLUG}/`);
    await page.getByTestId('enter-name').fill('Privacy Guest');
    await page.getByTestId('enter-password').fill(EVENT_PASSWORD);
    await page.getByTestId('enter-submit').click();
    await page.getByTestId('selfie-file').setInputFiles(join(SELFIES, 'Tony_Blair.jpg'));
    await expect(page.getByTestId('tab-mine')).toHaveAttribute('aria-selected', 'true', { timeout: 30_000 });
    await gridSettled(page);
    await tiles(page).first().click();
    await expect(page.getByTestId('viewer')).toBeVisible();
    await page.getByTestId('viewer-next').click();
    await page.getByTestId('viewer-close').click();

    await page.getByTestId('add-family').click();
    await page.getByTestId('selfie-file').setInputFiles(join(SELFIES, 'Gerhard_Schroeder.jpg'));
    await expect(page.getByTestId('who-family')).toHaveAttribute('aria-pressed', 'true', { timeout: 30_000 });
    await gridSettled(page);
    for (const view of ['together', 'mine', 'family']) {
      await loadsList(page, view, () => page.getByTestId(`who-${view}`).click());
    }
    await page.getByTestId('select-toggle').click();
    await page.getByTestId('select-all').click();
    await expect(page.getByTestId('selected-count')).toHaveText(/^\d+ selected$/);
    await page.getByTestId('select-toggle').click();

    await loadsList(page, 'all', () => page.getByTestId('tab-all').click());
    const stack = page.locator('.tile-cell').first().getByTestId('similar-stack');
    await stack.click();
    await expect(stack).toHaveText('Show fewer');
    await tiles(page).nth(1).click();
    await expect(page.getByTestId('viewer')).toBeVisible();
    await page.getByTestId('viewer-close').click();
    await page.evaluate(() => window.scrollTo(0, document.body.scrollHeight));
    await gridSettled(page);
    await page.waitForTimeout(1_000);

    expect(requests.urls.length, 'the session made requests').toBeGreaterThan(10);
    expect(requests.urls.filter(isPeopleRequest), 'people, faces or crop addresses').toEqual([]);
  } finally {
    requests.stop();
    await ctx.close();
  }

  // Face crops are the owner's: the guest port has no such route, and the dashboard asks for a login.
  const face = (await peopleList()).people.find((p) => p.cover_face_id !== null)!.cover_face_id!;
  const crop = `/admin/api/events/${eventId}/faces/${face}/crop`;
  expect((await admin.request.get(crop)).status()).toBe(200);
  expect((await guest.request.get(`${GUEST}${crop}`)).status()).toBe(404);
  const anonymous = await browser.newContext();
  try {
    expect((await anonymous.request.get(`${ADMIN}${crop}`)).status()).toBe(401);
  } finally {
    await anonymous.close();
  }
});

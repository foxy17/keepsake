import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, utimesSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { type BrowserContext, type Locator, type Page, type Request, expect, test } from '@playwright/test';

// Phase 1 in one story: link expiry, guest uploads and photo analysis, on an event of its own
// ("Phase one", a temp copy of the sample folder). It runs after smoke.spec.ts (which sets the
// admin password) and never changes the smoke event.
test.describe.configure({ mode: 'serial' });

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..', '..', '..');
const assets = process.env.PF_ASSETS_DIR ? resolve(process.env.PF_ASSETS_DIR) : join(root, 'assets');
const SAMPLE_PHOTOS = join(assets, 'sample-event', 'photos');
const SELFIE = join(assets, 'sample-event', 'selfies', 'George_W_Bush.jpg');
const UPLOAD_JPEG = join(assets, 'samples', 't1.jpg');
const UPLOAD_PNG = join(assets, 'samples', 'Tom_Hanks_54745.png');
/** The sample photo copied three times, 1 s apart, into `burst/`. */
const BURST_SOURCE = 'George_W_Bush_0002.jpg';
const BURST_DIR = 'burst';

const ADMIN = 'http://127.0.0.1:8480';
const GUEST = 'http://127.0.0.1:8481';
const ADMIN_PASSWORD = 'smoke-admin-1';
const EVENT_NAME = 'Phase one';
const SLUG = 'phase-one';
const EVENT_PASSWORD = 'phase-one-pw';
const GUEST_NAME = 'Phase Guest';
/** The sample event's photos plus the burst trio. */
const PHOTO_TOTAL = 293 + 3;
const API = `/e/${SLUG}/api`;

let adminCtx: BrowserContext;
let guestCtx: BrowserContext;
let admin: Page;
let guest: Page;
let eventId = 0;
let photoDir = '';
let exportDir = '';
/** A thumbnail recorded before "Analyse photos", checked again after it. */
let before: { url: string; bytes: Buffer; ids: number[] } | null = null;

test.beforeAll(async ({ browser }) => {
  // The event's folder: the sample photos with their file times, plus three copies of one photo
  // 1 s apart (far from every other file time) that make a burst of their own.
  photoDir = mkdtempSync(join(tmpdir(), 'pf-phase1-photos-'));
  cpSync(SAMPLE_PHOTOS, photoDir, { recursive: true, preserveTimestamps: true });
  mkdirSync(join(photoDir, BURST_DIR));
  const start = new Date(2021, 5, 5, 14, 0, 0).getTime() / 1000;
  for (let i = 0; i < 3; i++) {
    const file = join(photoDir, BURST_DIR, `frame-${i + 1}.jpg`);
    cpSync(join(SAMPLE_PHOTOS, BURST_SOURCE), file);
    utimesSync(file, start + i, start + i);
  }
  exportDir = mkdtempSync(join(tmpdir(), 'pf-phase1-export-'));

  // en-US: the date field's parts are month, day, year, and the guest's closing date reads as the test expects.
  adminCtx = await browser.newContext({ viewport: { width: 1280, height: 800 }, baseURL: ADMIN, locale: 'en-US' });
  guestCtx = await browser.newContext({ viewport: { width: 1280, height: 800 }, baseURL: GUEST, locale: 'en-US' });
  admin = await adminCtx.newPage();
  guest = await guestCtx.newPage();
});

test.afterAll(async () => {
  await adminCtx?.close();
  await guestCtx?.close();
  for (const dir of [photoDir, exportDir]) if (dir) rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
});

const tiles = (page: Page) => page.getByTestId('photo-tile');
const eventUrl = (id: number) => `/admin/#/events/${id}`;
const pad2 = (n: number) => String(n).padStart(2, '0');

/** Unix seconds as a datetime-local value in this machine's time zone (the browser's too). */
function localInput(secs: number): string {
  const d = new Date(secs * 1000);
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}T${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
}

/** A datetime-local value (local time) as Unix seconds. */
function localSecs(value: string): number {
  const [y, mo, d, h, mi] = value.split(/[-T:]/).map(Number);
  return new Date(y, mo - 1, d, h, mi).getTime() / 1000;
}

/** Every file below `dir`, as paths relative to it, sorted. */
function filesBelow(dir: string): string[] {
  return readdirSync(dir, { recursive: true, withFileTypes: true })
    .filter((e) => e.isFile())
    .map((e) => relative(dir, join(e.parentPath, e.name)))
    .sort();
}

async function gridSettled(page: Page) {
  await expect(page.locator('.grid[aria-busy="true"]')).toHaveCount(0);
  await expect(page.locator('.is-refreshing')).toHaveCount(0);
}

/** The number in the guest's "<n> photos" line. */
async function photoCount(page: Page): Promise<number> {
  await expect(page.getByTestId('photo-count')).toHaveText(/^\d+ photos?$/);
  return Number((await page.getByTestId('photo-count').textContent())!.match(/\d+/)![0]);
}

/** Reloads the guest page and shows All photos; returns its count. */
async function guestAllCount(): Promise<number> {
  await guest.reload();
  const answered = guest.waitForResponse((r) => {
    const u = new URL(r.url());
    return u.pathname.endsWith('/api/photos') && u.searchParams.get('scope') === 'all' && u.searchParams.get('offset') === '0';
  });
  await guest.getByTestId('tab-all').click();
  expect((await answered).ok()).toBe(true);
  await gridSettled(guest);
  return photoCount(guest);
}

/** The event's page in the dashboard, freshly loaded (a hash-only `goto` would keep the old data). */
async function openEvent() {
  await admin.goto(eventUrl(eventId));
  await admin.reload();
  await expect(admin.getByRole('heading', { name: EVENT_NAME, exact: true })).toBeVisible();
}

async function eventSettings() {
  await openEvent();
  await admin.getByTestId('tab-settings').click();
  await expect(admin.getByTestId('setting-expires-at')).toBeVisible();
}

/** Runs a settings change, waits for the server's answer and the note beside the control. */
async function saved(change: () => Promise<void>, ok = true) {
  const patch = admin.waitForResponse((r) => r.request().method() === 'PATCH' && r.url().includes('/admin/api/events/'));
  await change();
  expect((await patch).ok()).toBe(ok);
  await expect(admin.getByTestId('setting-saved')).toHaveText(ok ? /^(?!Not saved).+\.$/ : /^Not saved\. /);
}

/** Types a time into a date field and presses Enter: time fields save on Enter or blur only. */
async function setTime(field: Locator, value: string) {
  await field.fill(value);
  await field.press('Enter');
}

/** The event as the server has it. */
async function eventAdmin(): Promise<{ features: Record<string, unknown>; pending_uploads?: number }> {
  const res = await admin.request.get(`/admin/api/events/${eventId}`);
  expect(res.ok()).toBe(true);
  return res.json();
}

/** Puts the event's settings back through the API (the next flow starts from the defaults). */
async function patchFeatures(features: Record<string, unknown>) {
  const res = await admin.request.patch(`/admin/api/events/${eventId}`, { data: { features } });
  expect(res.ok(), await res.text()).toBe(true);
}

/** Every photo of the event in the given filter, through every page. */
interface Listed {
  id: number;
  rel_path: string;
  burst_id?: number | null;
}

async function adminPhotos(filter: string): Promise<Listed[]> {
  const all: Listed[] = [];
  let offset: number | null = 0;
  while (offset !== null) {
    const res = await admin.request.get(`/admin/api/events/${eventId}/photos?filter=${filter}&offset=${offset}&limit=200`);
    expect(res.ok()).toBe(true);
    const page: { items: Listed[]; next_offset?: number | null } = await res.json();
    all.push(...page.items);
    offset = page.next_offset ?? null;
  }
  return all;
}

async function guestAllIds(): Promise<number[]> {
  const res = await guest.request.get(`${API}/photo-ids?scope=all&adjust=0`);
  expect(res.ok()).toBe(true);
  return (await res.json()).ids;
}

/** Opens the guest's "Add your photos" sheet (the desktop header button). */
async function openUploadSheet() {
  await guest.getByTestId('add-photos').click();
  const sheet = guest.getByRole('dialog', { name: 'Add your photos' });
  await expect(sheet.getByTestId('upload-allowance')).toBeVisible();
  return sheet;
}

/** The dashboard's Uploads tab of the event, freshly loaded. */
async function uploadsTab() {
  await openEvent();
  await admin.getByTestId('tab-uploads').click();
  await expect(admin.getByTestId('uploads-filter')).toBeVisible();
}

test('phase one: the event is indexed and a guest is in', async () => {
  test.setTimeout(12 * 60_000);
  // Logged in through the API: smoke.spec.ts set the password (or this file runs alone).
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
  await expect(status).toContainText('Done', { timeout: 10 * 60_000 });
  await expect(status).toContainText(`${PHOTO_TOTAL} photos`);

  await guest.goto(`/e/${SLUG}/`);
  await guest.getByTestId('enter-name').fill(GUEST_NAME);
  await guest.getByTestId('enter-password').fill(EVENT_PASSWORD);
  await guest.getByTestId('enter-submit').click();
  await guest.getByTestId('selfie-file').setInputFiles(SELFIE);
  await expect(guest.getByTestId('tab-mine')).toHaveAttribute('aria-selected', 'true', { timeout: 30_000 });
  await gridSettled(guest);
  expect(await tiles(guest).count()).toBeGreaterThan(0);
});

test('settings: expiry, uploads and analysis settings save and survive a reload', async () => {
  await eventSettings();
  const expires = admin.getByTestId('setting-expires-at');
  await saved(() => setTime(expires, '2030-06-15T10:30'));

  // Typing a new year into the filled field: the browser reports 0002, 0020, 0203 on the way to
  // 2031. None of those may be saved; the stored time is the one typed.
  const patches: string[] = [];
  const onRequest = (r: Request) => {
    if (r.method() === 'PATCH' && r.url().includes('/admin/api/events/')) patches.push(r.postData() ?? '');
  };
  admin.on('request', onRequest);
  try {
    await expires.focus();
    // Month, day, then year (en-US order).
    await admin.keyboard.press('ArrowRight');
    await admin.keyboard.press('ArrowRight');
    const typed = admin.waitForResponse((r) => r.request().method() === 'PATCH' && r.url().includes('/admin/api/events/'));
    await admin.keyboard.type('2031', { delay: 80 });
    // Time fields save on Enter or blur only, never on a keystroke.
    await admin.waitForTimeout(300);
    expect(patches, 'nothing is sent while typing').toEqual([]);
    await admin.keyboard.press('Enter');
    expect((await typed).ok()).toBe(true);
    await expect(admin.getByTestId('setting-saved')).toHaveText('Link end saved.');
    await expect(expires).toHaveValue('2031-06-15T10:30');
    await admin.waitForTimeout(500);
  } finally {
    admin.off('request', onRequest);
  }
  const want = localSecs('2031-06-15T10:30');
  expect(patches.map((p) => JSON.parse(p).features.expires_at), 'only the full year is sent').toEqual([want]);
  expect((await eventAdmin()).features.expires_at).toBe(want);

  // A date the server refuses shows its sentence and the field goes back.
  await saved(() => setTime(admin.getByTestId('setting-downloads-until'), '2031-07-01T09:00'), false);
  await expect(admin.getByTestId('setting-saved')).toHaveText("Not saved. Downloads can't close after the link does.");
  await expect(admin.getByTestId('setting-downloads-until')).toHaveValue('');
  await saved(() => setTime(admin.getByTestId('setting-downloads-until'), '2031-06-14T09:00'));

  await saved(() => admin.getByTestId('setting-bg-ratio').fill('0.4'));
  await saved(async () => void (await admin.getByTestId('setting-cleanup-strictness').selectOption('loose')));
  await saved(() => admin.getByTestId('setting-uploads-enabled').check());
  await saved(async () => {
    await admin.getByTestId('setting-upload-max-count').fill('20');
    await admin.getByTestId('setting-upload-max-count').blur();
  });
  await saved(async () => {
    await admin.getByTestId('setting-upload-max-mb').fill('30');
    await admin.getByTestId('setting-upload-max-mb').blur();
  });
  await saved(() => setTime(admin.getByTestId('setting-uploads-until'), '2031-06-01T12:00'));

  await admin.reload();
  await admin.getByTestId('tab-settings').click();
  await expect(admin.getByTestId('setting-expires-at')).toHaveValue('2031-06-15T10:30');
  await expect(admin.getByTestId('setting-downloads-until')).toHaveValue('2031-06-14T09:00');
  await expect(admin.getByTestId('setting-bg-ratio')).toHaveValue('0.4');
  await expect(admin.getByTestId('setting-cleanup-strictness')).toHaveValue('loose');
  await expect(admin.getByTestId('setting-uploads-enabled')).toBeChecked();
  await expect(admin.getByTestId('setting-upload-max-count')).toHaveValue('20');
  await expect(admin.getByTestId('setting-upload-max-mb')).toHaveValue('30');
  await expect(admin.getByTestId('setting-uploads-until')).toHaveValue('2031-06-01T12:00');

  // The events list counts down to the link's end.
  await admin.goto('/admin/#/events');
  await expect(admin.getByTestId('event-card').filter({ hasText: EVENT_NAME }).getByTestId('event-closes')).toHaveText(/^Closes in \d/);

  // Back to the defaults for the flows below.
  await patchFeatures({
    expires_at: null,
    downloads_until: null,
    uploads_until: null,
    bg_face_ratio: 0.33,
    cleanup_strictness: 'normal',
    uploads_enabled: false,
    upload_max_count: 50,
    upload_max_mb: 40,
  });
});

test('expiry: a closed album shows its closing date and comes back when extended', async () => {
  await eventSettings();
  const minuteAgo = localInput(Date.now() / 1000 - 60);
  await saved(() => setTime(admin.getByTestId('setting-expires-at'), minuteAgo));

  await guest.reload();
  const day = new Date(localSecs(minuteAgo) * 1000).toLocaleDateString('en-US', { day: 'numeric', month: 'long', year: 'numeric' });
  await expect(guest.getByText(`This album closed on ${day}.`)).toBeVisible();
  await expect(tiles(guest)).toHaveCount(0);
  expect((await guest.request.get(`${API}/photos?scope=all&offset=0&limit=1&adjust=0`)).status()).toBe(410);

  await admin.goto('/admin/#/events');
  await expect(admin.getByTestId('event-card').filter({ hasText: EVENT_NAME }).getByTestId('event-closes')).toHaveText('Closed');

  await eventSettings();
  await saved(() => admin.getByTestId('setting-expires-at-clear').click());
  await expect(admin.getByTestId('setting-saved')).toHaveText('The link no longer closes.');

  // The same session works again: no password.
  await guest.reload();
  await expect(guest.getByTestId('tab-mine')).toHaveAttribute('aria-selected', 'true');
  await gridSettled(guest);
  expect(await tiles(guest).count()).toBeGreaterThan(0);
  await expect(guest.getByTestId('enter-password')).toHaveCount(0);
  expect(await guestAllCount()).toBe(PHOTO_TOTAL);
});

test('expiry: downloads close before the link', async () => {
  await eventSettings();
  await saved(() => setTime(admin.getByTestId('setting-downloads-until'), localInput(Date.now() / 1000 - 60)));

  await guest.reload();
  await expect(guest.getByTestId('tab-mine')).toBeVisible();
  await gridSettled(guest);
  await expect(guest.getByTestId('downloads-closed')).toHaveText('Downloads for this album have closed.');
  await expect(guest.getByTestId('select-toggle')).toHaveCount(0);
  const photo = Number(await tiles(guest).first().getAttribute('data-photo-id'));
  await tiles(guest).first().click();
  await expect(guest.getByTestId('viewer')).toBeVisible();
  await expect(guest.getByTestId('viewer-download')).toHaveCount(0);
  await guest.getByTestId('viewer-close').click();

  const refused = await guest.request.get(`${API}/photos/${photo}/download`, { headers: { accept: 'application/json' } });
  expect(refused.status()).toBe(403);
  // Viewing still works: only downloads closed.
  expect((await guest.request.get(`${API}/photos/${photo}/preview`)).status()).toBe(200);

  await saved(() => admin.getByTestId('setting-downloads-until-clear').click());
  await guest.reload();
  await expect(guest.getByTestId('select-toggle')).toBeVisible();
  expect((await guest.request.get(`${API}/photos/${photo}/download`)).status()).toBe(200);
});

test('uploads: a guest adds a photo, the host approves it, it appears', async () => {
  test.setTimeout(3 * 60_000);
  const folderBefore = filesBelow(photoDir);
  await eventSettings();
  await saved(() => admin.getByTestId('setting-uploads-enabled').check());

  const idsBefore = new Set(await guestAllIds());
  const countBefore = await guestAllCount();
  expect(countBefore).toBe(PHOTO_TOTAL);

  const sheet = await openUploadSheet();
  await expect(sheet.getByTestId('upload-allowance')).toContainText('0 of 50 added.');
  await sheet.getByTestId('upload-file').setInputFiles(UPLOAD_JPEG);
  await expect(sheet.getByTestId('upload-item')).toHaveAttribute('data-state', 'done', { timeout: 30_000 });
  await expect(sheet.getByTestId('upload-allowance')).toContainText('1 of 50 added.');
  await sheet.getByTestId('upload-done').click();
  await expect(sheet).toHaveCount(0);

  await openEvent();
  await expect(admin.getByTestId('uploads-badge')).toHaveText('1');
  await admin.getByTestId('tab-uploads').click();
  const tile = admin.getByTestId('upload-tile');
  await expect(tile).toHaveCount(1);
  await expect(tile).toContainText(GUEST_NAME);
  await expect(tile).toContainText('t1.jpg');
  await tile.getByRole('checkbox').check();
  await admin.getByTestId('uploads-approve').click();
  await expect(admin.getByTestId('uploads-status')).toHaveText('Approved. They appear in the album once indexed.');
  await expect(admin.getByTestId('uploads-badge')).toHaveCount(0);
  await expect(admin.getByTestId('uploads-empty')).toHaveText('No photos are waiting.');

  // Indexed by itself; the guest's All photos grows by one.
  await expect.poll(guestAllCount, { timeout: 30_000, intervals: [1_000, 2_000] }).toBe(countBefore + 1);
  const added = (await guestAllIds()).filter((id) => !idsBefore.has(id));
  expect(added).toHaveLength(1);
  const newTile = guest.locator(`[data-testid="photo-tile"][data-photo-id="${added[0]}"]`);
  await newTile.scrollIntoViewIfNeeded();
  await newTile.click();
  const viewer = guest.getByTestId('viewer');
  const image = viewer.locator('img.viewer-img');
  await expect(image).toHaveAttribute('src', new RegExp(`/photos/${added[0]}/preview`));
  await expect.poll(() => image.evaluate((el: HTMLImageElement) => el.complete && el.naturalWidth)).toBeGreaterThan(0);
  await guest.getByTestId('viewer-close').click();

  // Nothing was written to the couple's photo folder.
  expect(filesBelow(photoDir)).toEqual(folderBefore);
});

test('uploads: a rejected photo never appears and a text file is refused', async () => {
  const countBefore = await guestAllCount();
  const idsBefore = await guestAllIds();
  const sheet = await openUploadSheet();
  await expect(sheet.getByTestId('upload-allowance')).toContainText('1 of 50 added.');

  // A text file named like a photo: the phone reads its first bytes and never sends it.
  const posts: string[] = [];
  const onRequest = (r: Request) => {
    if (r.method() === 'POST' && r.url().includes(`${API}/uploads`)) posts.push(r.url());
  };
  guest.on('request', onRequest);
  try {
    await sheet.getByTestId('upload-file').setInputFiles({ name: 'notes.jpg', mimeType: 'image/jpeg', buffer: Buffer.from('These are not photo bytes.\n') });
    const refused = sheet.getByTestId('upload-item').filter({ hasText: 'notes.jpg' });
    await expect(refused).toHaveAttribute('data-state', 'failed');
    await expect(refused).toContainText('Only JPEG and PNG photos can be added.');
    await expect(sheet.getByTestId('upload-alert')).toHaveText('1 photo was not added.');
    await guest.waitForTimeout(500);
    expect(posts, 'no request for the text file').toEqual([]);
  } finally {
    guest.off('request', onRequest);
  }

  // A PNG the host rejects.
  await sheet.getByTestId('upload-file').setInputFiles(UPLOAD_PNG);
  const png = sheet.getByTestId('upload-item').filter({ hasText: 'Tom_Hanks_54745.png' });
  await expect(png).toHaveAttribute('data-state', 'done', { timeout: 30_000 });
  await expect(sheet.getByTestId('upload-allowance')).toContainText('2 of 50 added.');
  await sheet.getByTestId('upload-done').click();

  await uploadsTab();
  await expect(admin.getByTestId('uploads-badge')).toHaveText('1');
  const tile = admin.getByTestId('upload-tile');
  await expect(tile).toHaveCount(1);
  await expect(tile).toContainText('Tom_Hanks_54745.png');
  await tile.getByRole('checkbox').check();
  await admin.getByTestId('uploads-reject').click();
  await admin.getByRole('dialog', { name: 'Reject photos?' }).getByTestId('dialog-confirm').click();
  await expect(admin.getByTestId('uploads-status')).toHaveText('1 photo rejected.');
  await expect(admin.getByTestId('uploads-empty')).toHaveText('No photos are waiting.');
  await admin.getByTestId('uploads-filter').selectOption('rejected');
  await expect(admin.getByTestId('upload-tile')).toHaveCount(1);
  await expect(admin.getByTestId('upload-tile')).toContainText('Rejected and deleted');

  // A rejected photo does not count against the guest and never reaches the album.
  const info = await (await guest.request.get(`${API}/uploads`)).json();
  expect(info.used).toBe(1);
  await guest.waitForTimeout(3_000);
  expect(await guestAllCount()).toBe(countBefore);
  expect(await guestAllIds()).toEqual(idsBefore);
});

test('uploads: export writes Guest uploads/<name>/', async () => {
  await uploadsTab();
  await admin.getByTestId('uploads-filter').selectOption('approved');
  await expect(admin.getByTestId('upload-tile')).toHaveCount(1);
  await admin.getByTestId('uploads-export-dest').fill(exportDir);
  await admin.getByTestId('uploads-export').click();
  await expect(admin.getByTestId('uploads-export-result')).toHaveText('Copied 1, skipped 0 already there.');

  const guestFolder = join(exportDir, 'Guest uploads', GUEST_NAME);
  expect(existsSync(guestFolder), guestFolder).toBe(true);
  const files = readdirSync(guestFolder);
  expect(files).toHaveLength(1);
  expect(files[0]).toMatch(/t1\.jpg$/);
  expect(readFileSync(join(guestFolder, files[0])).equals(readFileSync(UPLOAD_JPEG)), 'the exported file is the guest\'s file').toBe(true);

  // Again: nothing is overwritten, the photo is skipped.
  await admin.getByTestId('uploads-export').click();
  await expect(admin.getByTestId('uploads-export-result')).toHaveText('Copied 0, skipped 1 already there.');
  expect(readdirSync(guestFolder)).toHaveLength(1);
});

test('analysis: the extra models switch on and Analyse photos fills the panel', async () => {
  test.setTimeout(10 * 60_000);
  await admin.goto('/admin/#/settings');
  const toggle = admin.getByTestId('extra-models-toggle');
  await expect(toggle).not.toBeChecked();
  await toggle.check();
  await expect(admin.getByTestId('extra-models-status')).toHaveText(/^On\. /, { timeout: 5 * 60_000 });
  await admin.reload();
  await expect(admin.getByTestId('extra-models-toggle')).toBeChecked();

  // Recorded for "ids are stable across the backfill".
  const ids = (await adminPhotos('all')).map((p) => p.id);
  const url = `/admin/api/events/${eventId}/photos/${ids[0]}/thumb`;
  const thumb = await admin.request.get(url);
  expect(thumb.ok()).toBe(true);
  before = { url, bytes: await thumb.body(), ids };

  await openEvent();
  await admin.getByTestId('tab-indexing').click();
  await expect(admin.getByTestId('analyse-start')).toBeEnabled();
  await admin.getByTestId('analyse-start').click();
  await expect(admin.getByTestId('analyse-status')).toHaveText(/^Analysed [\d,]+, skipped 0\.$/, { timeout: 8 * 60_000 });

  // A copy of a sample photo with one clear face, in a folder of its own (no paging).
  await admin.getByTestId('tab-photos').click();
  await admin.getByTestId('photos-folder').selectOption(BURST_DIR);
  await expect(admin.getByTestId('admin-photo')).toHaveCount(3);
  await admin.getByTestId('admin-photo').first().hover();
  await admin.getByTestId('admin-photo').first().getByTestId('photo-analysis').click();
  const panel = admin.getByTestId('analysis-panel');
  await expect(panel.getByTestId('analysis-photo')).toBeVisible();
  await expect(panel.getByTestId('analysis-ungraded')).toHaveCount(0);
  const row = panel.getByTestId('face-row').filter({ has: admin.locator('td:nth-child(2)', { hasText: 'Main' }) }).first();
  await expect(row).toBeVisible();
  const cells = await row.locator('td').allTextContents();
  // Face, Subject, Size, Sharpness, Eyes, Eye opening, Quality, Smile, Tilt, Turn, Score.
  expect(cells[3], 'sharpness').toMatch(/^\d+$/);
  expect(cells[4], 'eyes').toMatch(/^(Open|Closed|Can't tell)$/);
  expect(cells[5], 'eye opening').toMatch(/^\d+\.\d\d$/);
  expect(cells[6], 'quality').not.toBe('not measured');
  expect(cells[7], 'smile').not.toBe('not measured');
  await expect(panel.getByTestId('face-box').first()).toBeVisible();
  await panel.getByRole('button', { name: 'Close' }).click();
  await expect(panel).toHaveCount(0);
});

test('analysis: a burst shows in the panel', async () => {
  // The trio is one burst, of its own.
  const inBurst = await adminPhotos('in_burst');
  const trio = inBurst.filter((p) => p.rel_path.startsWith(`${BURST_DIR}/`));
  expect(trio.map((p) => p.rel_path).sort()).toEqual(['burst/frame-1.jpg', 'burst/frame-2.jpg', 'burst/frame-3.jpg']);
  const trioBurst = trio[0].burst_id;
  expect(trio.every((p) => p.burst_id === trioBurst)).toBe(true);
  expect(inBurst.filter((p) => p.burst_id === trioBurst)).toHaveLength(3);
  const others = new Set(inBurst.filter((p) => p.burst_id !== trioBurst).map((p) => p.burst_id));
  // Task 13 records this: bursts the sample photos make among themselves.
  console.log(`Other bursts in the sample event: ${others.size} (${inBurst.length - 3} photos)`);
  test.info().annotations.push({ type: 'other bursts', description: `${others.size} bursts, ${inBurst.length - 3} photos` });

  await openEvent();
  await admin.getByTestId('tab-photos').click();
  await admin.getByTestId('photos-filter').selectOption('in_burst');
  await expect.poll(() => admin.getByTestId('admin-photo').count()).toBeGreaterThanOrEqual(3);

  await admin.getByTestId('photos-filter').selectOption('all');
  await admin.getByTestId('photos-folder').selectOption(BURST_DIR);
  await expect(admin.getByTestId('admin-photo')).toHaveCount(3);
  await admin.getByTestId('admin-photo').first().hover();
  await admin.getByTestId('admin-photo').first().getByTestId('photo-analysis').click();
  const panel = admin.getByTestId('analysis-panel');
  const frames = panel.getByTestId('burst-frame');
  await expect(frames).toHaveCount(3);
  await expect(frames.filter({ hasText: 'Best' })).toHaveCount(1);
  expect((await frames.evaluateAll((els) => els.map((el) => el.getAttribute('data-photo-id')))).sort()).toEqual(
    trio.map((p) => String(p.id)).sort(),
  );
  await panel.getByRole('button', { name: 'Close' }).click();
});

test('ids are stable across the backfill', async () => {
  expect(before, 'recorded before Analyse photos').not.toBeNull();
  expect((await adminPhotos('all')).map((p) => p.id)).toEqual(before!.ids);
  const after = await admin.request.get(before!.url);
  expect(after.ok()).toBe(true);
  expect((await after.body()).equals(before!.bytes), 'the same thumbnail bytes').toBe(true);
});

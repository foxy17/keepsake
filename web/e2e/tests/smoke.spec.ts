import { readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { type BrowserContext, type Page, type Request, devices, expect, test } from '@playwright/test';

// One story, in order: the owner sets up and indexes, a guest finds their photos, the owner
// sees and controls the guest. Every test builds on the ones before it.
test.describe.configure({ mode: 'serial' });

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..', '..', '..');
const assets = process.env.PF_ASSETS_DIR ? resolve(process.env.PF_ASSETS_DIR) : join(root, 'assets');
const PHOTOS = join(assets, 'sample-event', 'photos');
const SELFIE = join(assets, 'sample-event', 'selfies', 'George_W_Bush.jpg');

const ADMIN = 'http://127.0.0.1:8480';
const GUEST = 'http://127.0.0.1:8481';
const ADMIN_PASSWORD = 'smoke-admin-1';
const EVENT_NAME = 'Sample Engagement';
const SLUG = 'sample-engagement';
const EVENT_PASSWORD = 'rose-garden';
const GUEST_NAME = 'Smoke Tester';
const PHOTO_TOTAL = 293;

let adminCtx: BrowserContext;
let guestCtx: BrowserContext;
let admin: Page;
let guest: Page;
let eventId: number | null = null;

test.beforeAll(async ({ browser }) => {
  adminCtx = await browser.newContext({ viewport: { width: 1280, height: 800 }, baseURL: ADMIN });
  // The device profile without its preferred engine: the project runs Chromium.
  const { defaultBrowserType: _engine, ...iphone } = devices['iPhone 13'];
  // Camera allowed: with the fake device from playwright.config.ts the selfie screen goes live.
  guestCtx = await browser.newContext({ ...iphone, baseURL: GUEST, permissions: ['camera'] });
  admin = await adminCtx.newPage();
  guest = await guestCtx.newPage();
});

test.afterAll(async () => {
  await adminCtx?.close();
  await guestCtx?.close();
});

const tiles = (page: Page) => page.getByTestId('photo-tile');
const eventUrl = (id: number, hash = '') => `/admin/#/events/${id}${hash}`;

/** The guest grid has finished (re)loading: no skeleton, no dimmed refresh. */
async function gridSettled(page: Page) {
  await expect(page.locator('.grid[aria-busy="true"]')).toHaveCount(0);
  await expect(page.locator('.is-refreshing')).toHaveCount(0);
}

/**
 * Runs a guest action that reloads the grid from the top, waits for that exact request
 * (scope and adjust) to be answered and for the grid to settle.
 */
async function reloadsGrid(page: Page, want: { scope: 'mine' | 'all' | 'highlights'; adjust?: number }, action: () => Promise<void>) {
  const answered = page.waitForResponse((r) => {
    const u = new URL(r.url());
    if (!u.pathname.endsWith('/api/photos') || u.searchParams.get('offset') !== '0') return false;
    if (u.searchParams.get('scope') !== want.scope) return false;
    return want.adjust === undefined || u.searchParams.get('adjust') === String(want.adjust);
  });
  await action();
  expect((await answered).ok()).toBe(true);
  await gridSettled(page);
}

/** Tile images that have shown their thumbnail. */
const loadedThumbs = (page: Page) => page.locator('[data-testid="photo-tile"] img.is-loaded');
const isBatchRequest = (url: string) => url.includes('/api/thumbs?ids=');
const isSingleThumbRequest = (url: string) => /\/photos\/\d+\/thumb/.test(url);

/** Records the URL of every request the page makes, until `stop` is called. */
function recordRequests(page: Page): { urls: string[]; stop(): void } {
  const urls: string[] = [];
  const add = (r: Request) => void urls.push(r.url());
  page.on('request', add);
  return { urls, stop: () => page.off('request', add) };
}

/**
 * Tiles within the grid's 300 px load margin of the screen whose thumbnail has not loaded yet or
 * is not yet kept on the device (the Cache API, keyed by the single-thumbnail address).
 */
function thumbsPending(page: Page): Promise<number> {
  return page.evaluate(async (api) => {
    const margin = 300;
    let pending = 0;
    for (const tile of document.querySelectorAll<HTMLElement>('[data-testid="photo-tile"]')) {
      const box = tile.getBoundingClientRect();
      if (box.bottom < -margin || box.top > window.innerHeight + margin) continue;
      const shown = tile.querySelector('img')?.classList.contains('is-loaded');
      if (!shown || !(await caches.match(`${api}/photos/${tile.dataset.photoId}/thumb`))) pending++;
    }
    return pending;
  }, `/e/${SLUG}/api`);
}

/** The number in the guest's "<n> photos" line. */
async function photoCount(page: Page): Promise<number> {
  await expect(page.getByTestId('photo-count')).toHaveText(/^\d+ photos?$/);
  return Number((await page.getByTestId('photo-count').textContent())!.match(/\d+/)![0]);
}

/** Opens the event's Event settings tab in the dashboard. */
async function eventSettings() {
  await admin.goto(eventUrl(eventId!));
  await admin.getByTestId('tab-settings').click();
}

/** Runs a settings change and waits until the server has stored it. */
async function saved(change: () => Promise<void>) {
  const patch = admin.waitForResponse((r) => r.request().method() === 'PATCH' && r.url().includes('/admin/api/events/'));
  await change();
  expect((await patch).ok()).toBe(true);
  // "Browsing setting saved.", "Download setting saved.", ...
  await expect(admin.getByTestId('setting-saved')).toHaveText(/ saved\.$/);
}

/**
 * Reads the entry names of a zip by walking them from the end-of-central-
 * directory record (no zip library needed; zip64 is not expected for three small photos).
 */
function zipNames(zip: Buffer): string[] {
  const eocd = zip.lastIndexOf(Buffer.from([0x50, 0x4b, 0x05, 0x06]));
  expect(eocd, 'end of central directory record').toBeGreaterThan(0);
  const total = zip.readUInt16LE(eocd + 10);
  let at = zip.readUInt32LE(eocd + 16);
  const names: string[] = [];
  while (zip.readUInt32LE(at) === 0x02014b50) {
    const length = zip.readUInt16LE(at + 28);
    names.push(zip.toString('utf8', at + 46, at + 46 + length));
    at += 46 + length + zip.readUInt16LE(at + 30) + zip.readUInt16LE(at + 32);
  }
  expect(names, 'central records match the EOCD count').toHaveLength(total);
  return names;
}

test('admin: first-run setup and login', async () => {
  await admin.goto('/admin/');
  await expect(admin.getByRole('heading', { name: 'Set an admin password', exact: true })).toBeVisible();
  await admin.getByTestId('auth-password').fill(ADMIN_PASSWORD);
  await admin.getByTestId('auth-confirm').fill(ADMIN_PASSWORD);
  await admin.getByTestId('auth-submit').click();
  await expect(admin.getByRole('heading', { name: 'Events', exact: true })).toBeVisible();
  await expect(admin.getByTestId('nav-events')).toBeVisible();

  await admin.reload();
  await expect(admin.getByRole('heading', { name: 'Events', exact: true })).toBeVisible();
  await expect(admin.getByTestId('auth-password')).toHaveCount(0);

  // Log out, then back in with the password just chosen (no confirm field this time).
  await admin.getByTestId('logout').click();
  await expect(admin.getByRole('heading', { name: 'Admin password', exact: true })).toBeVisible();
  await expect(admin.getByTestId('auth-confirm')).toHaveCount(0);
  await admin.getByTestId('auth-password').fill(ADMIN_PASSWORD);
  await admin.getByTestId('auth-submit').click();
  await expect(admin.getByRole('heading', { name: 'Events', exact: true })).toBeVisible();
});

test('admin: create event and index the sample folder', async () => {
  test.setTimeout(11 * 60_000);
  await admin.goto('/admin/#/events');
  await admin.getByTestId('event-create-name').fill(EVENT_NAME);
  await admin.getByRole('button', { name: 'Google Drive…' }).click();
  const picker = admin.getByRole('dialog', { name: 'Google Drive' });
  await picker.getByRole('combobox', { name: 'Connection' }).selectOption('rclone');
  await picker.getByLabel('Mounted photo folder').fill(PHOTOS);
  await picker.getByRole('button', { name: 'Use mounted folder' }).click();
  await expect(admin.getByTestId('event-create-folder')).toHaveValue(PHOTOS);
  await admin.getByTestId('event-create-password').fill(EVENT_PASSWORD);
  await admin.getByTestId('event-create-submit').click();
  await expect(admin.getByTestId('event-create-error')).toHaveCount(0);

  const card = admin.getByTestId('event-card').filter({ hasText: EVENT_NAME });
  await expect(card).toContainText(`/e/${SLUG}/`);
  eventId = Number(await card.getAttribute('data-event-id'));
  await card.click();
  await expect(admin.getByRole('heading', { name: EVENT_NAME, exact: true })).toBeVisible();

  // Enabled once the face models have loaded.
  await expect(admin.getByTestId('index-start')).toBeEnabled({ timeout: 120_000 });
  await admin.getByTestId('index-start').click();
  const status = admin.getByTestId('index-status');
  await expect(status).toContainText('Done', { timeout: 10 * 60_000 });
  await expect(status).toContainText(`${PHOTO_TOTAL} photos`);
  await expect(admin.getByTestId('index-errors-toggle')).toHaveCount(0);
});

test('the event theme follows the guest link independently of the dashboard', async () => {
  await guest.goto(`/e/${SLUG}/`);
  await expect(guest.locator('html')).toHaveAttribute('data-theme', 'ledger');
  await admin.goto('/admin/#/settings');
  await admin.getByRole('radio', { name: 'Limon' }).check();
  await admin.reload();
  await expect(admin.locator('html')).toHaveAttribute('data-theme', 'limon');
  await eventSettings();
  await saved(() => admin.getByRole('radio', { name: 'Nocturne' }).check());
  await admin.reload();
  await eventSettings();
  await expect(admin.getByRole('radio', { name: 'Nocturne' })).toBeChecked();
  await guest.reload();
  await expect(guest.locator('html')).toHaveAttribute('data-theme', 'nocturne');
  await expect(admin.locator('html')).toHaveAttribute('data-theme', 'limon');
  await expect(guest.getByRole('radio')).toHaveCount(0);
});

test('guest: wrong password then enter', async () => {
  await guest.goto(`/e/${SLUG}/`);
  await expect(guest.getByRole('heading', { name: EVENT_NAME, exact: true })).toBeVisible();
  await guest.getByTestId('enter-name').fill(GUEST_NAME);
  await guest.getByTestId('enter-password').fill('not-the-password');
  await guest.getByTestId('enter-submit').click();
  await expect(guest.getByTestId('enter-error')).toHaveText("That password isn't right.");

  await guest.getByTestId('enter-password').fill(EVENT_PASSWORD);
  await guest.getByTestId('enter-submit').click();
  await expect(guest.getByRole('heading', { name: 'Take a selfie to find your photos', exact: true })).toBeVisible();
  // The fake camera is live, so the capture button shows and the upload is the secondary way in.
  await expect(guest.getByTestId('selfie-capture')).toBeVisible();
});

test('guest: selfie upload finds photos', async () => {
  // The search takes a fraction of a second, so record every status text the page shows
  // rather than hoping a poll lands inside that window.
  await guest.evaluate(() => {
    const seen: string[] = [];
    (window as unknown as { __selfieStatus: string[] }).__selfieStatus = seen;
    new MutationObserver(() => {
      const text = document.querySelector('[data-testid="selfie-status"]')?.textContent;
      if (text && seen[seen.length - 1] !== text) seen.push(text);
    }).observe(document.body, { subtree: true, childList: true, characterData: true });
  });
  await guest.getByTestId('selfie-file').setInputFiles(SELFIE);

  await expect(guest.getByTestId('tab-mine')).toHaveAttribute('aria-selected', 'true', { timeout: 30_000 });
  await gridSettled(guest);
  expect(await tiles(guest).count()).toBeGreaterThanOrEqual(20);
  const seen = await guest.evaluate(() => (window as unknown as { __selfieStatus?: string[] }).__selfieStatus ?? []);
  expect(seen).toContain('Finding your photos…');

  // Thumbnails arrive in batches, only near the screen, and each tile shows its copy from memory.
  await expect(tiles(guest).first().locator('img')).toHaveClass(/is-loaded/);
  await expect(tiles(guest).first().locator('img')).toHaveAttribute('src', /^blob:/);
  await expect
    .poll(() => guest.locator('[data-testid="photo-tile"] img.is-loaded').count())
    .toBeGreaterThanOrEqual(12);
});

test('guest: show more / fewer keep the grid populated', async () => {
  const base = await photoCount(guest);
  expect(base).toBeGreaterThanOrEqual(20);

  await reloadsGrid(guest, { scope: 'mine', adjust: 1 }, async () => {
    await guest.getByTestId('show-more').click();
    // The current grid stays up (dimmed) while the new result loads.
    expect(await tiles(guest).count()).toBeGreaterThan(0);
  });
  const more = await photoCount(guest);
  expect(more).toBeGreaterThanOrEqual(base);
  await expect(tiles(guest)).toHaveCount(Math.min(more, 60));

  await reloadsGrid(guest, { scope: 'mine', adjust: 0 }, () => guest.getByTestId('show-fewer').click());
  await reloadsGrid(guest, { scope: 'mine', adjust: -1 }, async () => {
    await guest.getByTestId('show-fewer').click();
    expect(await tiles(guest).count()).toBeGreaterThan(0);
  });
  const fewer = await photoCount(guest);
  expect(fewer).toBeGreaterThan(0);
  expect(fewer).toBeLessThanOrEqual(base);
  await expect(tiles(guest)).toHaveCount(Math.min(fewer, 60));

  // Back to the default, so the rest of the story sees the normal result.
  await reloadsGrid(guest, { scope: 'mine', adjust: 0 }, () => guest.getByTestId('show-more').click());
  expect(await photoCount(guest)).toBe(base);
});

test('guest: all photos tab pages', async () => {
  await reloadsGrid(guest, { scope: 'all' }, () => guest.getByTestId('tab-all').click());
  await expect(guest.getByTestId('tab-all')).toHaveAttribute('aria-selected', 'true');
  await expect(guest.getByTestId('photo-count')).toHaveText(`${PHOTO_TOTAL} photos`);
  await expect(tiles(guest)).toHaveCount(60);

  await guest.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight));
  await expect(tiles(guest)).toHaveCount(120);
  await expect(guest.getByTestId('photo-count')).toHaveText(`${PHOTO_TOTAL} photos`);
});

test('guest: thumbnails travel in batches and are kept on the device', async () => {
  /** Reloads at the top of the page, then lets "Your photos" and "All photos" load their first screen. */
  const visit = async () => {
    await guest.evaluate(() => window.scrollTo(0, 0));
    await guest.reload();
    await expect(guest.getByTestId('tab-mine')).toHaveAttribute('aria-selected', 'true');
    await gridSettled(guest);
    await expect.poll(() => thumbsPending(guest)).toBe(0);
    await reloadsGrid(guest, { scope: 'all' }, () => guest.getByTestId('tab-all').click());
    await expect.poll(() => loadedThumbs(guest).count()).toBeGreaterThanOrEqual(12);
    // Loaded and stored, so the next visit can take every one of them from the device.
    await expect.poll(() => thumbsPending(guest)).toBe(0);
  };

  const requests = recordRequests(guest);
  try {
    await visit();
    expect(requests.urls.filter(isBatchRequest).length, 'thumbnail batch requests').toBeLessThanOrEqual(3);
    expect(requests.urls.filter(isSingleThumbRequest), 'single-thumbnail requests').toEqual([]);

    requests.urls.length = 0;
    await visit();
    expect(requests.urls.filter(isBatchRequest), 'batch requests on a return visit').toEqual([]);
    expect(requests.urls.filter(isSingleThumbRequest), 'single-thumbnail requests on a return visit').toEqual([]);
  } finally {
    requests.stop();
  }
});

test('guest: viewer and single download', async () => {
  await reloadsGrid(guest, { scope: 'mine', adjust: 0 }, () => guest.getByTestId('tab-mine').click());
  await tiles(guest).first().click();
  const viewer = guest.getByTestId('viewer');
  await expect(viewer).toBeVisible();

  const image = viewer.locator('img.viewer-img');
  const first = await image.getAttribute('src');
  expect(first).toMatch(/\/photos\/\d+\/preview$/);
  await guest.getByTestId('viewer-next').click();
  await expect(image).not.toHaveAttribute('src', first!);

  const download = guest.waitForEvent('download');
  await guest.getByTestId('viewer-download').click();
  expect((await download).suggestedFilename()).toMatch(/\.jpg$/i);

  await guest.getByTestId('viewer-close').click();
  await expect(viewer).toHaveCount(0);
});

test('guest: select six and download zip', async () => {
  const menu = guest.getByRole('button', { name: 'Album menu' });
  await menu.click();
  const sheet = guest.getByRole('dialog', { name: 'Album menu' });
  await expect(sheet.getByRole('button', { name: 'Close' })).toBeFocused();
  await guest.keyboard.press('Shift+Tab');
  await expect(sheet.getByRole('button', { name: 'Retake selfie' })).toBeFocused();
  await guest.keyboard.press('Tab');
  await expect(sheet.getByRole('button', { name: 'Close' })).toBeFocused();
  await guest.keyboard.press('Escape');
  await expect(menu).toBeFocused();
  await guest.getByTestId('select-toggle').click();
  await expect(guest.getByRole('navigation', { name: 'Gallery' })).toHaveCount(0);
  await expect(guest.getByRole('button', { name: 'Done' })).toBeVisible();
  await expect(guest.locator('.gallery .topbar')).toBeHidden();
  await expect(guest.locator('.gallery .toolbar')).toBeHidden();
  await expect(guest.getByTestId('download-selected')).toBeVisible();
  for (let i = 0; i < 6; i++) await tiles(guest).nth(i).click();
  await expect(guest.getByTestId('selected-count')).toHaveText('6 selected');
  const count = await guest.getByTestId('selected-count').boundingBox();
  const button = await guest.getByTestId('download-selected').boundingBox();
  if (!count || !button) throw new Error('Missing mobile selection controls');
  expect(count.x + count.width).toBeLessThanOrEqual(button.x);
  expect(count.y + count.height / 2).toBeGreaterThanOrEqual(button.y);
  expect(count.y + count.height / 2).toBeLessThanOrEqual(button.y + button.height);
  await expect(guest.getByTestId('download-selected')).toBeInViewport({ ratio: 1 });

  const download = guest.waitForEvent('download');
  await guest.getByTestId('download-selected').click();
  const zip = await download;
  expect(zip.suggestedFilename()).toBe(`${SLUG}-photos.zip`);
  const bytes = readFileSync(await zip.path());
  expect(bytes.subarray(0, 2).toString('latin1')).toBe('PK');
  expect(zipNames(bytes)).toHaveLength(6);
  await expect(guest.getByRole('navigation', { name: 'Gallery' })).toBeVisible();
});

test('guest: session survives reload', async () => {
  await guest.reload();
  await expect(guest.getByTestId('tab-mine')).toHaveAttribute('aria-selected', 'true');
  await expect.poll(() => tiles(guest).count()).toBeGreaterThanOrEqual(20);
  await gridSettled(guest);
  await expect(guest.getByTestId('enter-password')).toHaveCount(0);
});

test('admin: live shows the guest and the log has entries', async () => {
  await admin.goto('/admin/#/live');
  await expect(admin.getByTestId('live-row').filter({ hasText: GUEST_NAME })).toBeVisible();

  await admin.goto('/admin/#/log');
  const person = admin.getByTestId('log-person').filter({ hasText: GUEST_NAME }).first();
  await expect(person).toBeVisible();
  await expect(admin.getByTestId('log-row')).toHaveCount(0);
  await admin.getByTestId('log-search').fill(GUEST_NAME.toUpperCase());
  await person.getByRole('button').click();
  await expect(person.getByTestId('log-row').first()).toBeVisible();
  await admin.getByTestId('log-search').fill('');
  await admin.getByTestId('log-view-timeline').click();
  for (const kind of ['enter_failed', 'enter', 'search', 'view', 'download', 'zip']) {
    await expect(admin.locator(`[data-testid="log-row"][data-kind="${kind}"]`).first(), `a ${kind} entry`).toBeVisible();
  }
});

test('admin can review picks from Photos without losing selection or publishing on cancel', async () => {
  await admin.goto(eventUrl(eventId!));
  await admin.getByTestId('tab-photos').click();
  const panel = admin.getByTestId('photos-selection');
  await expect(panel).toBeHidden();
  const first = admin.getByTestId('admin-photo').first();
  await first.locator('.photo-select').click();
  await expect(panel).toBeInViewport();
  await admin.getByTestId('add-highlights').click();
  const picker = admin.getByRole('dialog', { name: 'Choose highlights' });
  await expect(picker.getByTestId('highlight-option')).toHaveCount(1);
  await picker.getByRole('button', { name: 'Cancel' }).click();
  await expect(first.locator('.photo-select')).toHaveAttribute('aria-pressed', 'true');
  await admin.getByTestId('edit-highlights').click();
  await expect(picker.getByText('0 selected', { exact: true })).toBeVisible();
  await admin.keyboard.press('Escape');
  await expect(admin.getByTestId('edit-highlights')).toBeFocused();
  await admin.getByTestId('photos-clear').click();
  await expect(panel).toBeHidden();
  await admin.getByTestId('tab-settings').click();
  const nav = admin.getByRole('navigation', { name: 'Settings sections' });
  await nav.getByRole('button', { name: /Event details/ }).click();
  const name = admin.getByTestId('setting-name');
  await name.fill('Unfinished edit');
  await nav.getByRole('button', { name: /Gallery/ }).click();
  await expect(admin.getByLabel('Show highlights')).toBeInViewport();
  await nav.getByRole('button', { name: /Event details/ }).click();
  await expect(name).toHaveValue('Unfinished edit');
  await name.fill(EVENT_NAME);
});

test('admin highlights reach the guest gallery and can be hidden without losing the picks', async () => {
  await expect(guest.getByTestId('tab-highlights')).toHaveCount(0);
  await eventSettings();
  const toggle = admin.getByLabel('Show highlights');
  await expect(toggle).not.toBeChecked();
  await admin.getByRole('button', { name: 'Choose photos', exact: true }).click();
  const choices = admin.getByTestId('highlight-option');
  async function pick(index: number) {
    const choice = choices.nth(index);
    await choice.click();
    await expect(choice).toHaveAttribute('aria-pressed', 'true');
    const id = await choice.getAttribute('data-photo-id');
    const path = await choice.locator('img').getAttribute('alt');
    if (!id || !path) throw new Error('Missing photo ID or filename');
    return { id, path };
  }
  const first = await pick(2);
  const picker = admin.getByRole('dialog', { name: 'Choose highlights' });
  await picker.getByRole('button', { name: 'Next', exact: true }).click();
  await expect(choices.nth(2)).not.toHaveAttribute('data-photo-id', first.id);
  const second = await pick(5);
  await picker.getByRole('searchbox').fill(first.path);
  await expect(choices).toHaveCount(1);
  await expect(choices.first()).toHaveAttribute('aria-pressed', 'true');
  await picker.getByRole('button', { name: 'Enlarge ' + first.path }).click();
  await expect(picker.getByRole('button', { name: '✓ Selected' })).toBeVisible();
  await picker.getByRole('button', { name: 'Back to grid' }).click();
  await picker.getByRole('button', { name: 'Selected (2)' }).click();
  await expect(choices).toHaveCount(2);
  await picker.getByRole('button', { name: 'Save and enable' }).click();
  await expect(toggle).toBeChecked();
  await expect(toggle).toBeEnabled();
  await guest.reload();
  await reloadsGrid(guest, { scope: 'highlights' }, () => guest.getByTestId('tab-highlights').click());
  await expect(tiles(guest)).toHaveCount(2);
  const shown = await tiles(guest).evaluateAll((items) => items.map((item) => item.getAttribute('data-photo-id')));
  const expectedIds = [first.id, second.id].sort();
  expect(shown.sort()).toEqual(expectedIds);
  await guest.getByTestId('select-toggle').click();
  await guest.getByTestId('select-all').click();
  await expect(guest.getByTestId('selected-count')).toHaveText('2 selected');
  const downloaded: string[] = [];
  const collect = (file: import('@playwright/test').Download) => downloaded.push(file.suggestedFilename());
  guest.on('download', collect);
  await guest.getByTestId('download-selected').click();
  await expect.poll(() => downloaded.length).toBe(2);
  guest.off('download', collect);
  expect(downloaded.sort()).toEqual([first.path, second.path].map((path) => path.split('/').pop()).sort());
  await guest.getByRole('dialog', { name: 'Separate downloads' }).getByText('Done').click();
  await toggle.uncheck();
  await expect(toggle).toBeEnabled();
  await expect(toggle).not.toBeChecked();
  await eventSettings();
  await expect(admin.getByText('Edit highlights (2)')).toBeVisible();
  await expect(toggle).not.toBeChecked();
  await guest.reload();
  await expect(guest.getByTestId('tab-all')).toBeVisible();
  await expect(guest.getByTestId('tab-highlights')).toHaveCount(0);
  await toggle.check();
  await expect(toggle).toBeEnabled();
  const restored = await guest.request.get('/e/' + SLUG + '/api/photo-ids?scope=highlights');
  expect(restored.ok()).toBe(true);
  expect((await restored.json()).ids.map(String).sort()).toEqual(expectedIds);
  await toggle.uncheck();
  await expect(toggle).toBeEnabled();
});

test('admin: turning off All photos hides the tab for the guest', async () => {
  await eventSettings();
  const allowAll = admin.getByTestId('setting-allow-all');
  await expect(allowAll).toBeChecked();
  await saved(() => allowAll.uncheck());
  await guest.reload();
  // With nothing to switch to, the tabs give way to a plain heading.
  await expect(guest.getByTestId('mine-heading')).toHaveText('My photos');
  await expect(guest.getByRole('navigation', { name: 'Gallery' }).getByRole('tab', { name: 'My photos' })).toBeInViewport();
  await expect(guest.getByTestId('tab-all')).toHaveCount(0);

  await saved(() => allowAll.check());
  await guest.reload();
  await expect(guest.getByTestId('tab-all')).toBeVisible();
  await expect(guest.getByTestId('mine-heading')).toHaveCount(0);
});

test('admin: downloads set to none hides guest download controls', async () => {
  await eventSettings();
  const mode = admin.getByTestId('setting-download-mode');
  await expect(mode).toHaveValue('originals');
  await saved(async () => void (await mode.selectOption('none')));
  await guest.reload();
  await expect(guest.getByTestId('tab-mine')).toBeVisible();
  await gridSettled(guest);
  await expect(guest.getByTestId('select-toggle')).toHaveCount(0);
  await tiles(guest).first().click();
  await expect(guest.getByTestId('viewer')).toBeVisible();
  await expect(guest.getByTestId('viewer-download')).toHaveCount(0);
  await guest.getByTestId('viewer-close').click();

  await saved(async () => void (await mode.selectOption('originals')));
  await guest.reload();
  await expect(guest.getByTestId('select-toggle')).toBeVisible();
});

test('admin: a photo marked not shared leaves the guest gallery and comes back', async () => {
  test.setTimeout(120_000);
  // The page's first heartbeat sets the revision it compares later ones against.
  const firstBeat = guest.waitForResponse((r) => r.url().endsWith('/api/heartbeat'));
  await guest.reload();
  await reloadsGrid(guest, { scope: 'all' }, () => guest.getByTestId('tab-all').click());
  expect((await firstBeat).headers()['x-exclusion-rev']).toMatch(/^\d+$/);
  const first = Number(await tiles(guest).first().getAttribute('data-photo-id'));
  const second = Number(await tiles(guest).nth(1).getAttribute('data-photo-id'));

  // Before: every route serves the photo.
  const api = `/e/${SLUG}/api`;
  for (const route of ['thumb', 'preview', 'download']) {
    expect((await guest.request.get(`${api}/photos/${first}/${route}`)).status(), route).toBe(200);
  }

  await admin.goto(eventUrl(eventId!));
  await admin.getByTestId('tab-photos').click();
  const photos = admin.getByTestId('admin-photo');
  // Both lists are ordered by path, so the first photo is the same one.
  await expect(photos.first()).toHaveAttribute('data-photo-id', String(first));
  await photos.first().hover();
  await photos.first().getByTestId('photo-toggle').click();
  await expect(photos.first()).toHaveAttribute('data-excluded', 'true');
  await expect(admin.getByTestId('photos-summary')).toHaveText(`${PHOTO_TOTAL} photos · 1 not shared`);

  // No reload: the open guest page learns of it on its next heartbeat (15 s).
  await expect(guest.locator(`[data-testid="photo-tile"][data-photo-id="${first}"]`)).toHaveCount(0, { timeout: 25_000 });
  await expect(guest.getByTestId('photo-count')).toHaveText(`${PHOTO_TOTAL - 1} photos`);
  await expect(tiles(guest).first()).toHaveAttribute('data-photo-id', String(second));

  // A batch reports it absent (length 0), and a batch with an absent photo is not cached.
  // Wire format: `KST1`, count (u16), then records of id (u64), length (u32) and the JPEG, big-endian.
  const batch = await guest.request.get(`${api}/thumbs?ids=${first},${second}`);
  expect(batch.status()).toBe(200);
  expect(batch.headers()['cache-control']).toBe('private, no-store');
  const body = await batch.body();
  expect(body.subarray(0, 4).toString('latin1')).toBe('KST1');
  expect(body.readUInt16BE(4)).toBe(2);
  expect(Number(body.readBigUInt64BE(6))).toBe(first);
  expect(body.readUInt32BE(14), 'length of the excluded photo').toBe(0);
  expect(Number(body.readBigUInt64BE(18))).toBe(second);
  const secondLength = body.readUInt32BE(26);
  expect(secondLength, 'length of the shared photo').toBeGreaterThan(0);
  expect(body.length).toBe(30 + secondLength);

  // By id, the server answers exactly as for a photo that never existed.
  for (const route of ['thumb', 'preview', 'download']) {
    const gone = await guest.request.get(`${api}/photos/${first}/${route}`);
    const never = await guest.request.get(`${api}/photos/99999999/${route}`);
    expect(gone.status(), route).toBe(404);
    expect(await gone.text(), route).toBe(await never.text());
  }
  const zip = await guest.request.post(`${api}/zip`, { form: { ids: `${first},${second}` } });
  expect(zipNames(await zip.body())).toHaveLength(1);

  await guest.reload();
  await reloadsGrid(guest, { scope: 'all' }, () => guest.getByTestId('tab-all').click());
  await expect(guest.getByTestId('photo-count')).toHaveText(`${PHOTO_TOTAL - 1} photos`);

  // Bulk: tiles 2..4 by shift-click range, then the "Not shared" filter and share all again.
  await photos.nth(1).click();
  await photos.nth(3).click({ modifiers: ['Shift'] });
  await admin.getByTestId('photos-exclude-selected').click();
  await expect(admin.getByTestId('photos-summary')).toHaveText(`${PHOTO_TOTAL} photos · 4 not shared`);
  await admin.getByTestId('photos-filter').selectOption('excluded');
  await expect(photos).toHaveCount(4);
  await admin.getByTestId('photos-select-page').click();
  await admin.getByTestId('photos-include-selected').click();
  await expect(admin.getByTestId('photos-summary')).toHaveText(`${PHOTO_TOTAL} photos`);
  await guest.reload();
  await reloadsGrid(guest, { scope: 'all' }, () => guest.getByTestId('tab-all').click());
  await expect(guest.getByTestId('photo-count')).toHaveText(`${PHOTO_TOTAL} photos`);
  expect((await guest.request.get(`${api}/photos/${first}/thumb`)).status()).toBe(200);
});

test('admin: a photo marked not shared leaves the guest\'s own photos', async () => {
  await reloadsGrid(guest, { scope: 'mine', adjust: 0 }, () => guest.getByTestId('tab-mine').click());
  const before = await photoCount(guest);
  const mine = Number(await tiles(guest).first().getAttribute('data-photo-id'));
  const set = (excluded: boolean) =>
    admin.request.post(`/admin/api/events/${eventId}/photos/exclusion`, { data: { excluded, photo_ids: [mine], folder: null } });
  expect((await set(true)).ok()).toBe(true);
  await guest.reload();
  await gridSettled(guest);
  expect(await photoCount(guest)).toBe(before - 1);
  await expect(guest.locator(`[data-photo-id="${mine}"]`)).toHaveCount(0);
  expect((await set(false)).ok()).toBe(true);
  await guest.reload();
  await gridSettled(guest);
  expect(await photoCount(guest)).toBe(before);
});

test('admin: revoke sends the guest back to the password page', async () => {
  await guest.reload();
  await expect(guest.getByTestId('tab-mine')).toBeVisible();

  await admin.goto(eventUrl(eventId!));
  await admin.getByTestId('tab-guests').click();
  const row = admin.getByTestId('guest-row').filter({ hasText: GUEST_NAME });
  await expect(row).toHaveAttribute('data-revoked', 'false');
  await row.getByTestId('guest-revoke').click();
  await expect(row).toHaveAttribute('data-revoked', 'true');

  // No reload: the open gallery's next heartbeat (every 15 s) is refused and it returns to
  // the password form by itself.
  await expect(guest.getByTestId('enter-password')).toBeVisible({ timeout: 25_000 });
  await expect(guest.getByTestId('enter-submit')).toBeVisible();
});

test('admin: phone destinations and event sections fit at 320 and 390 px', async () => {
  const phone = await adminCtx.newPage();
  await phone.setViewportSize({ width: 390, height: 844 });
  const fits = async (what: string) => {
    for (const width of [320, 390]) {
      await phone.setViewportSize({ width, height: 844 });
      const scroll = await phone.evaluate(() => document.documentElement.scrollWidth);
      expect(scroll, `${what}: page width ${scroll} > viewport ${width}`).toBeLessThanOrEqual(width);
    }
  };
  try {
    await phone.goto('/admin/#/events');
    await expect(phone.getByTestId('event-card').first()).toBeVisible();
    await expect(phone.getByTestId('event-create-submit')).toBeHidden();
    await phone.setViewportSize({ width: 900, height: 844 });
    await phone.getByTestId('new-event').click();
    await phone.getByTestId('event-create-name').fill('Unfinished event');
    await phone.setViewportSize({ width: 320, height: 844 });
    await expect(phone.getByTestId('event-create-name')).toBeHidden();
    await expect(phone.getByTestId('event-card').first()).toBeVisible();
    await phone.setViewportSize({ width: 900, height: 844 });
    await expect(phone.getByTestId('event-create-name')).toHaveValue('Unfinished event');
    await phone.setViewportSize({ width: 390, height: 844 });
    for (const [id, heading] of [['events', 'Events'], ['live', 'Live now'], ['log', 'Access log'], ['settings', 'App settings']]) {
      const link = phone.getByRole('navigation', { name: 'Dashboard' }).getByTestId(`nav-${id}`);
      await link.click();
      await expect(link).toHaveAttribute('aria-current', 'page');
      await expect(phone.getByRole('heading', { name: heading, exact: true })).toBeVisible();
      if (id === 'log') {
        await phone.getByTestId('log-person').first().getByRole('button').click();
        await expect(phone.getByTestId('log-row').first()).toBeVisible();
      }
      await fits(heading);
    }
    await phone.getByRole('button', { name: 'More' }).click();
    const sheet = phone.getByRole('dialog', { name: 'More' });
    await expect(sheet.getByRole('link', { name: /Dashboard theme/ })).toBeVisible();
    await expect(sheet.getByTestId('logout')).toBeVisible();
    await sheet.getByRole('button', { name: 'Close' }).click();
    await expect(phone.getByRole('button', { name: 'More' })).toBeFocused();
    await phone.goto(eventUrl(eventId!));
    await expect(phone.getByRole('heading', { name: EVENT_NAME })).toBeVisible();
    for (const tab of ['indexing', 'photos', 'uploads', 'sharing', 'settings', 'guests']) {
      await phone.getByTestId(`tab-${tab}`).click();
      await expect(phone.getByTestId(`tab-${tab}`)).toHaveAttribute('aria-selected', 'true');
      await expect(phone.getByTestId('event-counts')).toHaveCount(tab === 'indexing' ? 1 : 0);
      await expect(phone.getByTestId('event-folder')).toHaveCount(tab === 'indexing' ? 1 : 0);
      if (tab === 'photos') await expect(phone.getByTestId('admin-photo').first()).toBeVisible();
      if (tab === 'guests') await expect(phone.getByTestId('guest-row').first()).toBeVisible();
      await fits(`event ${tab} tab`);
    }
    await phone.getByRole('link', { name: 'Back to events' }).click();
    await expect(phone.getByTestId('nav-events')).toHaveAttribute('aria-current', 'page');
  } finally {
    await phone.close();
  }
});

test('public port hides admin by default', async () => {
  const page = await guestCtx.newPage();
  try {
    const page404 = await page.goto('http://localhost:8481/admin/');
    expect(page404?.status()).toBe(404);
    const api = await page.request.get('http://localhost:8481/admin/api/state');
    expect(api.status()).toBe(404);
  } finally {
    await page.close();
  }
});

test('only the dashboard listener offers folder browsing', async () => {
  const page = await adminCtx.newPage();
  const expose = async (value: boolean) => {
    const result = await admin.request.patch('/admin/api/settings', { data: { expose_admin: value } });
    expect(result.ok()).toBe(true);
  };
  try {
    await page.goto(ADMIN + '/admin/#/events');
    await page.getByTestId('new-event').click();
    const folder = page.getByTestId('event-create-folder');
    await folder.fill(dirname(PHOTOS));
    await page.getByRole('button', { name: 'Browse folders…' }).click();
    const dialog = page.getByRole('dialog');
    await dialog.getByRole('button', { name: 'photos', exact: true }).click();
    await expect(dialog.getByText(PHOTOS, { exact: true })).toBeVisible();
    await dialog.getByRole('button', { name: 'Use this folder' }).click();
    await expect(folder).toHaveValue(PHOTOS);
    await expose(true);
    await page.goto(GUEST + '/admin/#/events');
    await page.getByTestId('new-event').click();
    await expect(page.getByTestId('event-create-name')).toBeFocused();
    await folder.fill(PHOTOS);
    await expect(folder).toHaveValue(PHOTOS);
    await expect(page.getByRole('button', { name: /Browse folders|Windows picker/ })).toHaveCount(0);
    expect((await page.request.post(GUEST + '/admin/api/folders', { data: {} })).status()).toBe(404);
  } finally {
    await expose(false);
    await page.close();
  }
});

test('guest: a phone asks for the phone cover', async ({ browser }) => {
  const list = await admin.request.get(`/admin/api/events/${eventId}/photos?offset=0&limit=1`);
  expect(list.ok()).toBe(true);
  const cover: number = (await list.json()).items[0].id;
  expect((await admin.request.patch(`/admin/api/events/${eventId}`, { data: { cover_photo_id: cover } })).ok()).toBe(true);

  /** Opens the landing page in a fresh window of this size; returns the query of every cover request and the cover's width. */
  const landing = async (width: number, height: number) => {
    const ctx = await browser.newContext({ viewport: { width, height }, baseURL: GUEST });
    try {
      const page = await ctx.newPage();
      const requests = recordRequests(page);
      await page.goto(`/e/${SLUG}/`);
      const img = page.getByTestId('cover').locator('img');
      await expect.poll(() => img.evaluate((el: HTMLImageElement) => el.complete && el.naturalWidth)).toBeGreaterThan(0);
      const naturalWidth = await img.evaluate((el: HTMLImageElement) => el.naturalWidth);
      const queries = requests.urls.map((u) => new URL(u)).filter((u) => u.pathname === `/e/${SLUG}/api/cover`).map((u) => u.search);
      if (width === 390) {
        await page.getByRole('button', { name: 'View event cover' }).click();
        const viewer = page.getByRole('dialog', { name: 'Photo viewer' });
        await expect(viewer.getByRole('button', { name: 'Zoom' })).toBeEnabled();
        const enlarged = viewer.getByRole('img');
        await expect(enlarged).toHaveAttribute('src', /\/api\/cover$/);
        await expect.poll(() => enlarged.evaluate(el => el.clientHeight)).toBeGreaterThan(height / 2);
        await viewer.getByRole('button', { name: 'Close' }).click();
        await expect(page.getByTestId('enter-name')).toBeVisible();
      }
      return { queries, naturalWidth };
    } finally {
      await ctx.close();
    }
  };

  const phone = await landing(390, 844);
  expect(phone.queries).toContain('?size=phone');
  expect(phone.queries, 'the full-size cover on a phone').not.toContain('');

  const computer = await landing(1280, 800);
  expect(computer.queries).toContain('');
  expect(computer.queries, 'the phone cover on a computer').not.toContain('?size=phone');
  // The phone copy is 720 px wide, or the preview itself when that is no wider (as the 250 px
  // sample photos are).
  expect(phone.naturalWidth).toBe(Math.min(computer.naturalWidth, 720));
});

/** For a tunnel-only run: the admin and the event exist even when the story above did not run. */
async function ensureAdminAndEvent(): Promise<number> {
  const req = admin.request;
  const state = await (await req.get('/admin/api/state')).json();
  if (state.needs_setup) {
    expect((await req.post('/admin/api/setup', { data: { password: ADMIN_PASSWORD } })).ok()).toBe(true);
  } else if (!state.authenticated) {
    expect((await req.post('/admin/api/login', { data: { password: ADMIN_PASSWORD } })).ok()).toBe(true);
  }
  const events: { id: number; slug: string }[] = await (await req.get('/admin/api/events')).json();
  const found = events.find((e) => e.slug === SLUG);
  if (found) return found.id;
  const created = await req.post('/admin/api/events', { data: { name: EVENT_NAME, photo_dir: PHOTOS, password: EVENT_PASSWORD } });
  expect(created.ok()).toBe(true);
  return (await created.json()).id;
}

async function status(url: string): Promise<number> {
  try {
    return (await fetch(url, { signal: AbortSignal.timeout(10_000) })).status;
  } catch {
    return 0; // DNS for a fresh trycloudflare name can take a while to appear.
  }
}

test('@tunnel admin: start public link serves the guest page', async () => {
  test.setTimeout(5 * 60_000);
  eventId = await ensureAdminAndEvent();
  await admin.goto(eventUrl(eventId));
  await admin.getByTestId('tab-sharing').click();
  await admin.getByTestId('tunnel-start').click();

  const link = admin.getByTestId('share-link');
  await expect(link).toBeVisible({ timeout: 120_000 });
  const text = (await link.textContent())!.trim();
  expect(text).toMatch(new RegExp(`^https:\\/\\/[a-z0-9-]+\\.trycloudflare\\.com\\/e\\/${SLUG}\\/$`));
  const origin = new URL(text).origin;

  try {
    await expect
      .poll(() => status(`${origin}/e/${SLUG}/api/event`), { timeout: 90_000, intervals: [2_000] })
      .toBe(200);
    expect(await status(`${origin}/admin/`)).toBe(404);
  } finally {
    await admin.getByTestId('tunnel-stop').click();
    await expect(admin.getByTestId('tunnel-start')).toBeVisible({ timeout: 30_000 });
  }
});

// Last: from here on image addresses carry `?v=1`, which the tests above do not expect.
test('admin: rebuilding thumbnails keeps the gallery up and refreshes phones', async () => {
  test.setTimeout(10 * 60_000);
  // The guest was signed out above: back in, with the gallery open.
  await guest.goto(`/e/${SLUG}/`);
  await guest.getByTestId('enter-name').fill(GUEST_NAME);
  await guest.getByTestId('enter-password').fill(EVENT_PASSWORD);
  await guest.getByTestId('enter-submit').click();
  await guest.getByTestId('selfie-file').setInputFiles(SELFIE);
  await expect(guest.getByTestId('tab-mine')).toHaveAttribute('aria-selected', 'true', { timeout: 30_000 });
  await gridSettled(guest);
  await expect.poll(() => loadedThumbs(guest).count()).toBeGreaterThanOrEqual(12);
  const api = `/e/${SLUG}/api`;
  const photo = Number(await tiles(guest).first().getAttribute('data-photo-id'));
  const SOI = [0xff, 0xd8];

  await admin.goto(eventUrl(eventId!));
  await admin.getByTestId('tab-indexing').click();
  await admin.getByTestId('rebuild-start').click();
  await admin.getByTestId('rebuild-confirm').click();
  const progress = admin.getByTestId('rebuild-status');
  await expect(progress).toBeVisible();
  // Until it ends, the open gallery keeps showing its thumbnails, and batches and previews are
  // served whole while their files are replaced.
  const deadline = Date.now() + 8 * 60_000;
  let line = '';
  for (;;) {
    line = (await progress.textContent()) ?? '';
    if (line.startsWith('Thumbnails rebuilt')) break;
    expect(line).not.toMatch(/^Rebuild (stopped|cancelled)/);
    expect(await loadedThumbs(guest).count(), 'loaded guest tiles during the rebuild').toBeGreaterThanOrEqual(12);

    // One-record batch: `KST1`, count, then id (u64), length (u32) and the JPEG at byte 18.
    const batch = await guest.request.get(`${api}/thumbs?ids=${photo}`);
    expect(batch.status(), 'batch during the rebuild').toBe(200);
    const body = await batch.body();
    expect(body.readUInt32BE(14), 'thumbnail length during the rebuild').toBeGreaterThan(0);
    expect([...body.subarray(18, 20)], 'thumbnail JPEG during the rebuild').toEqual(SOI);
    const preview = await guest.request.get(`${api}/photos/${photo}/preview`);
    expect(preview.status(), 'preview during the rebuild').toBe(200);
    expect([...(await preview.body()).subarray(0, 2)], 'preview JPEG during the rebuild').toEqual(SOI);

    expect(Date.now(), 'the rebuild finished in time').toBeLessThan(deadline);
    await admin.waitForTimeout(500);
  }
  expect(line, 'every photo rebuilt, none skipped').toBe(`Thumbnails rebuilt · ${PHOTO_TOTAL.toLocaleString('en')} photos`);
  expect(await loadedThumbs(guest).count(), 'loaded guest tiles after the rebuild').toBeGreaterThanOrEqual(12);

  expect((await (await guest.request.get(`${api}/event`)).json()).derivative_rev).toBe(1);

  // After a reload the page asks for the new copies, not the ones it has stored.
  const batch = guest.waitForRequest((r) => isBatchRequest(r.url()) && r.url().includes('&v=1'));
  await guest.reload();
  await batch;
  await gridSettled(guest);
  await expect.poll(() => loadedThumbs(guest).count()).toBeGreaterThanOrEqual(12);

  const preview = guest.waitForRequest((r) => r.url().includes('/preview?v=1'));
  await tiles(guest).first().click();
  await preview;
  const viewer = guest.getByTestId('viewer');
  await expect(viewer.locator('img.viewer-img')).toHaveAttribute('src', /\/photos\/\d+\/preview\?v=1$/);
  await guest.getByTestId('viewer-close').click();
  await expect(viewer).toHaveCount(0);
});

test('share folder asks for a name but not the event password, and only shows picks from Photos and People', async () => {
  await admin.goto(eventUrl(eventId!));
  await admin.getByTestId('tab-photos').click();
  const tile = admin.getByTestId('admin-photo').first();
  await tile.locator('.photo-select').click();
  const firstId = await tile.getAttribute('data-photo-id');
  const firstName = await tile.getAttribute('title');
  await admin.getByRole('button', { name: 'Add to share folder' }).click();
  const dialog = admin.getByRole('dialog');
  await dialog.getByLabel('Folder name').fill('Family portraits');
  await dialog.getByRole('button', { name: 'Create folder' }).click();
  const path = await dialog.getByRole('link', { name: 'Preview' }).getAttribute('href');
  expect(path).toMatch(/^\/s\/[\w-]+\/$/);
  await dialog.getByRole('button', { name: 'Done' }).click();
  await admin.getByTestId('tab-people').click();
  await admin.getByTestId('person-card').first().click();
  const personPhotos = admin.getByTestId('person-photo');
  await personPhotos.first().getByRole('button', { name: /^Enlarge / }).click();
  const preview = admin.getByRole('dialog', { name: 'Photo viewer' });
  await preview.getByRole('button', { name: 'Close' }).click();
  await expect(admin.getByRole('button', { name: 'Add to share folder' })).toBeDisabled();
  const portraits = personPhotos.locator('button[aria-pressed]');
  await portraits.first().waitFor();
  const different = portraits.filter({ hasNot: admin.getByAltText(firstName!, { exact: true }) }).first();
  await different.click();
  await admin.getByRole('button', { name: 'Add to share folder' }).click();
  await dialog.getByRole('combobox').selectOption({ index: 1 });
  await dialog.getByRole('button', { name: 'Add 1 photo' }).click();
  await expect(dialog.getByText('2 photos in this folder.', { exact: false })).toBeVisible();
  await dialog.getByRole('button', { name: 'Done' }).click();

  const visitor = await guestCtx.newPage();
  try {
    await visitor.goto(path!);
    await visitor.getByTestId('enter-name').fill('Folder Visitor');
    await expect(visitor.getByTestId('enter-password')).toHaveCount(0);
    await visitor.getByTestId('enter-submit').click();
    await expect(visitor.getByRole('heading', { name: 'Family portraits' })).toBeVisible();
    await expect(loadedThumbs(visitor)).toHaveCount(2);
    await expect(visitor.locator('[data-photo-id="' + firstId + '"]')).toBeVisible();
    await expect(visitor.getByRole('tab')).toHaveText(['Highlights', 'My photos', 'Shared photos']);
    await expect(visitor.getByTestId('enter-password')).toHaveCount(0);
    await admin.getByTestId('tab-sharing').click();
    const folders = admin.getByRole('region', { name: 'Share folders' });
    await folders.getByRole('button', { name: 'Manage' }).click();
    await folders.scrollIntoViewIfNeeded();
    await folders.getByLabel('Folder name').fill('Portraits');
    await folders.getByRole('button', { name: 'Rename' }).click();
    await expect(folders.getByRole('heading', { name: 'Portraits', exact: true })).toBeVisible();
    await expect(folders.getByRole('link', { name: 'Preview' })).toHaveAttribute('href', path!);
    await admin.setViewportSize({ width: 320, height: 720 });
    await folders.scrollIntoViewIfNeeded();
    expect(await admin.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    await folders.getByRole('button', { name: 'Photo ' + firstId, exact: true }).click();
    await folders.getByRole('button', { name: 'Remove 1 photo' }).click();
    await expect(folders.getByText('1 photo', { exact: true })).toBeVisible();
    await visitor.reload();
    await expect(loadedThumbs(visitor)).toHaveCount(1);
    await expect(visitor.locator('[data-photo-id="' + firstId + '"]')).toHaveCount(0);
    await folders.getByRole('button', { name: 'Revoke link' }).click();
    await dialog.getByRole('button', { name: 'Revoke and delete folder' }).click();
    await expect(folders.getByRole('heading', { name: 'Portraits', exact: true })).toHaveCount(0);
    await visitor.reload();
    await expect(visitor.getByText('This folder link is no longer active.')).toBeVisible();
  } finally {
    await visitor.close();
    await admin.setViewportSize({ width: 1280, height: 800 });
  }
});

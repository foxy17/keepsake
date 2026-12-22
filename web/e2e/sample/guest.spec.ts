import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { test, expect, type APIRequestContext, type Page, type Download } from '@playwright/test';

async function enter(page: Page, slug: string) {
  await page.goto('/e/' + slug + '/');
  await page.getByTestId('enter-name').fill('Sample guest');
  await page.getByTestId('enter-submit').click();
}

test('a lost final confirmation and one interrupted transfer leave 50 distinct receipts', async ({ page, browser, baseURL }) => {
  await enter(page, 'empty');
  await page.getByRole('navigation', { name: 'Gallery' }).getByRole('button', { name: 'Upload' }).click();
  await expect(page.getByTestId('upload-allowance')).toContainText('50 remaining');
  await expect(page.getByTestId('upload-allowance')).toContainText(/JPEG or PNG .*Up to \d+ MB each/);
  const attempts: string[] = [];
  await page.route('**/api/uploads', async (route) => {
    const req = route.request();
    if (req.method() !== 'POST') return route.continue();
    attempts.push(req.headers()['idempotency-key']);
    if (attempts.length === 12) return route.abort();
    if (attempts.length === 50) {
      // Browser interception omits file-backed parts. Submit the same file and ID before dropping the reply.
      const saved = await page.request.post(req.url(), {
        headers: { 'Idempotency-Key': attempts[49] },
        multipart: { photo: { name: 'duplicate.jpg', mimeType: 'image/jpeg', buffer: readFileSync(files[49]) } },
      });
      expect(saved.status()).toBe(201);
      return route.abort();
    }
    return route.continue();
  });
  const root = process.env.PF_SAMPLE_DIR!;
  const files = readdirSync(root).filter((n) => n.startsWith('card-')).map((n) => join(root, n));
  files.push(join(root, 'left', 'duplicate.jpg'), join(root, 'right', 'duplicate.jpg'));
  await page.getByTestId('upload-file').setInputFiles(files);
  await page.getByRole('button', { name: 'Retry 2 photos' }).click({ timeout: 30000 });
  await expect(page.locator('[data-state="done"]')).toHaveCount(50);
  expect(attempts.slice(50)).toEqual([attempts[11], attempts[49]]);
  const info = await (await page.request.get('/e/empty/api/uploads')).json();
  expect(info.used).toBe(50);
  expect(info.receipts).toHaveLength(50);
  expect(new Set(info.receipts.map((entry: { request_id: string }) => entry.request_id)).size).toBe(50);
  await page.reload();
  await page.getByTestId('empty-upload').click();
  await expect(page.getByText('Received · Pending approval')).toHaveCount(50);
  const other = await browser.newPage({ baseURL, viewport: { width: 390, height: 844 } });
  try {
    await enter(other, 'empty');
    await other.getByTestId('empty-upload').click();
    await expect(other.getByTestId('upload-allowance')).toContainText('50 remaining');
    await expect(other.getByText('Received · Pending approval')).toHaveCount(0);
    expect((await (await other.request.get('/e/empty/api/uploads')).json()).receipts ?? []).toEqual([]);
  } finally {
    await other.close();
  }
});

test('one and five picks download separately, six arrive in one ZIP', async ({ page }) => {
  await enter(page, 'sample');
  const help = page.getByRole('button', { name: 'Where did my photos go?' });
  const photos = page.getByTestId('photo-tile');
  const names = ['card-01.jpg', 'card-02.png', 'card-03.jpg', 'card-04.png', 'card-05.jpg', 'card-06.png'];
  const original = (name: string) => readFileSync(join(process.env.PF_SAMPLE_DIR!, name));
  for (const count of [1, 5, 6]) {
    await page.getByTestId('select-toggle').click();
    for (let i = 0; i < count; i++) await photos.nth(i).click();
    await help.click();
    await expect(page.getByText('for ' + (count === 1 ? 'one photo' : count + ' photos'), { exact: false })).toBeVisible();
    await expect(page.getByText(/Tap the ZIP to extract it/)).toHaveCount(count === 6 ? 1 : 0);
    await page.getByText('Got it').click();

    const downloads: Download[] = [];
    const capture = (file: Download) => downloads.push(file);
    page.on('download', capture);
    await page.getByTestId('download-selected').click();
    await expect.poll(() => downloads.length).toBe(count === 6 ? 1 : count);
    page.off('download', capture);
    if (count === 6) {
      expect(downloads[0].suggestedFilename()).toMatch(/\.zip$/);
      const zip = readFileSync(await downloads[0].path());
      for (const name of names) {
        expect(zip.includes(name)).toBe(true);
        expect(zip.includes(original(name))).toBe(true);
      }
      expect(zip.includes('card-07.jpg')).toBe(false);
    } else {
      expect(downloads.map((d) => d.suggestedFilename()).sort()).toEqual(names.slice(0, count));
      for (const file of downloads) expect(readFileSync(await file.path())).toEqual(original(file.suggestedFilename()));
      if (count > 1) {
        const sheet = page.getByRole('dialog', { name: 'Separate downloads' });
        await expect(sheet.getByRole('link')).toHaveCount(count);
        await sheet.getByRole('button', { name: 'View photo 2' }).click();
        const preview = page.getByRole('dialog', { name: 'Photo viewer' });
        await expect(preview.getByRole('button', { name: 'Zoom' })).toBeEnabled();
        await preview.getByRole('button', { name: 'Close' }).click();
        const retry = page.waitForEvent('download');
        await sheet.getByRole('link', { name: 'Download photo 2' }).click();
        expect((await retry).suggestedFilename()).toBe(names[1]);
        await sheet.getByText('Done').click();
      }
    }
  }
});

const admin = 'http://127.0.0.1:8480/admin/api';

async function sampleAdmin(request: APIRequestContext) {
  const state = await (await request.get(admin + '/state')).json();
  const auth = state.needs_setup ? '/setup' : '/login';
  expect((await request.post(admin + auth, { data: { password: 'sample-test-password' } })).ok()).toBe(true);
  const events = await (await request.get(admin + '/events')).json();
  return events.find((item: { slug: string }) => item.slug === 'sample');
}

test('a gallery-only guest sees the chosen highlights and Upload with All photos off', async ({ page, request }) => {
  const event = await sampleAdmin(request);
  const path = admin + '/events/' + event.id;
  const picks = [2, 4, 7];
  expect((await request.post(path + '/highlights', { data: { enabled: true, ids: picks } })).ok()).toBe(true);
  expect((await request.patch(path, { data: { allow_all_photos: false } })).ok()).toBe(true);
  await enter(page, 'sample');
  await expect(page.getByRole('heading', { name: 'Highlights' })).toBeVisible();
  const items = page.getByTestId('photo-tile');
  await expect(items).toHaveCount(3);
  expect(await items.evaluateAll((tiles) => tiles.map((el) => Number(el.getAttribute('data-photo-id'))))).toEqual(picks);
  await expect(page.getByTestId('tab-all')).toHaveCount(0);
  const dock = page.getByRole('navigation', { name: 'Gallery' });
  await expect(dock.getByRole('button', { name: 'Upload' })).toBeInViewport();
  expect((await page.request.get('/e/sample/api/photos/1/download')).status()).toBe(404);
  expect((await page.request.get('/e/sample/api/photos/2/download')).status()).toBe(200);
});

test('only the dashboard can diagnose originals and a changed domain stops a reminder', async ({ page }) => {
  const event = await sampleAdmin(page.request);
  const guest = await page.request.post('/admin/api/events/' + event.id + '/diagnostics');
  expect(guest.status()).toBe(404);
  const setOrigin = async (origin: string) => {
    expect((await page.request.post(admin + '/tunnel/origin', { data: { origin } })).ok()).toBe(true);
  };
  await setOrigin('https://gallery.invalid');
  await page.goto('http://127.0.0.1:8480/admin/#/events/' + event.id);
  await page.getByTestId('tab-sharing').click();
  await page.getByText('Gallery and upload diagnostics').click();
  await page.getByRole('button', { name: 'Run checks' }).click();
  await expect(page.getByText('Accepting local connections.')).toBeVisible();
  await expect(page.getByText('First 50 opened.')).toBeVisible();
  await expect(page.getByText('Write succeeded.')).toBeVisible();
  await page.getByText('After-event reminder').click();
  const field = page.getByLabel('Reminder message');
  const edited = 'Hi! ' + await field.inputValue();
  expect(edited).toContain('https://gallery.invalid/e/sample/');
  await field.fill(edited);
  await setOrigin('https://new.invalid');
  await expect(page.getByRole('button', { name: 'Copy reminder' })).toBeDisabled({ timeout: 20_000 });
  await expect(page.getByText(/Reset the draft before copying/)).toBeVisible();
  await expect(field).toHaveValue(edited);
});

test('enlarging and browsing preserves photo selection and returns to the enclosing dialog', async ({ page }) => {
  const event = await sampleAdmin(page.request);
  await page.goto('http://127.0.0.1:8480/admin/#/events/' + event.id);
  await page.getByTestId('tab-photos').click();
  const tiles = page.getByTestId('admin-photo');
  const first = tiles.first();
  await expect(first.getByTestId('photo-toggle')).toHaveText('Hide');
  await first.locator('.photo-select').click();
  const expand = first.getByRole('button', { name: /^Enlarge / });
  await expand.click();
  const viewer = page.getByRole('dialog', { name: 'Photo viewer' });
  await expect(viewer.getByRole('button', { name: 'Close' })).toBeInViewport({ ratio: 1 });
  const img = viewer.getByRole('img');
  await expect(img).toHaveAttribute('src', /\/preview$/);
  await viewer.getByRole('button', { name: 'Zoom' }).click();
  await expect.poll(() => img.evaluate(el => el.clientWidth)).toBeGreaterThan(320);
  await page.keyboard.press('ArrowRight');
  const nextId = await tiles.nth(1).getAttribute('data-photo-id');
  await expect(img).toHaveAttribute('src', new RegExp('/photos/' + nextId + '/preview$'));
  const thirdId = await tiles.nth(2).getAttribute('data-photo-id');
  await page.route('**/photos/' + thirdId + '/preview', route => route.fulfill({ status: 404 }));
  await viewer.getByRole('button', { name: 'Next photo' }).click();
  await expect(viewer.getByText(/Showing thumbnail/)).toBeVisible();
  await expect(img).toHaveAttribute('src', new RegExp('/photos/' + thirdId + '/thumb$'));
  await page.keyboard.press('Escape');
  await expect(viewer).toHaveCount(0);
  await expect(expand).toBeFocused();
  await expect(first).toHaveAttribute('data-excluded', 'false');
  await expect(page.getByTestId('photos-selected')).toHaveText('1 selected');

  await first.getByTestId('photo-analysis').click();
  const analysis = page.getByRole('dialog', { name: 'Photo analysis' });
  await analysis.getByRole('button', { name: /^Enlarge / }).click();
  await viewer.getByRole('button', { name: 'Close' }).click();
  await expect(analysis).toBeVisible();
  await expect(analysis.getByRole('button', { name: /^Enlarge / })).toBeFocused();
});

test('the guest eye zooms without changing picks or revealing the wrong photo', async ({ page }) => {
  await enter(page, 'sample');
  const tiles = page.getByTestId('photo-tile');
  await page.getByTestId('select-toggle').tap();
  await tiles.first().tap();
  await page.getByTestId('photo-preview').nth(1).tap();
  const img = page.locator('.viewer-img');
  const second = await tiles.nth(1).getAttribute('data-photo-id');
  await expect(img).toHaveAttribute('src', new RegExp('/photos/' + second + '/preview'));
  const zoom = page.getByTestId('viewer-zoom');
  await zoom.tap();
  await expect.poll(() => img.evaluate(el => el.clientWidth)).toBeGreaterThan(320);
  await zoom.tap();
  await expect.poll(() => img.evaluate(el => el.clientWidth)).toBeLessThanOrEqual(320);
  await page.getByTestId('viewer-close').tap();
  await expect(tiles.first()).toHaveAttribute('aria-pressed', 'true');
  await expect(tiles.nth(1)).toHaveAttribute('aria-pressed', 'false');
});

test('folder guests see event highlights and can upload without browsing other photos', async ({ page, request }) => {
  const event = await sampleAdmin(request);
  const path = admin + '/events/' + event.id;
  expect((await request.post(path + '/highlights', { data: { enabled: true, ids: [2, 4] } })).ok()).toBe(true);
  const response = await request.post(path + '/share-folders', { data: { action: 'create', name: 'Portraits', ids: [1] } });
  expect(response.ok()).toBe(true);
  const folder = (await response.json())[0].path;
  await page.goto(folder);
  await page.getByTestId('enter-name').fill('Folder guest');
  await page.getByTestId('enter-submit').tap();
  const tiles = page.getByTestId('photo-tile');
  await expect(tiles).toHaveCount(1);
  await expect(tiles.first()).toHaveAttribute('data-photo-id', '1');
  await page.getByTestId('tab-highlights').tap();
  await expect(tiles).toHaveCount(2);
  await expect(tiles.first()).toHaveAttribute('data-photo-id', '2');
  expect((await page.request.get(folder + 'api/photos/2/download')).status()).toBe(200);
  expect((await page.request.get(folder + 'api/photos/3/download')).status()).toBe(404);
  await page.getByTestId('add-photos').tap();
  await page.getByTestId('upload-file').setInputFiles(join(process.env.PF_SAMPLE_DIR!, 'card-01.jpg'));
  await expect(page.locator('[data-state="done"]')).toHaveCount(1);
  expect((await (await page.request.get(folder + 'api/uploads')).json()).used).toBe(1);
});

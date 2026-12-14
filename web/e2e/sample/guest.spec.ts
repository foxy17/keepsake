import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { test, expect, type Page, type Download } from '@playwright/test';

async function enter(page: Page, slug: string) {
  await page.goto('/e/' + slug + '/');
  await page.getByTestId('enter-name').fill('Sample guest');
  await page.getByTestId('enter-submit').click();
}

test('a lost final confirmation and one interrupted transfer leave 50 distinct receipts', async ({ page }) => {
  await enter(page, 'empty');
  await page.getByRole('navigation', { name: 'Gallery' }).getByRole('button', { name: 'Upload' }).click();
  await expect(page.getByTestId('upload-allowance')).toContainText('50 remaining');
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
        const retry = page.waitForEvent('download');
        await sheet.getByRole('link', { name: 'Download photo 2' }).click();
        expect((await retry).suggestedFilename()).toBe(names[1]);
        await sheet.getByText('Done').click();
      }
    }
  }
});

test('a gallery-only guest sees the chosen highlights and Upload with All photos off', async ({ page, request }) => {
  const admin = 'http://127.0.0.1:8480/admin/api';
  expect((await request.post(admin + '/setup', { data: { password: 'sample-test-password' } })).ok()).toBe(true);
  const events = await (await request.get(admin + '/events')).json();
  const event = events.find((item: { slug: string }) => item.slug === 'sample');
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

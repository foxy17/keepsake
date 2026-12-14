import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { test, expect, type Page } from '@playwright/test';

async function enter(page: Page, slug: string) {
  await page.goto('/e/' + slug + '/');
  await page.getByTestId('enter-name').fill('Sample guest');
  await page.getByTestId('enter-submit').click();
}

test('a lost final confirmation and one interrupted transfer leave 50 distinct receipts', async ({ page }) => {
  await enter(page, 'empty');
  await page.getByTestId('empty-upload').click();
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

test('a phone guest can check file sizes and download the three selected originals', async ({ page }) => {
  await enter(page, 'sample');
  const help = page.getByRole('button', { name: 'Where did my photos go?' });
  const photos = page.getByTestId('photo-tile');
  await photos.first().click();
  await help.click();
  await expect(page.getByText(/Download saves one image/)).toBeVisible();
  await page.getByText('Got it').click();
  await page.getByTestId('viewer-close').click();
  await page.getByTestId('select-toggle').click();
  for (let i = 0; i < 3; i++) await photos.nth(i).click();
  await help.click();
  await expect(page.getByText(/for 3 photos/)).toBeVisible();
  await expect(page.getByText(/Tap the ZIP to extract it/)).toBeVisible();
  await expect(page.getByText(/choose Extract/)).toBeVisible();
  await page.getByText('Got it').click();
  const download = page.waitForEvent('download');
  await page.getByTestId('download-selected').click();
  const zip = readFileSync(await (await download).path());
  for (const name of ['card-01.jpg', 'card-02.png', 'card-03.jpg']) {
    expect(zip.includes(name)).toBe(true);
    expect(zip.includes(readFileSync(join(process.env.PF_SAMPLE_DIR!, name)))).toBe(true);
  }
  expect(zip.includes('card-04.png')).toBe(false);
});

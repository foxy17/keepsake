// From the repository root, run node docs/images/source/render.mjs after npm --prefix web ci.
// If needed, install Chromium using the Playwright CLI in web/node_modules/.bin.
import assert from 'node:assert/strict';
import { copyFile, mkdir, readFile, writeFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const source = dirname(fileURLToPath(import.meta.url));
const root = resolve(source, '../../..');
const require = createRequire(join(root, 'web/e2e/package.json'));
const { chromium } = require('@playwright/test');
const images = resolve(source, '..');
const markFile = join(source, 'keepsake-mark.svg');
const mark = await readFile(markFile, 'utf8');
const banner = await readFile(join(source, 'keepsake-banner.svg'), 'utf8');
const browser = await chromium.launch();

try {
  const page = await browser.newPage({ deviceScaleFactor: 1 });
  async function render(svg, width, height, appIcon = false) {
    await page.setViewportSize({ width, height });
    const paper = appIcon ? 'padding:10%;background:#fff2d7' : '';
    await page.setContent(`<style>*{box-sizing:border-box}body{margin:0;${paper}}svg{display:block;width:100%;height:auto}</style>${svg}`);
    const png = await page.screenshot({ omitBackground: !appIcon });
    assert.equal(png.readUInt32BE(16), width);
    assert.equal(png.readUInt32BE(20), height);
    return png;
  }

  await copyFile(markFile, join(root, 'web/shared/src/keepsake-mark.svg'));
  await writeFile(join(images, 'keepsake-banner.png'), await render(banner, 1600, 500));
  await writeFile(join(images, 'logo.png'), await render(mark, 1024, 1024));
  await writeFile(join(images, 'logo-512.png'), await render(mark, 512, 512));

  // ICO directory entries point at a native-resolution PNG for each favicon size.
  const sizes = [16, 32, 48];
  const directory = Buffer.alloc(6 + 16 * sizes.length);
  directory.writeUInt16LE(1, 2);
  directory.writeUInt16LE(sizes.length, 4);
  const frames = [directory];
  let offset = directory.length;
  for (const [index, size] of sizes.entries()) {
    const png = await render(mark, size, size);
    const entry = 6 + 16 * index;
    directory[entry] = directory[entry + 1] = size;
    directory.writeUInt16LE(1, entry + 4);
    directory.writeUInt16LE(32, entry + 6);
    directory.writeUInt32LE(png.length, entry + 8);
    directory.writeUInt32LE(offset, entry + 12);
    frames.push(png);
    offset += png.length;
  }

  const files = {
    'favicon.ico': Buffer.concat(frames),
    'favicon.svg': mark,
    'apple-touch-icon.png': await render(mark, 180, 180, true),
    'icon-192.png': await render(mark, 192, 192, true),
    'icon-512.png': await render(mark, 512, 512, true),
  };
  // The server caches /assets/ immutably. Bump this directory and the head links on revision.
  for (const app of ['guest', 'admin']) {
    const target = join(root, 'web', app, 'public/assets/ribbon-v1');
    await mkdir(target, { recursive: true });
    for (const [name, contents] of Object.entries(files)) {
      await writeFile(join(target, name), contents);
    }
  }
} finally {
  await browser.close();
}

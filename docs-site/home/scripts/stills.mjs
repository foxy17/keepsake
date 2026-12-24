// Renders the fallback stills from the page's own scene. Build and preview first, then: node scripts/stills.mjs && npm run build
import { createRequire } from 'node:module';
import { execFileSync } from 'node:child_process';
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
const { chromium } = createRequire(new URL('../../../web/package.json', import.meta.url))('playwright');
const url = process.env.URL || 'http://localhost:4173/',
  dir = mkdtempSync(join(tmpdir(), 'stills-'));
const browser = await chromium.launch({ args: ['--use-angle=d3d11', '--enable-gpu'] });
async function run(guest, small) {
  const page = await browser.newPage({
    viewport: small ? { width: 390, height: 844 } : { width: 1440, height: 900 },
    deviceScaleFactor: small ? 2 : 1.25,
  });
  await page.goto(url);
  await page.waitForSelector('html.live');
  await page.addStyleTag({ content: '.nav, .beat { visibility: hidden !important; }' });
  await page.waitForTimeout(3200);
  const end = small ? '-small' : '';
  const save = (name) => page.screenshot({ path: join(dir, `${name}${end}.png`) });
  const go = async (beat) => {
    await page.evaluate((b) => {
      const el = document.querySelector(`[data-beat="${b}"]`);
      scrollTo({ top: el.offsetTop + innerHeight * 0.4, behavior: 'instant' });
    }, beat);
    await page.waitForTimeout(2200);
  };
  if (guest === 'meera') {
    await save('still-0');
    await go(1);
    await save('still-1');
  }
  await page.evaluate((g) => {
    scrollTo({ top: 0, behavior: 'instant' });
    document.querySelector(`[value=${g}]`).click();
  }, guest);
  await page.waitForTimeout(2600);
  await save(`still-pick-${guest}`);
  await go(2);
  await save(`still-2-${guest}`);
  await go(3);
  await save(`still-3-${guest}`);
  await page.close();
}
await Promise.all(['meera', 'kabir', 'riya'].flatMap((g) => [run(g, false), run(g, true)]));
await browser.close();
execFileSync(
  'python',
  [
    '-c',
    `
import sys, glob, os
from PIL import Image
for f in glob.glob(os.path.join(sys.argv[1], '*.png')):
    Image.open(f).convert('RGB').save(os.path.join(sys.argv[2], os.path.basename(f)[:-3] + 'webp'), quality=80, method=6)
`,
    dir,
    'public/img',
  ],
  { stdio: 'inherit' },
);

// node scripts/shoot.mjs <out> <width> <height> [reduce|nojs|nogl] [scroll positions as "label:selector:offsetVh" ...]
import { createRequire } from 'node:module';
const { chromium } = createRequire(new URL('../../../web/package.json', import.meta.url))('playwright');
const [out, w, h, mode, ...stops] = process.argv.slice(2);
const browser = await chromium.launch({
  args: mode === 'nogl' ? ['--disable-gpu', '--disable-3d-apis'] : ['--use-angle=d3d11', '--enable-gpu'],
});
const small = +w < 760;
const page = await browser.newPage({
  viewport: { width: +w, height: +h },
  reducedMotion: mode === 'reduce' ? 'reduce' : 'no-preference',
  javaScriptEnabled: mode !== 'nojs',
  hasTouch: small,
  isMobile: small,
  deviceScaleFactor: small ? 2 : 1,
});
page.on('console', (m) => ['error', 'warning'].includes(m.type()) && console.log(m.type(), m.text()));
page.on('pageerror', (e) => console.log('PAGE ERROR', e.message));
page.on('response', (r) => r.status() >= 400 && console.log(r.status(), r.url()));
await page.goto(process.env.URL || 'http://localhost:4173/', { waitUntil: 'load' });
await page.waitForTimeout(3600);
for (const stop of stops) {
  // "selector@2" means the second match.
  const find = (s) => {
    const [css, n = 1] = s.split('@');
    return page.locator(css).nth(n - 1);
  };
  const [label, selector, vh, click] = stop.split(':');
  if (click) await find(click).click();
  const top = await find(selector).evaluate((el) => el.getBoundingClientRect().top + scrollY);
  await page.evaluate((y) => scrollTo({ top: y, behavior: 'instant' }), top + (+vh / 100) * +h);
  await page.waitForTimeout(1900);
  await page.screenshot({ path: `${out}/${label}.png` });
}
console.log('overflow', await page.evaluate(() => document.documentElement.scrollWidth - innerWidth));
await browser.close();

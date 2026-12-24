// Behaviour checks against the preview server: node scripts/check.mjs
import { createRequire } from 'node:module';
import assert from 'node:assert/strict';
const { chromium } = createRequire(new URL('../../../web/package.json', import.meta.url))('playwright');
const url = process.env.URL || 'http://localhost:4173/';
const browser = await chromium.launch({ args: ['--use-angle=d3d11', '--enable-gpu'] });
const open = async (options = {}) => {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, ...options });
  page.problems = [];
  page.on('pageerror', (e) => page.problems.push(e.message));
  page.on('console', (m) => m.type() === 'error' && page.problems.push(m.text()));
  page.on('response', (r) => r.status() >= 400 && page.problems.push(`${r.status()} ${r.url()}`));
  await page.goto(url);
  return page;
};
const tests = {
  async 'keyboard reaches the picker and every focus is visible'() {
    const page = await open();
    await page.waitForSelector('html.live');
    const seen = [];
    for (let i = 0; i < 40; i++) {
      await page.keyboard.press('Tab');
      seen.push(
        await page.evaluate(() => {
          const el = document.activeElement,
            target = el.matches('input') ? el.nextElementSibling : el;
          return {
            tag: el.tagName,
            name: el.id || el.name || el.textContent.trim().slice(0, 30),
            ring: getComputedStyle(target).outlineStyle,
          };
        }),
      );
      if (seen.at(-1).name === 'guest') {
        await page.keyboard.press('Space');
        await page.keyboard.press('ArrowRight');
        await page.waitForTimeout(200);
        assert.match(await page.textContent('.found'), /Kabir is in six/);
        assert.equal(await page.locator('[data-beat="2"] .sr [data-name]').textContent(), 'Kabir');
      }
    }
    assert.ok(seen.some((s) => s.name === 'guest'));
    assert.deepEqual(
      seen.filter((s) => s.ring === 'none' && s.tag !== 'BODY'),
      [],
    );
    assert.deepEqual(page.problems, []);
  },
  async 'headings keep one readable name'() {
    const page = await open();
    await page.waitForSelector('.words');
    const tree = await page.locator('main').ariaSnapshot();
    for (const name of ['Self-host your event photos.', 'Meera takes a selfie.', 'These go home with Meera.'])
      assert.ok(tree.includes(`heading "${name}"`), name);
  },
  async 'turning motion off and on cleans up and rebuilds'() {
    const page = await open();
    for (let i = 0; i < 3; i++) {
      await page.waitForSelector('html.live');
      assert.equal(await page.locator('html.lenis').count(), 1);
      await page.emulateMedia({ reducedMotion: 'reduce' });
      await page.waitForFunction(() => !document.documentElement.classList.contains('live'));
      assert.equal(await page.locator('.words').count(), 0);
      assert.equal(await page.locator('html.lenis').count(), 0);
      assert.ok(await page.locator('.hero .still').isVisible());
      await page.emulateMedia({ reducedMotion: 'no-preference' });
    }
    await page.waitForSelector('html.live');
    assert.deepEqual(page.problems, []);
  },
  async 'losing WebGL falls back to the stills'() {
    const page = await open();
    await page.waitForSelector('html.live');
    await page.evaluate(() =>
      document.querySelector('canvas').getContext('webgl2').getExtension('WEBGL_lose_context').loseContext(),
    );
    await page.waitForFunction(() => !document.documentElement.classList.contains('live'));
    assert.ok(await page.locator('.hero .still').isVisible());
    await page.locator('.picker label').nth(2).click();
    assert.match(await page.locator('.hero .still img').getAttribute('src'), /pick-riya/);
  },
  async 'phone menu, install tabs and copy'() {
    const page = await open({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
    await page.locator('.menu summary').tap();
    assert.ok(await page.locator('.menu a').first().isVisible());
    await page.keyboard.press('Escape');
    assert.ok(!(await page.locator('.menu a').first().isVisible()));
    await page.locator('[name=link][value=folder]').tap();
    assert.ok(await page.locator('[data-link=folder]').isVisible());
    assert.ok(!(await page.locator('[data-link=all]').isVisible()));
    await page.locator('[name=way][value=source]').tap();
    assert.ok(await page.locator('[data-panel=source]').isVisible());
    assert.ok(!(await page.locator('[data-panel=linux]').isVisible()));
    await page.locator('.hero .command button').tap();
    await page.waitForFunction(() => document.querySelector('.command-note').textContent);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), 0);
  },
  async 'the photo story finishes a scene change by itself'() {
    for (const viewport of [
      { width: 1440, height: 900 },
      { width: 436, height: 933 },
    ]) {
      const page = await open({ viewport });
      await page.waitForSelector('html.live');
      await page.waitForTimeout(500);
      const scroll = async (by) => {
        await page.evaluate((d) => scrollBy({ top: d, behavior: 'instant' }), by);
        await page.waitForTimeout(2200);
        return page.evaluate(() => scrollY);
      };
      const top = (n) =>
        page.evaluate(
          (i) => Math.round(document.querySelector(`[data-beat="${i}"]`).getBoundingClientRect().top + scrollY),
          n,
        );
      const h = viewport.height,
        near = (a, b, what) => assert.ok(Math.abs(a - b) < 4, `${what}: ${a}, expected ${b}`);
      near(await scroll(h * 0.08), h * 0.08, 'a small nudge stays put');
      near(await scroll(h * 0.25), await top(1), 'forward from the opening');
      near(await scroll(h * 0.4), (await top(1)) + h * 0.4, 'a resting scene is left alone');
      near(await scroll(h * 0.9), await top(2), 'forward to the selfie');
      near(await scroll(-h * 0.4), (await top(1)) + h * 0.9, 'back to the folder');
      await page.evaluate((y) => scrollTo({ top: y, behavior: 'instant' }), await top(3));
      await page.waitForTimeout(400);
      const end = await scroll(h * 1.4),
        kept = (await top(3)) + h * 1.4;
      near(end, kept, 'leaving the story is free');
      assert.deepEqual(page.problems, []);
    }
  },
  async 'menu links land on their section'() {
    const page = await open();
    await page.waitForSelector('html.live');
    for (const id of ['share', 'how', 'setup']) {
      await page.evaluate((i) => document.querySelector(`.nav-links [href="#${i}"]`).click(), id);
      await page.waitForTimeout(2300);
      const top = await page.evaluate((i) => document.getElementById(i).getBoundingClientRect().top, id);
      assert.ok(Math.abs(top) < 100, `${id} is at ${top}`);
    }
  },
};
const results = await Promise.allSettled(Object.values(tests).map((run) => run()));
results.forEach((r, i) =>
  console.log(r.status === 'fulfilled' ? 'ok  ' : 'FAIL', Object.keys(tests)[i], r.reason?.message ?? ''),
);
// Frame rate is measured alone, so the other pages do not skew it.
const page = await open();
await page.waitForSelector('html.live');
await page.waitForTimeout(3000);
const frames = (ms) =>
  page.evaluate(
    (t) =>
      new Promise((done) => {
        let n = 0;
        const s = performance.now();
        const f = (now) => {
          n++;
          now - s < t ? requestAnimationFrame(f) : done(Math.round((n * 1000) / (now - s)));
        };
        requestAnimationFrame(f);
      }),
    ms,
  );
console.log('hero frames per second', await frames(3000));
await browser.close();
process.exitCode = results.some((r) => r.status === 'rejected') ? 1 : 0;

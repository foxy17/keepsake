// @vitest-environment node
// (jsdom's URL does not resolve file: URLs, and this test needs no DOM.)
// @ts-expect-error The web workspace has no @types/node; the test runs in Node, so this import works.
import { readFileSync } from 'node:fs';

const shared = new URL('../../../shared/src/', import.meta.url);
const read = (path: string) => readFileSync(new URL(path, shared));

/** The `@font-face` block that declares `family`. */
function fontFace(css: string, family: string): string {
  const block = css.match(/@font-face\s*\{[^}]*\}/g)?.find((b) => b.includes(`'${family}'`));
  if (!block) throw new Error(`no @font-face for ${family}`);
  return block;
}

// Every guest downloads these through the owner's home uplink, so they carry only the weights
// the apps use (400 to 790) instead of the whole 100 to 1000 axis.
describe('web fonts', () => {
  it('stay small', () => {
    expect(read('fonts/dm-sans-latin-wght-normal.woff2').length).toBeLessThan(24_000);
    expect(read('fonts/fraunces-latin-standard-normal.woff2').length).toBeLessThan(61_000);
  });

  it('declare the weight range each file holds', () => {
    const css = read('tokens.css').toString('utf8');
    expect(fontFace(css, 'DM Sans')).toMatch(/font-weight:\s*400 800;/);
    expect(fontFace(css, 'Fraunces')).toMatch(/font-weight:\s*600 800;/);
  });
});

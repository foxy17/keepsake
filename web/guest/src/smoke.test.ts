import type { EventPublic } from '@photofinder/shared';
import { expect, test } from 'vitest';

test('toolchain runs', () => {
  expect(1 + 1 === 2).toBe(true);
});

test('shared types resolve', () => {
  const hasCover: EventPublic['has_cover'] = false;
  expect(hasCover).toBe(false);
});

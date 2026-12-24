import { random } from './math.js';
import { CAST, COLS, CROWD, ROWS } from './photos.js';

const SEEDS_PER_PRINT = 6;

/** Cast photos appear once each, spread evenly among the crowd. */
export function createPrints(count) {
  const rand = random(11);
  const gap = Math.floor(count / CAST.length);

  return Array.from({ length: count }, (_, index) => {
    const isCast = index % gap === 0 && index / gap < CAST.length;
    const tile = isCast ? index / gap : CAST.length + ((index * 7 + Math.floor(index / 12) * 5) % CROWD);
    const zoom = isCast ? 1 : 1 + rand() * 0.45;
    const room = 0.5 - 0.5 / zoom;
    return {
      index,
      photo: isCast ? CAST[tile] : null,
      tile: [tile % COLS, ROWS - 1 - Math.floor(tile / COLS)],
      crop: [zoom, (rand() * 2 - 1) * room, (rand() * 2 - 1) * room, rand()],
      seeds: Array.from({ length: SEEDS_PER_PRINT }, rand),
      chosen: false,
      slot: 0,
      lift: 0,
    };
  });
}

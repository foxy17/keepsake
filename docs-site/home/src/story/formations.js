import { spacedPoints } from './curve.js';
import { clamp, ease, lerp } from './math.js';

const PATH_POINTS = 400;
const PRINT_RATIO = 1.3;

// On a tall screen, how far down each layout reaches at full size, as a share of the screen.
const RIBBON_REACH = 0.45;
const SPREAD_REACH = 0.48;

// x and y are shares of half the screen, z is world units.
const RIBBON_WIDE = [
  [-2.6, 0.55, -12],
  [-1.3, 0.98, -7],
  [-0.2, 0.8, -3.5],
  [0.62, 0.62, -1.2],
  [0.84, 0.16, 0.2],
  [0.62, -0.17, 0.7],
  [0.41, 0.1, 0.2],
  [0.6, 0.5, -1.4],
  [1.0, 0.5, -2],
  [1.7, -0.1, 1],
];
const RIBBON_TALL = [
  [-3.4, 0.5, -9],
  [-1.6, 0.8, -5],
  [0.5, 0.76, -2],
  [1.0, 0.52, 0],
  [0.35, 0.3, 1],
  [-0.45, 0.44, 0.4],
  [-0.1, 0.72, -1.5],
  [1.2, 0.68, -1],
  [2.6, 0.1, 1],
];

/** One loop, like the bow in the logo, that leaves the headline clear. */
export function ribbonPath(view) {
  const { halfWidth, halfHeight, tall } = view;
  const { fromTop } = roomAbove(view, 0, RIBBON_REACH);
  const points = (tall ? RIBBON_TALL : RIBBON_WIDE).map(([x, y, z]) => [x * halfWidth, fromTop(y * halfHeight), z]);
  return spacedPoints(points, PATH_POINTS);
}

/** On a tall screen the text sits below the prints, so they shrink towards the top until they clear it. */
function roomAbove({ halfHeight, tall, textTops }, scene, reach) {
  const share = tall ? Math.min(1, textTops[scene] / reach) : 1;
  return { share, fromTop: (y) => halfHeight - (halfHeight - y) * share };
}

/** The scenes in scroll order. Each returns where one print belongs. */
export const FORMATIONS = [ribbon, wall, forward, handful];

function ribbon(print, view, motion) {
  const { index, seeds } = print;
  const { time } = motion;
  const along = (seeds[0] * 0.012 + index / view.count + motion.flow) % 1;
  const at = along * (PATH_POINTS - 1);
  const from = view.path[Math.floor(at)];
  const to = view.path[Math.min(Math.floor(at) + 1, PATH_POINTS - 1)];
  const thickness = view.tall ? 0.55 : 0.7;
  const ends = clamp(along * 14) * clamp((1 - along) * 14);

  const pose = {
    x: lerp(from.x, to.x, at % 1) + (seeds[1] - 0.5) * thickness,
    y: lerp(from.y, to.y, at % 1) + (seeds[2] - 0.5) * thickness,
    z: lerp(from.z, to.z, at % 1) + (seeds[3] - 0.5) * 1.6 - motion.parted * 3.5,
    rx: Math.sin(time * 0.5 + seeds[4] * 6.3) * 0.4,
    ry: Math.sin(time * 0.4 + seeds[5] * 6.3) * 0.6,
    rz: (seeds[4] - 0.5) * 0.9 + Math.sin(time * 0.3 + index * 6) * 0.12,
    scale: (view.tall ? 0.62 * roomAbove(view, 0, RIBBON_REACH).share : 0.86) * ends,
  };
  return lifted(pose, print, view, false);
}

function wall(print, view) {
  const { x, y, size, hidden } = wallPlace(print, view);
  return { x, y, z: 0, rx: 0, ry: 0, rz: (print.seeds[0] - 0.5) * 0.03, scale: hidden ? 0 : size };
}

function forward(print, view) {
  return lifted({ ...wall(print, view), z: -0.6 }, print, view, false);
}

function handful(print, view) {
  const { seeds } = print;
  const { x, y, size } = wallPlace(print, view);
  const fallen = {
    x: x * 1.1,
    y: y - view.halfHeight * 3.2,
    z: -1,
    rx: seeds[1] * 2,
    ry: seeds[2] * 2,
    rz: (seeds[0] - 0.5) * 3,
    scale: size,
  };
  return lifted(fallen, print, view, true);
}

function wallPlace({ index }, { halfWidth, halfHeight, tall, count, textTops }) {
  const columns = tall ? 8 : 12;
  const column = index % columns;
  const row = Math.floor(index / columns);
  const step = halfWidth * (tall ? 0.4 : 0.155);
  const size = step * 0.9;
  if (tall) {
    const y = halfHeight * 0.84 - row * step * 1.32;
    const text = halfHeight * (1 - 2 * textTops[1]);
    return { x: (column - (columns - 1) / 2) * step, y, size, hidden: y - (size * PRINT_RATIO) / 2 < text };
  }
  const rows = Math.ceil(count / columns);
  return { x: halfWidth * 0.1 + column * step, y: ((rows - 1) / 2 - row) * step * 1.36, size, hidden: false };
}

/** Moves a chosen print from its place in the crowd to the guest's own spread. */
function lifted(pose, print, view, large) {
  if (print.lift <= 0.001) return pose;
  const target = view.tall ? spreadTall(print, view, large) : spreadWide(print, view, large);
  return blend(pose, target, ease(print.lift));
}

function spreadTall({ slot, seeds }, view, large) {
  const { halfWidth, halfHeight, total } = view;
  const { share, fromTop } = roomAbove(view, large ? 3 : 2, SPREAD_REACH);
  const column = Math.floor(slot / 2) - (Math.ceil(total / 2) - 1) / 2;
  const row = slot % 2 ? 1 : -1;
  return {
    x: column * halfWidth * 0.56,
    y: fromTop(halfHeight * (0.44 - row * 0.17)),
    z: 1 + slot * 0.04,
    rx: 0,
    ry: 0,
    rz: (seeds[0] - 0.5) * 0.22,
    scale: Math.min(halfWidth * (large ? 0.62 : 0.56), halfHeight * 0.29) * share,
  };
}

/** Two loose rows, like prints laid out on a table, with every face visible. */
function spreadWide({ slot, seeds }, { halfWidth, halfHeight, total }, large) {
  const topRow = Math.ceil(total / 2);
  const onTop = slot < topRow;
  const across = onTop ? topRow : total - topRow;
  const column = onTop ? slot : slot - topRow;
  const fit = topRow > 3 ? 0.79 : 1;
  const scale = Math.min(halfWidth * (large ? 0.3 : 0.235) * fit, halfHeight * (large ? 0.5 : 0.385));
  return {
    x: halfWidth * (large ? 0.5 : 0.58) + (column - (across - 1) / 2) * scale * 0.94 + (seeds[1] - 0.5) * scale * 0.12,
    y: halfHeight * (large ? 0 : 0.27) + (onTop ? 1 : -1) * scale * 0.6 + (seeds[2] - 0.5) * scale * 0.16,
    z: 0.6 + slot * 0.05,
    rx: 0,
    ry: 0,
    rz: (seeds[0] - 0.5) * 0.26,
    scale,
  };
}

export function blend(from, to, t) {
  return {
    x: lerp(from.x, to.x, t),
    y: lerp(from.y, to.y, t),
    z: lerp(from.z, to.z, t),
    rx: lerp(from.rx, to.rx, t),
    ry: lerp(from.ry, to.ry, t),
    rz: lerp(from.rz, to.rz, t),
    scale: lerp(from.scale, to.scale, t),
  };
}

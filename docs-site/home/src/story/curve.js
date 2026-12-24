const ARC_SAMPLES = 200;

/** Points at equal distances along a smooth curve (centripetal Catmull-Rom) through `through`. */
export function spacedPoints(through, count) {
  const samples = Array.from({ length: ARC_SAMPLES + 1 }, (_, i) => pointAt(through, i / ARC_SAMPLES));
  const travelled = [0];
  for (let i = 1; i < samples.length; i++) travelled.push(travelled[i - 1] + distance(samples[i - 1], samples[i]));
  const total = travelled[ARC_SAMPLES];

  let segment = 1;
  return Array.from({ length: count }, (_, i) => {
    const target = (total * i) / (count - 1);
    while (segment < ARC_SAMPLES && travelled[segment] < target) segment++;
    const before = travelled[segment - 1];
    const share = (target - before) / (travelled[segment] - before);
    const [x, y, z] = pointAt(through, (segment - 1 + share) / ARC_SAMPLES);
    return { x, y, z };
  });
}

function pointAt(through, t) {
  const last = through.length - 1;
  const at = t * last;
  const i = Math.min(Math.floor(at), last - 1);
  const b = through[i];
  const c = through[i + 1];
  const a = through[i - 1] ?? mirrored(c, b);
  const d = through[i + 2] ?? mirrored(b, c);
  const before = Math.sqrt(distance(a, b));
  const during = Math.sqrt(distance(b, c));
  const after = Math.sqrt(distance(c, d));

  return b.map((_, axis) => {
    const slope = (c[axis] - b[axis]) / during;
    const leaving = (b[axis] - a[axis]) / before - (c[axis] - a[axis]) / (before + during) + slope;
    const arriving = slope - (d[axis] - b[axis]) / (during + after) + (d[axis] - c[axis]) / after;
    return hermite(b[axis], c[axis], leaving * during, arriving * during, at - i);
  });
}

function hermite(from, to, leaving, arriving, t) {
  const square = -3 * from + 3 * to - 2 * leaving - arriving;
  const cube = 2 * from - 2 * to + leaving + arriving;
  return from + t * (leaving + t * (square + t * cube));
}

const mirrored = (point, centre) => centre.map((v, axis) => 2 * v - point[axis]);
const distance = (p, q) => Math.hypot(p[0] - q[0], p[1] - q[1], p[2] - q[2]);

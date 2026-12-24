import { blend, FORMATIONS, ribbonPath } from './formations.js';
import { clamp, ease, lerp } from './math.js';
import { lookAtCentre, perspective } from './matrix.js';
import { GUESTS } from './photos.js';
import { createPrints } from './prints.js';
import { createRenderer } from './renderer.js';

const CAMERA_DISTANCE = 12;
const FIELD_OF_VIEW = 35;
const NO_FACE = [0, 0, 0, 0];

// Background per formation: red, butter, pink, plum.
const FIELDS = [
  [163, 34, 46],
  [255, 223, 141],
  [247, 171, 176],
  [57, 37, 46],
];

/** `texts` holds each scene's text, which the prints keep clear of. */
export function createScene({ canvas, stage, texts, atlas, onLost }) {
  const small = matchMedia('(max-width: 760px)').matches;
  const prints = createPrints(small ? 80 : 120);
  const renderer = createRenderer(canvas, prints, atlas);

  const state = { mix: 0, scroll: 0 };
  const frame = { projection: null, view: null, time: 0, field: [0, 0, 0], scan: 0 };
  const motion = { time: 0, flow: 0, parted: 0 };
  const view = { count: prints.length, total: 0, halfWidth: 1, halfHeight: 1, tall: false, textTops: [], path: [] };
  const pointer = { x: 0, y: 0, targetX: 0, targetY: 0, active: false };
  let sharperPhotos = null;
  let guestPicked = false;
  let destroyed = false;

  function layout() {
    const { clientWidth, clientHeight } = stage;
    if (!clientWidth || !clientHeight) return;
    const aspect = clientWidth / clientHeight;
    renderer.resize(clientWidth, clientHeight, Math.min(devicePixelRatio, small ? 1.5 : 1.75));
    frame.projection = perspective(FIELD_OF_VIEW, aspect, 0.1, 60);
    view.halfHeight = Math.tan((FIELD_OF_VIEW * Math.PI) / 360) * CAMERA_DISTANCE;
    view.halfWidth = view.halfHeight * aspect;
    view.tall = aspect < 0.95;
    view.textTops = texts.map((text) => distanceFromSceneTop(text) / clientHeight);
    view.path = ribbonPath(view);
  }

  function pick(guest, now) {
    const { photos } = GUESTS[guest];
    view.total = photos.length;
    for (const print of prints) {
      const slot = photos.findIndex((photo) => photo.name === print.photo);
      print.chosen = slot >= 0;
      if (print.chosen) print.slot = slot;
      renderer.setFace(print.index, print.chosen ? photos[slot].face : NO_FACE);
    }
    if (now) guestPicked = true;
  }

  function render(time, seconds) {
    const measured = view.path.length > 0;
    if (destroyed || !measured) return;
    const { mix } = state;
    if (sharperPhotos && Number.isInteger(mix)) usePhotos(); // between moves, so no move stutters
    const from = Math.min(FORMATIONS.length - 2, Math.floor(mix));
    const progress = mix - from;

    motion.time = frame.time = time;
    motion.parted += ((guestPicked ? 1 : 0) - motion.parted) * Math.min(1, seconds * 3);
    if (mix < 1) motion.flow = (motion.flow + seconds * 0.011) % 1;
    frame.scan = ease(clamp((mix - 1.6) * 2.5)) * (1 - ease(clamp((mix - 2) * 3)));

    moveCamera(seconds);
    const showChosen = guestPicked || mix > 1.02;
    for (const print of prints) {
      print.lift = clamp(print.lift + (showChosen && print.chosen ? seconds : -seconds) * 1.5);
      placePrint(print, from, progress);
    }
    paintField(from, progress);
    renderer.draw(frame);
  }

  function moveCamera(seconds) {
    const follow = Math.min(1, seconds * 4);
    pointer.x += (pointer.targetX - pointer.x) * follow;
    pointer.y += (pointer.targetY - pointer.y) * follow;
    frame.view = lookAtCentre([pointer.x * 0.35, -pointer.y * 0.25, CAMERA_DISTANCE]);
  }

  function placePrint(print, from, progress) {
    const { index, seeds, lift } = print;
    const onRibbon = from === 0;
    const moved = ease(clamp(progress * 1.6 - seeds[5] * 0.6));

    let pose = FORMATIONS[from](print, view, motion);
    // Dividing by depth keeps near and far prints level with the headline as it scrolls away.
    if (onRibbon) pose.y += (state.scroll * 2 * view.halfHeight * (CAMERA_DISTANCE - pose.z)) / CAMERA_DISTANCE;
    if (moved > 0) {
      const arc = Math.sin(moved * Math.PI);
      pose = blend(pose, FORMATIONS[from + 1](print, view, motion), moved);
      pose.z += arc * (seeds[3] - 0.2) * 2.2;
      pose.rz += arc * (seeds[4] - 0.5) * 1.4;
    }

    const crowd = 1 - ease(lift);
    const depth = onRibbon ? clamp((-pose.z - 2) / 11) * 0.75 * (1 - moved) : 0;
    const dimBeforeWall = state.mix < 1 ? 0.6 * motion.parted * (1 - state.mix) : 0;
    const dim = Math.max(dimBeforeWall, clamp(state.mix - 1) * 0.74, depth);
    const bend = onRibbon ? lerp(0.55, 0.06, Math.max(moved, ease(lift))) : 0.06;
    renderer.setLook(index, dim * crowd, bend);
    renderer.setPose(index, leanFromPointer(pose));
  }

  function leanFromPointer(pose) {
    if (!pointer.active) return pose;
    const dx = pose.x - pointer.x * view.halfWidth;
    const dy = pose.y + pointer.y * view.halfHeight;
    const near = clamp(1 - (dx * dx + dy * dy) / 3.2) * 0.35;
    return { ...pose, z: pose.z + near / 0.7, rx: pose.rx - dy * near, ry: pose.ry + dx * near };
  }

  function paintField(from, progress) {
    const t = ease(clamp((progress - 0.25) * 2));
    const colour = FIELDS[from].map((channel, i) => Math.round(lerp(channel, FIELDS[from + 1][i], t)));
    frame.field = colour.map((channel) => channel / 255);
    stage.style.backgroundColor = `rgb(${colour})`;
  }

  function sharpen(image) {
    sharperPhotos = image;
  }

  function usePhotos() {
    renderer.setPhotos(sharperPhotos);
    sharperPhotos = null;
  }

  function handleLost(event) {
    event.preventDefault();
    onLost();
  }

  canvas.addEventListener('webglcontextlost', handleLost);
  const resizeObserver = new ResizeObserver(layout);
  for (const element of [stage, ...texts]) resizeObserver.observe(element);
  layout();
  pick('meera', false);

  return {
    state,
    render,
    pick,
    sharpen,
    point(x, y) {
      Object.assign(pointer, { targetX: x, targetY: y, active: true });
    },
    rest() {
      Object.assign(pointer, { targetX: 0, targetY: 0, active: false });
    },
    destroy() {
      if (destroyed) return;
      destroyed = true;
      resizeObserver.disconnect();
      canvas.removeEventListener('webglcontextlost', handleLost);
      renderer.destroy();
      stage.style.backgroundColor = '';
    },
  };
}

function distanceFromSceneTop(text) {
  return text.getBoundingClientRect().top - text.closest('.beat').getBoundingClientRect().top;
}

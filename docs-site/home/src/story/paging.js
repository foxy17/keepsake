import { ScrollTrigger } from 'gsap/ScrollTrigger';
import { $, $$ } from '../dom.js';
import { ease } from './math.js';

const WHEEL_SECONDS = 1.1;
const TOUCH_SECONDS = 0.8;
const SWIPE_PX = 10;
const WOBBLE_PX = 4;
const QUIET_MS = 120;
const FLICK_MS = 4000; // the longest a flick keeps the page moving after the finger lifts
const NOTCH_PX = 80; // one click of a mouse wheel is at least this far
const EDGE_PX = 3;
const FORWARD_KEYS = ['ArrowDown', 'PageDown', ' '];
const BACK_KEYS = ['ArrowUp', 'PageUp'];

const root = document.documentElement;

/** Answers at once, then lands softly. */
const glide = (t) => ease(1 - (1 - t) ** 2);

/**
 * In the photo story, one swipe, wheel turn or key press moves one scene. The rest of the page scrolls freely.
 * Returns a function that finishes a move left between two scenes.
 */
export function pageThroughStory(lenis, signal) {
  const pager = createPager(lenis);
  followWheel(pager, signal);
  followTouch(pager, signal);
  followKeys(pager, signal);
  const settle = settleBetweenScenes(lenis, pager, signal);

  // Where every scene fits the screen, the browser leaves vertical swipes to this file. See story.css.
  const markFit = () => root.classList.toggle('paged', pager.scenesFit());
  ScrollTrigger.addEventListener('refresh', markFit);
  signal.addEventListener('abort', () => {
    ScrollTrigger.removeEventListener('refresh', markFit);
    root.classList.remove('paged');
  });
  return () => {
    markFit();
    settle();
  };
}

function createPager(lenis) {
  const stage = $('.stage');
  const scenes = $$('.beat');
  const stops = [...scenes, $('.share')];
  let target = 0;
  let movingUntil = 0;

  const isActive = () => root.classList.contains('live') && visualViewport.scale < 1.01;
  const isMoving = () => performance.now() < movingUntil;
  const hiddenPart = (scene) => Math.max(0, scene.offsetHeight - stage.clientHeight);
  const topsOfStops = () => stops.map((stop) => stop.getBoundingClientRect().top);

  /** The stop one step away, or -1 where the page should scroll by itself. */
  function next(direction) {
    if (!isActive()) return -1;
    if (isMoving()) return Math.min(Math.max(target + direction, 0), stops.length - 1);
    const tops = topsOfStops();
    const last = tops.at(-1);
    if (last < -EDGE_PX || (direction > 0 && last <= EDGE_PX)) return -1;
    if (scenes.some((scene, i) => hasMoreToRead(tops[i], hiddenPart(scene), direction))) return -1;
    return direction > 0 ? tops.findIndex((top) => top > EDGE_PX) : tops.findLastIndex((top) => top < -EDGE_PX);
  }

  function moveTo(index, seconds) {
    target = index;
    movingUntil = performance.now() + seconds * 1000;
    const top = Math.round(stops[index].getBoundingClientRect().top + scrollY);
    lenis.scrollTo(top, { duration: seconds, easing: glide, lock: true, force: true });
  }

  return {
    isMoving,
    moveTo,
    canStep: (direction) => next(direction) >= 0,
    /** Returns whether the story used the gesture. */
    step(direction, seconds) {
      const index = next(direction);
      if (index < 0) return false;
      if (!isMoving() || index !== target) moveTo(index, seconds);
      return true;
    },
    scenesFit: () => scenes.every((scene) => hiddenPart(scene) <= EDGE_PX),
    /** The stops on either side when the page rests between two scenes, or null. */
    between() {
      if (!isActive() || isMoving()) return null;
      const tops = topsOfStops();
      const after = tops.findIndex((top) => top > EDGE_PX);
      if (after < 1) return null;
      const before = after - 1;
      const isAtRest = tops[before] + hiddenPart(scenes[before]) >= -EDGE_PX;
      return isAtRest ? null : { before, after, nearest: tops[after] < -tops[before] ? after : before };
    },
  };
}

function hasMoreToRead(top, hidden, direction) {
  if (hidden <= EDGE_PX) return false;
  return direction > 0 ? top <= EDGE_PX && top + hidden > EDGE_PX : top < -EDGE_PX && top >= -hidden;
}

/** A trackpad keeps sending events after the fingers lift, so those must not count as another swipe. */
function followWheel({ step, isMoving }, signal) {
  let lastTime = 0;
  let lastSize = 0;
  let used = false;

  function handle(event) {
    if (event.ctrlKey || Math.abs(event.deltaX) > Math.abs(event.deltaY)) return;
    const size = Math.abs(event.deltaY) * (event.deltaMode === WheelEvent.DOM_DELTA_LINE ? 33 : 1);
    const isQuiet = event.timeStamp - lastTime > QUIET_MS;
    const isStronger = size > lastSize * 1.3 && size > 10;
    const isNotch = size >= NOTCH_PX && size >= lastSize;
    lastTime = event.timeStamp;
    lastSize = size;

    if (isMoving()) used = true;
    else if (!used || isQuiet || isStronger || isNotch) used = size > 0 && step(Math.sign(event.deltaY), WHEEL_SECONDS);
    if (used) claim(event);
  }
  addEventListener('wheel', handle, { signal, capture: true, passive: false });
}

/** Each swipe counts as soon as the finger has clearly moved, even while the last move is still running. */
function followTouch({ step, canStep, isMoving }, signal) {
  const options = { signal, capture: true, passive: false };
  let start = null;
  let used = false;

  addEventListener(
    'touchstart',
    ({ touches }) => {
      start = touches.length === 1 ? { x: touches[0].clientX, y: touches[0].clientY } : null;
      used = false;
    },
    options,
  );
  addEventListener(
    'touchmove',
    (event) => {
      if (used) return claim(event);
      if (!start) return;
      const across = Math.abs(start.x - event.touches[0].clientX);
      const down = start.y - event.touches[0].clientY;
      const isOurs = isMoving() || event.target.closest('.paged .party');
      const isUndecided = Math.max(across, Math.abs(down)) < WOBBLE_PX;

      if (!isOurs && !isUndecided && (across > Math.abs(down) || !event.cancelable || !canStep(Math.sign(down)))) {
        start = null; // the browser scrolls this one
        return;
      }
      if (isOurs || !isUndecided) claim(event);
      if (Math.abs(down) >= SWIPE_PX && Math.abs(down) > across) used = step(Math.sign(down), TOUCH_SECONDS);
    },
    options,
  );
}

function followKeys({ step }, signal) {
  addEventListener(
    'keydown',
    (event) => {
      if (event.altKey || event.ctrlKey || event.metaKey) return;
      if (event.target.closest('a, button, input, select, textarea, summary')) return;
      const isBack = BACK_KEYS.includes(event.key) || (event.key === ' ' && event.shiftKey);
      if (!isBack && !FORWARD_KEYS.includes(event.key)) return;
      if (step(isBack ? -1 : 1, WHEEL_SECONDS)) event.preventDefault();
    },
    { signal },
  );
}

/** Dragging the scrollbar, or flicking up from further down the page, can end between two scenes. */
function settleBetweenScenes(lenis, { between, moveTo }, signal) {
  let timer;
  let touching = false;
  let liftedAt = -Infinity;
  let lastY = scrollY;
  let goingUp = false;

  function settle() {
    if (touching) return;
    if (lenis.isScrolling === 'smooth') return settleSoon(); // a menu link is on its way
    const gap = between();
    if (gap) moveTo(gap.nearest, TOUCH_SECONDS);
  }
  function settleSoon() {
    clearTimeout(timer);
    timer = setTimeout(settle, QUIET_MS);
  }
  /** After a swipe, go straight on in the same direction instead of waiting for the page to coast to a stop. */
  function catchFlick() {
    const gap = !touching && performance.now() - liftedAt < FLICK_MS && between();
    if (gap) moveTo(goingUp ? gap.before : gap.after, TOUCH_SECONDS);
  }

  const options = { signal, passive: true };
  addEventListener(
    'scroll',
    () => {
      if (scrollY !== lastY) goingUp = scrollY < lastY;
      lastY = scrollY;
      if (lenis.isScrolling !== 'smooth') catchFlick();
      settleSoon();
    },
    options,
  );
  for (const type of ['touchstart', 'touchend', 'touchcancel']) {
    addEventListener(
      type,
      ({ touches }) => {
        touching = touches.length > 0;
        if (touching) return;
        liftedAt = performance.now();
        catchFlick();
        settleSoon();
      },
      options,
    );
  }
  signal.addEventListener('abort', () => clearTimeout(timer));
  return settleSoon;
}

/** Keeps an event from the browser and from Lenis. */
function claim(event) {
  if (event.cancelable) event.preventDefault();
  event.stopImmediatePropagation();
}

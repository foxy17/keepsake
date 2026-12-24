import { $, $$ } from '../dom.js';
import { ease } from './math.js';

const SECONDS = 1.1;
const SWIPE_PX = 20;
const QUIET_MS = 120;
const NOTCH_PX = 80; // one click of a mouse wheel is at least this far
const EDGE_PX = 3;
const FORWARD_KEYS = ['ArrowDown', 'PageDown', ' '];
const BACK_KEYS = ['ArrowUp', 'PageUp'];

/** Answers at once, then lands softly. */
const glide = (t) => ease(1 - (1 - t) ** 2);

/** In the photo story, one swipe, wheel turn or key press moves one scene. The rest of the page scrolls freely. */
export function pageThroughStory(lenis, signal) {
  const stage = $('.stage');
  const stops = [...$$('.beat'), $('.share')];
  let movingUntil = 0;

  const isMoving = () => performance.now() < movingUntil;

  /** The next scene in this direction, or null where the page should scroll by itself. */
  function nextStop(direction) {
    const storyIsRunning = document.documentElement.classList.contains('live');
    if (!storyIsRunning || visualViewport.scale > 1.01) return null;
    const tops = stops.map((stop) => stop.getBoundingClientRect().top);
    if (tops.at(-1) < -EDGE_PX) return null;

    const isLeavingStory = direction > 0 && tops.at(-1) <= EDGE_PX;
    const isInsideTallScene = stops.slice(0, -1).some((stop, i) => {
      const hidden = stop.offsetHeight - stage.clientHeight;
      return direction > 0
        ? tops[i] <= EDGE_PX && tops[i] + hidden > EDGE_PX
        : tops[i] < -EDGE_PX && tops[i] >= -hidden;
    });
    if (isLeavingStory || isInsideTallScene) return null;
    const next = direction > 0 ? tops.findIndex((top) => top > EDGE_PX) : tops.findLastIndex((top) => top < -EDGE_PX);
    return stops[next] ?? null;
  }

  function moveTo(stop) {
    movingUntil = performance.now() + SECONDS * 1000;
    const top = Math.round(stop.getBoundingClientRect().top + scrollY);
    lenis.scrollTo(top, { duration: SECONDS, easing: glide, lock: true, force: true });
  }

  /** Returns whether the story used the gesture. */
  function step(direction) {
    if (isMoving()) return true;
    const stop = nextStop(direction);
    if (stop) moveTo(stop);
    return Boolean(stop);
  }

  followWheel(step, isMoving, signal);
  followTouch({ step, nextStop, isMoving }, signal);
  followKeys(step, signal);
  settleBetweenScenes({ lenis, stops, moveTo, isMoving }, signal);
}

/** A trackpad keeps sending events after the fingers lift, so those must not count as another swipe. */
function followWheel(step, isMoving, signal) {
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
    else if (!used || isQuiet || isStronger || isNotch) used = size > 0 && step(Math.sign(event.deltaY));
    if (used) claim(event);
  }
  addEventListener('wheel', handle, { signal, capture: true, passive: false });
}

function followTouch({ step, nextStop, isMoving }, signal) {
  const options = { signal, capture: true, passive: false };
  let start = null;
  let used = false;

  addEventListener(
    'touchstart',
    ({ touches }) => {
      start = touches.length === 1 ? { x: touches[0].clientX, y: touches[0].clientY } : null;
      used = isMoving();
    },
    options,
  );
  addEventListener(
    'touchmove',
    (event) => {
      if (used) return claim(event);
      if (!start || !event.cancelable) return;
      const across = start.x - event.touches[0].clientX;
      const down = start.y - event.touches[0].clientY;
      if (Math.abs(across) > Math.abs(down) || !nextStop(Math.sign(down))) {
        start = null; // the browser scrolls this one
        return;
      }
      claim(event);
      if (Math.abs(down) > SWIPE_PX) used = step(Math.sign(down));
    },
    options,
  );
}

function followKeys(step, signal) {
  addEventListener(
    'keydown',
    (event) => {
      if (event.altKey || event.ctrlKey || event.metaKey) return;
      if (event.target.closest('a, button, input, select, textarea, summary')) return;
      const isBack = BACK_KEYS.includes(event.key) || (event.key === ' ' && event.shiftKey);
      if (!isBack && !FORWARD_KEYS.includes(event.key)) return;
      if (step(isBack ? -1 : 1)) event.preventDefault();
    },
    { signal },
  );
}

/** Dragging the scrollbar or a fast flick up the page can stop between two scenes. */
function settleBetweenScenes({ lenis, stops, moveTo, isMoving }, signal) {
  let timer;
  let touching = false;

  function settle() {
    const storyIsRunning = document.documentElement.classList.contains('live');
    if (!storyIsRunning || touching || isMoving()) return;
    if (lenis.isScrolling === 'smooth') return settleSoon(); // a menu link is on its way
    const next = stops.findIndex((stop) => stop.getBoundingClientRect().top > EDGE_PX);
    if (next < 1) return;
    const gone = stops[next - 1].getBoundingClientRect();
    const ahead = stops[next].getBoundingClientRect().top;
    if (gone.bottom >= innerHeight - EDGE_PX) return;
    moveTo(ahead < -gone.top ? stops[next] : stops[next - 1]);
  }
  function settleSoon() {
    clearTimeout(timer);
    timer = setTimeout(settle, QUIET_MS);
  }

  const options = { signal, passive: true };
  addEventListener('scroll', settleSoon, options);
  for (const type of ['touchstart', 'touchend', 'touchcancel']) {
    addEventListener(
      type,
      ({ touches }) => {
        touching = touches.length > 0;
        settleSoon();
      },
      options,
    );
  }
  signal.addEventListener('abort', () => clearTimeout(timer));
}

/** Keeps an event from the browser and from Lenis. */
function claim(event) {
  if (event.cancelable) event.preventDefault();
  event.stopImmediatePropagation();
}

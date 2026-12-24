import { $$ } from '../dom.js';

const THRESHOLD = 0.12;
const PAUSE_MS = 140;

const easeOut = (t) => 1 - (1 - t) ** 3;

/** Once a visitor has clearly started moving to the next scene and lets go, the page finishes the move. */
export function finishSceneChanges(lenis, signal) {
  const beats = $$('.beat');
  let lastY = scrollY;
  let goingDown = true;
  let touching = false;
  let timer;

  function settle() {
    const storyIsRunning = document.documentElement.classList.contains('live');
    if (!storyIsRunning || touching) return;
    const gap = findGap(beats.map(restingRange), scrollY);
    if (!gap) return;

    const progress = (scrollY - gap.from) / (gap.to - gap.from);
    const travelled = goingDown ? progress : 1 - progress;
    if (travelled < THRESHOLD) return;
    lenis.scrollTo(goingDown ? gap.to : gap.from, { duration: 0.7 + 0.7 * (1 - travelled), easing: easeOut });
  }

  function settleSoon() {
    clearTimeout(timer);
    timer = setTimeout(settle, PAUSE_MS);
  }

  const options = { signal, passive: true };
  addEventListener(
    'scroll',
    () => {
      if (scrollY !== lastY) goingDown = scrollY > lastY;
      lastY = scrollY;
      settleSoon();
    },
    options,
  );
  addEventListener(
    'touchstart',
    () => {
      touching = true;
    },
    options,
  );
  for (const type of ['touchend', 'touchcancel']) {
    addEventListener(
      type,
      (event) => {
        touching = event.touches.length > 0;
        settleSoon();
      },
      options,
    );
  }
  signal.addEventListener('abort', () => clearTimeout(timer));
}

/** The scroll positions where a scene's text is fully in place. */
function restingRange(beat) {
  const start = beat.getBoundingClientRect().top + scrollY;
  return { start, end: start + Math.max(0, beat.offsetHeight - innerHeight) };
}

function findGap(ranges, y) {
  for (let i = 0; i < ranges.length - 1; i++) {
    const from = ranges[i].end;
    const to = ranges[i + 1].start;
    if (y > from + 2 && y < to - 2) return { from, to };
  }
  return null;
}

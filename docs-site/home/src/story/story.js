import gsap from 'gsap';
import { ScrollTrigger } from 'gsap/ScrollTrigger';
import { $, $$, asset } from '../dom.js';
import { connectScene } from '../ui/picker.js';

const root = document.documentElement;
const MAX_FRAME_SECONDS = 0.05;

/** Runs the 3D photo story until the signal aborts or the browser loses WebGL. */
export async function startStory(signal) {
  const stage = $('.stage');
  const canvas = document.createElement('canvas');
  $('canvas', stage).replaceWith(canvas);

  const { createScene } = await import('./scene.js');
  if (signal.aborted) return;
  const size = matchMedia('(max-width: 760px)').matches ? 'small' : 'large';
  const scene = await createScene({ canvas, stage, atlas: asset(`atlas-${size}.webp`), onLost: () => running.abort() });
  if (signal.aborted) {
    scene.destroy();
    return;
  }

  const running = new AbortController();
  signal.addEventListener('abort', () => running.abort(), { signal: running.signal });

  const stillWasVisible = getComputedStyle($('.hero .still')).opacity > 0;
  root.classList.add('live');
  connectScene(scene);
  const undoScroll = followScroll(scene);
  const stopDrawing = draw(scene, stage);
  followPointer(scene, running.signal);

  if (stillWasVisible) scene.state.intro = 1;
  else gsap.to(scene.state, { intro: 1, duration: 2.6, ease: 'power2.out' });

  running.signal.addEventListener('abort', () => {
    stopDrawing();
    undoScroll();
    gsap.killTweensOf(scene.state);
    scene.destroy();
    root.classList.remove('live', 'motion');
    connectScene(null);
    ScrollTrigger.refresh();
  });
}

function followScroll(scene) {
  const beats = $$('.beat:not(.hero)');
  const changes = beats.map((beat, i) =>
    ScrollTrigger.create({
      trigger: beat,
      start: 'top 85%',
      end: 'top 15%',
      scrub: true,
      onUpdate: ({ progress }) => {
        scene.state.mix = i + progress;
      },
    }),
  );
  // Text fades as it leaves, so it never crosses the prints.
  const fades = beats.slice(0, -1).map((beat) =>
    gsap.fromTo(
      $('.copy', beat),
      { opacity: 1 },
      {
        opacity: 0,
        ease: 'none',
        immediateRender: false,
        scrollTrigger: { trigger: beat, start: 'bottom bottom', end: 'bottom 89%', scrub: true },
      },
    ),
  );
  ScrollTrigger.refresh();

  return () => {
    changes.forEach((change) => change.kill());
    for (const fade of fades) {
      fade.scrollTrigger.kill();
      fade.kill();
      gsap.set(fade.targets(), { clearProps: 'opacity' });
    }
  };
}

function draw(scene, stage) {
  let visible = true;
  let time = 0;
  const observer = new IntersectionObserver(([entry]) => {
    visible = entry.isIntersecting;
  });
  observer.observe(stage);

  function tick(_, milliseconds) {
    if (!visible || document.hidden) return;
    const seconds = Math.min(milliseconds / 1000, MAX_FRAME_SECONDS);
    time += seconds;
    scene.state.scroll = Math.max(0, scrollY) / stage.clientHeight;
    scene.render(time, seconds);
  }
  gsap.ticker.add(tick);

  return () => {
    observer.disconnect();
    gsap.ticker.remove(tick);
  };
}

function followPointer(scene, signal) {
  if (!matchMedia('(hover: hover) and (pointer: fine)').matches) return;
  const options = { signal, passive: true };
  $('.party').addEventListener(
    'pointermove',
    ({ clientX, clientY }) => {
      scene.point((clientX / innerWidth) * 2 - 1, (clientY / innerHeight) * 2 - 1);
    },
    options,
  );
  root.addEventListener('pointerleave', scene.rest, options);
  addEventListener('blur', scene.rest, options);
}

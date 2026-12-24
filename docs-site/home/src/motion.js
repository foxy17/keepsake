import gsap from 'gsap';
import { ScrollTrigger } from 'gsap/ScrollTrigger';
import Lenis from 'lenis';
import { $$ } from './dom.js';
import { splitHeading } from './headings.js';
import { pageThroughStory } from './story/paging.js';
import { startStory } from './story/story.js';

gsap.registerPlugin(ScrollTrigger);

/** Everything here stops, and is undone, when the visitor asks for reduced motion. */
export function setUpMotion() {
  gsap.matchMedia().add('(prefers-reduced-motion: no-preference)', () => {
    const controller = new AbortController();
    const { signal } = controller;
    const lenis = startSmoothScroll(signal);
    const undoHeadings = $$('[data-split]').map(revealHeading);

    refreshAfterLoading(signal);
    const settle = pageThroughStory(lenis, signal);
    startStory(signal)
      .then(settle)
      .catch((error) => {
        console.warn('Showing still photos instead of the 3D scene:', error.message);
      });

    return () => {
      controller.abort();
      undoHeadings.forEach((undo) => undo());
    };
  });
}

function startSmoothScroll(signal) {
  const lenis = new Lenis({ autoRaf: false, anchors: { force: true } });
  const raf = (seconds) => lenis.raf(seconds * 1000);
  lenis.on('scroll', ScrollTrigger.update);
  gsap.ticker.add(raf);
  gsap.ticker.lagSmoothing(0);
  signal.addEventListener('abort', () => {
    gsap.ticker.remove(raf);
    lenis.destroy();
  });
  return lenis;
}

function revealHeading(heading) {
  const { words, undo } = splitHeading(heading);
  if (heading.tagName === 'H1') revealHero(words);
  else revealSection(heading, words);
  return undo;
}

function revealHero(words) {
  const rest = $$('.hero .lead, .hero .command, .hero .actions, .picker');
  gsap
    .timeline()
    .from(words, {
      yPercent: 28,
      rotation: 2.5,
      transformOrigin: '0 100%',
      duration: 1,
      stagger: 0.055,
      ease: 'power3.out',
    })
    .from(rest, { y: 18, duration: 0.8, stagger: 0.08, ease: 'power3.out' }, 0.15);
}

function revealSection(heading, words) {
  const rest = [...heading.parentElement.children].filter((el) => el.matches('p, .where'));
  // In the story, text arrives with the move to its scene.
  const start = heading.closest('.beat') ? 'top 130%' : 'top 84%';
  const timeline = gsap
    .timeline({ scrollTrigger: { trigger: heading, start } })
    .from(words, { yPercent: 140, duration: 0.85, stagger: 0.06, ease: 'power3.out' });
  if (rest.length) timeline.from(rest, { y: 20, autoAlpha: 0, duration: 0.6, stagger: 0.08, ease: 'power2.out' }, 0.3);
}

function refreshAfterLoading(signal) {
  const refresh = () => ScrollTrigger.refresh(true); // waits until scrolling stops
  document.fonts.ready.then(refresh);
  addEventListener('load', refresh, { signal });
  for (const image of $$('main img[loading=lazy]')) image.addEventListener('load', refresh, { once: true, signal });
}

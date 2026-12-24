import { $ } from '../dom.js';

const JITTER = 6;

export function setUpNav() {
  const nav = $('.nav');
  const menu = $('.menu');
  let lastY = scrollY;

  function onScroll() {
    const y = scrollY;
    const atTop = y < innerHeight * 0.04;
    nav.classList.toggle('solid', !atTop);
    if (Math.abs(y - lastY) <= JITTER) return;
    nav.classList.toggle('away', y > lastY && !atTop && !menu.open);
    lastY = y;
  }

  addEventListener('scroll', onScroll, { passive: true });
  onScroll();

  menu.addEventListener('click', (event) => {
    if (event.target.closest('a')) menu.open = false;
  });
  document.addEventListener('click', (event) => {
    if (!menu.contains(event.target)) menu.open = false;
  });
  addEventListener('keydown', (event) => {
    if (event.key !== 'Escape' || !menu.open) return;
    menu.open = false;
    $('summary', menu).focus();
  });
}

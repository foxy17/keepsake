'use strict';
{
  /* The screenshots, the guest features and the camera. Each block runs only where its part is on the page. */
  const $ = (s, el = document) => el.querySelector(s);
  const $$ = (s, el = document) => [...el.querySelectorAll(s)];
  const calm = matchMedia('(prefers-reduced-motion: reduce)');
  const root = document.currentScript.src.replace(/[^/]*$/, '');

  /* Guest and host screenshots */
  if ($('#table')) {
    const table = $('#table');
    $$('.tabs button').forEach((b) => b.addEventListener('click', () => {
      table.dataset.view = b.dataset.view;
      $$('.tabs button').forEach((o) => o.setAttribute('aria-pressed', String(o === b)));
    }));
  }

  /* Each feature shows its own screen. On narrow screens it opens under the feature. */
  if ($('.taped')) {
    const taped = $('.taped');
    const home = taped.parentElement;
    const screen = $('img', taped);
    const features = $$('.feature button');
    const narrow = matchMedia('(max-width: 899px)');
    const shots = Object.fromEntries(features.map((b) => [b.dataset.shot, `${root}img/${b.dataset.shot}.webp`]));
    const place = () => {
      if (narrow.matches) features.find((b) => b.getAttribute('aria-pressed') === 'true').closest('.feature').after(taped);
      else home.prepend(taped);
    };
    features.forEach((b) => b.addEventListener('click', () => {
      if (b.getAttribute('aria-pressed') === 'true') return;
      const before = b.getBoundingClientRect().top;
      features.forEach((o) => o.setAttribute('aria-pressed', String(o === b)));
      screen.src = shots[b.dataset.shot];
      screen.alt = b.dataset.alt;
      place();
      // Keeps the tapped row under the finger when the picture above it moves away.
      scrollBy({ top: b.getBoundingClientRect().top - before, behavior: 'instant' });
      if (!calm.matches) taped.animate([{ transform: 'translate(-30px, 26px) rotate(-13deg) scale(.93)', opacity: 0.3 }, { transform: 'rotate(-3deg)', opacity: 1 }], { duration: 420, easing: 'cubic-bezier(.2,1.3,.4,1)' });
    }));
    narrow.addEventListener('change', place);
    place();
    new IntersectionObserver((entries, seen) => {
      if (!entries.some((e) => e.isIntersecting)) return;
      Object.values(shots).forEach((src) => { new Image().src = src; });
      seen.disconnect();
    }, { rootMargin: '300px' }).observe(home);
  }

  /* The camera prints a photo from the same album; the last three stay in the tray. */
  if ($('#tray')) {
    const tray = $('#tray');
    const booth = $('.booth');
    let shot = 0;
    function develop(moving) {
      const src = `${root}img/${['hug', 'sparkler', 'waltz', 'dance', 'toast', 'couple'][shot % 6]}.webp`;
      const el = document.createElement('figure');
      el.innerHTML = '<span class="pic"><img alt=""></span>';
      $('img', el).src = src;
      const turn = [-7, 6, -2][shot++ % 3];
      const end = `translate(${turn * 3}px, 48px) rotate(${turn}deg)`;
      el.style.transform = end;
      tray.append(el);
      if (tray.children.length > 3) tray.firstElementChild.remove();
      if (!moving) return;
      el.animate([{ transform: 'translateY(-150px)' }, { transform: 'translateY(20px)', offset: 0.75 }, { transform: end }], { duration: 900, easing: 'cubic-bezier(.3,.9,.4,1)' });
      const flash = document.createElement('div');
      flash.className = 'flash';
      booth.append(flash);
      flash.animate([{ opacity: 0.75 }, { opacity: 0 }], { duration: 420, easing: 'ease-out' }).finished.finally(() => flash.remove());
    }
    develop(false);
    $('#shutter').addEventListener('click', () => develop(!calm.matches));
  }
}

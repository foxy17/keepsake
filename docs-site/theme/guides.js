'use strict';
{
  const query = document.getElementById('mkdocs-search-query');
  const results = document.getElementById('mkdocs-search-results');
  const menu = document.querySelector('.menu');
  const guides = document.getElementById('guides');

  // MkDocs fills the results. This decides when they show.
  const show = (on) => {
    results.hidden = !on;
    // On wide screens the panel is fixed, so the scrolling sidebar cannot clip it.
    results.style.setProperty('--top', `${query.getBoundingClientRect().bottom + 10}px`);
  };
  query.addEventListener('input', () => {
    show(query.value.trim().length > 2);
    query.dispatchEvent(new Event('keyup')); // covers paste and the clear button
  });
  query.addEventListener('focus', () => show(query.value.trim().length > 2));
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') show(false);
    if (e.key === '/' && !e.target.closest('input, textarea')) {
      e.preventDefault();
      query.focus();
    }
  });
  document.addEventListener('click', (e) => { if (!e.target.closest('.search') || e.target.closest('#mkdocs-search-results a')) show(false); });

  // Long sidebar: start at the current guide.
  const side = document.querySelector('aside');
  const here = guides.querySelector('[aria-current]');
  if (here && here.offsetTop > side.clientHeight - 60) side.scrollTop = here.offsetTop - side.clientHeight / 2;

  menu.addEventListener('click', () => {
    const open = guides.classList.toggle('open');
    menu.setAttribute('aria-expanded', String(open));
  });
}

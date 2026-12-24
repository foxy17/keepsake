'use strict';
{
  /* Guest and host screenshots on the Features page. */
  const $ = (s, el = document) => el.querySelector(s);
  const $$ = (s, el = document) => [...el.querySelectorAll(s)];

  if ($('#table')) {
    const table = $('#table');
    $$('.tabs button').forEach((b) => b.addEventListener('click', () => {
      table.dataset.view = b.dataset.view;
      $$('.tabs button').forEach((o) => o.setAttribute('aria-pressed', String(o === b)));
    }));
  }
}

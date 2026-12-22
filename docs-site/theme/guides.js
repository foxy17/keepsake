'use strict';
{
  const query = document.getElementById('mkdocs-search-query');
  const results = document.getElementById('mkdocs-search-results');
  const menu = document.querySelector('.menu');
  const guides = document.getElementById('guides');

  // MkDocs fills the results. This decides when they show.
  const show = (on) => {
    results.hidden = !on;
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

  query.closest('.search').addEventListener('focusout', (e) => {
    if (!e.currentTarget.contains(e.relatedTarget)) show(false);
  });

  if (guides) {
    const here = guides.querySelector('[aria-current]');
    document.fonts.ready.then(() => {
      if (!here || !guides.clientHeight || menu.offsetWidth) return;
      const top = guides.getBoundingClientRect().top;
      const height = Math.min(guides.clientHeight, window.innerHeight - top);
      const offset = here.getBoundingClientRect().bottom - height + 8;
      if (offset <= top) return;
      // Start on a complete link or category label.
      const first = [...guides.querySelectorAll('h2, a')].find((el) => el.getBoundingClientRect().top >= offset);
      if (first) guides.scrollTop = first.getBoundingClientRect().top - top - 4;
    });
    menu.addEventListener('click', () => {
      const open = guides.classList.toggle('open');
      menu.setAttribute('aria-expanded', String(open));
    });
  }

  const rail = document.querySelector('.toc');
  if (rail) {
    const links = [...rail.querySelectorAll('a')];
    const headings = links.map((a) => document.getElementById(decodeURIComponent(a.hash.slice(1))));
    let active;
    const highlight = () => {
      if (!rail.clientHeight) return;
      if (!window.scrollY) rail.scrollTop = 0;
      const top = document.querySelector('.bar').offsetHeight + 36;
      const index = headings.findLastIndex((h) => h && h.getBoundingClientRect().top <= top);
      // The last section may be too short to reach the top.
      const end = window.scrollY && window.innerHeight + window.scrollY >= document.documentElement.scrollHeight - 2;
      const next = end ? links.at(-1) : links[index];
      if (active === next) return;
      active?.removeAttribute('aria-current');
      active = next;
      active?.setAttribute('aria-current', 'location');
      if (active && !rail.matches(':hover, :focus-within')) {
        if (active.offsetTop < rail.scrollTop) rail.scrollTop = active.offsetTop;
        else if (active.offsetTop + active.offsetHeight > rail.scrollTop + rail.clientHeight)
          rail.scrollTop = active.offsetTop + active.offsetHeight - rail.clientHeight;
      }
    };
    window.addEventListener('scroll', highlight);
    window.addEventListener('resize', highlight);
    highlight();
  }

  // Measure the final line so the hand-drawn stroke follows balanced titles.
  const title = document.querySelector('article h1');
  const line = document.createRange();
  line.selectNodeContents(title);
  const underline = () => {
    const last = [...line.getClientRects()].at(-1);
    if (last) title.style.backgroundSize = `${last.width}px 11px`;
  };
  new ResizeObserver(underline).observe(title);
  document.fonts.ready.then(underline);

  const scrollers = document.querySelectorAll('article .frame, article pre');
  const measure = (box) => {
    const wide = box.scrollWidth > box.clientWidth;
    box.tabIndex = wide ? 0 : -1;
    const note = box.previousElementSibling;
    note.firstElementChild.hidden = !wide;
    note.hidden = !wide && !note.querySelector('button');
  };
  const resize = new ResizeObserver((entries) => entries.forEach((e) => measure(e.target)));
  scrollers.forEach((box) => {
    const note = document.createElement('div');
    note.className = 'scroll-note';
    note.innerHTML = '<span>Scroll sideways →</span>';
    box.before(note);
    if (box.matches('pre') && navigator.clipboard) {
      const button = document.createElement('button');
      button.textContent = 'Copy code';
      button.addEventListener('click', async () => {
        try {
          await navigator.clipboard.writeText(box.textContent.trimEnd());
          button.textContent = 'Copied';
        } catch {
          window.getSelection().selectAllChildren(box);
          button.textContent = 'Selected';
        }
        setTimeout(() => { button.textContent = 'Copy code'; }, 2000);
      });
      note.append(button);
    }
    resize.observe(box);
  });
  document.fonts.ready.then(() => scrollers.forEach(measure));
}

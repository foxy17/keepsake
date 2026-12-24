'use strict';
{
  /* Google Analytics for this website only. The Keepsake app has none.
     Google's consent mode starts with everything denied: no cookies until the visitor allows them. */
  const ID = 'G-WXBPCWZNZK';
  const KEY = 'keepsake-analytics';
  const HOME = '/keepsake/';
  const live = location.hostname === 'foxy17.github.io'; // local previews and forks send nothing

  const read = () => {
    try {
      return localStorage.getItem(KEY);
    } catch {
      return null;
    }
  };
  const save = (v) => {
    try {
      localStorage.setItem(KEY, v);
    } catch {
      /* private mode: ask again next time */
    }
  };

  window.dataLayer = window.dataLayer || [];
  function gtag() {
    window.dataLayer.push(arguments);
  }

  if (live) {
    gtag('consent', 'default', {
      analytics_storage: read() === 'granted' ? 'granted' : 'denied',
      ad_storage: 'denied',
      ad_user_data: 'denied',
      ad_personalization: 'denied',
    });
    gtag('js', new Date());
    gtag('config', ID, {
      allow_google_signals: false,
      allow_ad_personalization_signals: false,
    });
    const tag = document.createElement('script');
    tag.async = true;
    tag.src = `https://www.googletagmanager.com/gtag/js?id=${ID}`;
    document.head.append(tag);

    document.addEventListener('click', (e) => {
      const link = e.target.closest('a[href*="github.com/foxy17/keepsake/releases"]');
      if (link)
        gtag('event', 'download_clicked', {
          link_text: link.textContent.trim(),
          location: link.closest('nav, header, section, main, footer')?.id || 'menu',
        });
    });

    /* Self-hosters copy a command instead of downloading. Only the kind of command is sent. */
    const copied = (text) => {
      const kinds = { install: 'install.sh', build: 'git clone', send: 'Keepsake.exe send' };
      gtag('event', 'command_copied', { command: Object.keys(kinds).find((k) => text.includes(kinds[k])) || 'other' });
    };
    document.addEventListener(
      'click',
      (e) => {
        const button = e.target.closest('button');
        if (button?.matches('.command button')) return copied(button.parentElement.querySelector('code').textContent);
        if (button?.textContent !== 'Copy code') return;
        const box = button.parentElement.nextElementSibling;
        if (box?.matches('pre')) copied(box.textContent);
      },
      true,
    );
    document.addEventListener('copy', () => {
      const at = document.getSelection()?.anchorNode;
      if ((at?.nodeType === 1 ? at : at?.parentElement)?.closest('pre')) copied(String(document.getSelection()));
    });

    /* Which demos people try, once each per page. */
    const tried = new Set();
    ['click', 'input'].forEach((type) =>
      document.addEventListener(type, (e) => {
        const demo =
          e.target.closest('.tool') &&
          e.target.closest('button, input, label') &&
          e.target.closest('.tool').querySelector('h3').textContent;
        if (!demo || tried.has(demo)) return;
        tried.add(demo);
        gtag('event', 'demo_used', { demo });
      }),
    );
  }

  const forget = () =>
    document.cookie
      .split('; ')
      .map((c) => c.split('=')[0])
      .filter((n) => n.startsWith('_ga'))
      .forEach((n) =>
        ['', `; domain=${location.hostname}`].forEach((d) => {
          document.cookie = `${n}=; path=/${d}; max-age=0`;
        }),
      );

  let bar;
  function close(choice) {
    save(choice);
    if (live) gtag('consent', 'update', { analytics_storage: choice });
    if (choice === 'denied') forget();
    bar.remove();
    bar = null;
  }

  function ask(focus) {
    if (!bar) {
      bar = document.createElement('section');
      bar.className = 'consent';
      bar.setAttribute('aria-label', 'Analytics cookies');
      bar.innerHTML = `<p><b>Can I count your visit?</b> This website uses Google Analytics to see which pages help. If you say no, it sets no cookies, but Google still gets a basic signal. <a href="${HOME}privacy/">Details</a></p>
        <p><button type="button" value="granted">Allow cookies</button><button type="button" value="denied">No thanks</button></p>`;
      bar.addEventListener('click', (e) => {
        if (e.target.value) close(e.target.value);
      });
      document.body.append(bar);
    }
    if (focus) bar.querySelector('button').focus();
  }

  document.querySelectorAll('.analytics-choice').forEach((b) => {
    b.hidden = false;
    b.addEventListener('click', () => ask(true));
  });
  // On the home page the question waits until the photo story is over, so it never covers it.
  const firstSection = document.getElementById('share');
  if (firstSection) {
    new IntersectionObserver(([entry], observer) => {
      if (!entry.isIntersecting && entry.boundingClientRect.top > 0) return;
      observer.disconnect();
      if (!read()) ask(false);
    }).observe(firstSection);
  } else if (!read()) ask(false);
}

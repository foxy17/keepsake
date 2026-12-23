'use strict';
{
  /* Small working versions of the host's tools. Each block runs one card, where that card is on the page. */
  const $ = (s, el = document) => el.querySelector(s);
  const $$ = (s, el = document) => [...el.querySelectorAll(s)];
  const calm = matchMedia('(prefers-reduced-motion: reduce)');
  // Who is in each photo
  const album = { dance: ['meera', 'kabir', 'riya'], hug: ['meera', 'kabir', 'riya'], toast: ['riya'], waltz: ['kabir', 'riya'], sparkler: ['meera'], couple: [] };
  const list = (names) => (names.length < 2 ? names.join('') : `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`);

  /* Guest uploads: approve moves the top print into the album, reject drops it. */
  if ($('#queue')) {
    const queue = $('#queue');
    const accepted = $('#accepted');
    const uploadNote = $('#upload-note');
    const [approve, reject] = $$('#upload-keys button');
    const waiting = $$('figure', queue);
    const top = () => $$('figure', queue).at(-1);

    function settle(message) {
      const left = $$('figure', queue).length;
      uploadNote.textContent = `${message} ${left ? `${left} waiting.` : 'Nothing left to review.'}`;
      approve.disabled = reject.disabled = !left;
      $('#upload-keys').hidden = !left;
      $('#again').hidden = Boolean(left);
      if (!left) $('#again').focus({ preventScroll: true });
    }
    approve.addEventListener('click', () => {
      const print = top();
      if (!print) return;
      const from = $('img', print).getBoundingClientRect();
      const img = $('img', print).cloneNode();
      $$('li', accepted).find((li) => !li.firstChild).append(img);
      print.remove();
      if (!calm.matches) {
        const to = img.getBoundingClientRect();
        img.animate([{ transform: `translate(${from.left - to.left}px, ${from.top - to.top}px) scale(${from.width / to.width}) rotate(-4deg)`, transformOrigin: '0 0' }, { transform: 'none', transformOrigin: '0 0' }], { duration: 480, easing: 'cubic-bezier(.3, 1.1, .5, 1)' });
      }
      settle(`${print.dataset.from}'s photo is in the album.`);
    });
    reject.addEventListener('click', () => {
      const print = top();
      if (!print) return;
      if (calm.matches) print.remove();
      else {
        // A copy falls away, so the next print can be judged at once.
        const ghost = print.cloneNode(true);
        print.replaceWith();
        ghost.style.zIndex = 3;
        ghost.style.pointerEvents = 'none';
        queue.after(ghost);
        const box = queue.getBoundingClientRect();
        Object.assign(ghost.style, { position: 'fixed', left: `${box.left}px`, top: `${box.top}px`, width: `${box.width}px` });
        ghost.animate([{ transform: 'none', opacity: 1 }, { transform: 'translate(-60px, 320px) rotate(-28deg)', opacity: 0 }], { duration: 520, easing: 'ease-in' }).finished.finally(() => ghost.remove());
      }
      settle(`${print.dataset.from}'s photo was deleted.`);
    });
    $('#again').addEventListener('click', () => {
      $$('li', accepted).forEach((li) => li.replaceChildren());
      queue.prepend(...waiting);
      settle('Four new photos from guests.');
      approve.focus({ preventScroll: true });
    });
  }

  /* Themes */
  if ($('.looks')) {
    $$('.looks input').forEach((r) => r.addEventListener('change', () => { $('.invite').dataset.look = r.value; }));
  }

  /* Bursts */
  if ($('.burst')) {
    const burst = $('.burst');
    $('#stack').addEventListener('click', (e) => {
      const on = burst.dataset.on !== 'true';
      burst.dataset.on = String(on);
      e.currentTarget.setAttribute('aria-pressed', String(on));
      e.currentTarget.textContent = on ? 'Spread them out' : 'Stack similar shots';
      $('#burst-note').textContent = on ? 'Guests see one tile, with the best frame on top.' : 'Three near-identical frames in the album.';
    });
  }

  /* Visibility */
  if ($('.sheet-of-six')) {
    const six = $$('.sheet-of-six button');
    six.forEach((b) => b.addEventListener('click', () => {
      b.setAttribute('aria-pressed', String(b.getAttribute('aria-pressed') !== 'true'));
      const shown = six.filter((o) => o.getAttribute('aria-pressed') !== 'true').length;
      $('#seen-note').textContent = shown === six.length ? 'Guests can see all 6.' : `Guests can see ${shown} of 6.`;
    }));
  }

  /* Families: every photo that has at least one member in it. */
  if ($('.kin')) {
    const kin = $$('.kin button');
    const fan = $$('.fan img');
    kin.forEach((b) => b.addEventListener('click', () => {
      b.setAttribute('aria-pressed', String(b.getAttribute('aria-pressed') !== 'true'));
      const members = kin.filter((o) => o.getAttribute('aria-pressed') === 'true');
      const enough = members.length > 1;
      const ids = members.map((o) => o.dataset.id);
      const photos = Object.keys(album).filter((name) => enough && album[name].some((w) => ids.includes(w)));
      fan.forEach((img) => { img.hidden = !photos.includes(img.getAttribute('src').match(/(\w+)\.webp$/)[1]); });
      $('#kin-note').textContent = enough ? `${list(members.map((o) => o.textContent.trim()))}: ${photos.length} photos, one link.` : 'Pick at least two people.';
    }));
  }
}

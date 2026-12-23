'use strict';
{
  /* The rest of the toolbox: each block runs one card. */
  const $ = (s, el = document) => el.querySelector(s);
  const $$ = (s, el = document) => [...el.querySelectorAll(s)];
  const calm = matchMedia('(prefers-reduced-motion: reduce)');
  const pressed = (b) => b.getAttribute('aria-pressed') === 'true';
  const move = (el, frames, options) => (calm.matches ? Promise.resolve() : el.animate(frames, options).finished.catch(() => {}));
  const picked = (name) => $(`input[name=${name}]:checked`).value;

  /* Entry form */
  if ($('.entry')) {
    const fields = { phone: ['ask-phone', 'Phone number', 'Phone'], email: ['ask-email', 'Email address', 'Email'] };
    function entry() {
      const words = Object.entries(fields).map(([key, [name, label, short]]) => {
        const rule = picked(name);
        const row = $(`.entry-form [data-field=${key}]`);
        if (row.hidden && rule !== 'hidden') row.classList.add('fresh');
        if (rule === 'hidden') row.classList.remove('fresh');
        row.hidden = rule === 'hidden';
        row.firstChild.data = rule === 'optional' ? `${label} (optional)` : label;
        return [short, rule];
      });
      const by = (rule) => words.filter((w) => w[1] === rule).map((w) => w[0].toLowerCase());
      const must = ['a name', ...by('required').map((w) => (w === 'email' ? 'an email' : 'a phone number'))];
      const maybe = by('optional').join(' and ');
      const need = must.length > 1 ? `${must.slice(0, -1).join(', ')} and ${must.at(-1)}` : must[0];
      $('#entry-note').textContent = `Guests must give ${need}.${maybe ? ` ${maybe[0].toUpperCase()}${maybe.slice(1)} ${by('optional').length > 1 ? 'are' : 'is'} optional.` : ''}`;
    }
    $$('.entry-set input').forEach((r) => r.addEventListener('change', entry));
  }

  /* Highlights */
  if ($('.stars')) {
    const stars = $$('.stars button');
    const shelf = $('#picked');
    function star(b, on, moving) {
      b.setAttribute('aria-pressed', String(on));
      if (on) {
        const img = $('img', b).cloneNode();
        img.dataset.id = b.dataset.id;
        shelf.append(img);
        if (moving) move(img, [{ transform: 'scale(.3) rotate(-20deg)' }, { transform: 'none' }], { duration: 350, easing: 'cubic-bezier(.2,1.3,.4,1)' });
      } else $(`[data-id=${b.dataset.id}]`, shelf)?.remove();
      const n = shelf.children.length;
      $('#star-note').textContent = n ? `${n} photo${n > 1 ? 's' : ''} in Highlights.` : 'Nothing starred yet.';
    }
    stars.filter(pressed).forEach((b) => star(b, true, false));
    stars.forEach((b) => b.addEventListener('click', () => star(b, !pressed(b), true)));
  }

  /* Closing dates: days after 6 December */
  if ($('#day')) {
    const day = $('#day');
    const gates = $$('.gates li');
    day.addEventListener('input', () => {
      const n = Number(day.value) + 6;
      const date = n > 62 ? `${n - 62} Feb` : n > 31 ? `${n - 31} Jan` : `${n} Dec`;
      $('#today').textContent = date;
      day.setAttribute('aria-valuetext', date);
      const shut = gates.map((li) => {
        const closed = Number(day.value) > Number(li.dataset.until);
        li.classList.toggle('shut', closed);
        $('span', li).textContent = closed ? 'Closed' : 'Open';
        return closed;
      });
      const say = ['Everything is open.', 'No new uploads. Guests can still look and save.', 'Guests can look, but not save.', 'The album is closed. Your photos stay put.'][shut.filter(Boolean).length];
      if ($('#day-note').textContent !== say) $('#day-note').textContent = say;
    });
  }

  /* Downloads */
  if ($('.saving')) {
    const modes = {
      originals: ['Full-size photo', 'Guests get full-size photos.'],
      previews: ['Smaller copy', 'Guests get smaller copies, which load faster.'],
      none: ['View only', 'Guests can look, with no download button.'],
    };
    $$('input[name=save]').forEach((r) => r.addEventListener('change', () => {
      const box = $('.saving');
      box.dataset.mode = r.value;
      $('b', box).textContent = modes[r.value][0];
      $('.get', box).hidden = r.value === 'none';
      $('#save-note').textContent = modes[r.value][1];
    }));
  }

  /* QR card */
  if ($('#scan')) {
    $('#scan').addEventListener('click', (e) => {
      const on = !pressed(e.currentTarget);
      $('.scan').dataset.on = String(on);
      e.currentTarget.setAttribute('aria-pressed', String(on));
      e.currentTarget.textContent = on ? 'Put the phone away' : 'Scan it';
      $('#scan-note').textContent = on ? 'They sign in, and the photos are there.' : 'This one is real. It opens the Keepsake site.';
    });
  }

  /* Sorted exports */
  if ($('#export')) {
    const loose = $$('#loose img');
    const go = $('#export');
    let filed = false;
    const count = (li, n) => { $('span', li).textContent = n ? `${n} photo${n > 1 ? 's' : ''}` : 'Empty'; };
    go.addEventListener('click', async () => {
      if (go.getAttribute('aria-disabled') === 'true') return;
      if (filed) {
        loose.forEach((img) => img.classList.remove('filed'));
        $$('#folders li').forEach((li) => { li.replaceChildren(...$$('i, b, span', li)); count(li, 0); });
        go.textContent = 'Export guest uploads';
        $('#export-note').textContent = 'Six approved photos, all mixed up.';
        filed = false;
        return;
      }
      go.setAttribute('aria-disabled', 'true');
      const tally = {};
      await Promise.all(loose.map(async (img, i) => {
        const li = $(`#folders [data-name=${img.dataset.to}]`);
        const [a, b] = [img.getBoundingClientRect(), $('i', li).getBoundingClientRect()];
        const to = `translate(${b.left + b.width / 2 - a.left - a.width / 2}px, ${b.top + b.height / 2 - a.top - a.height / 2}px) scale(.6)`;
        await move(img, [{ transform: 'none' }, { transform: to }], { duration: 420, delay: i * 110, easing: 'cubic-bezier(.5,0,.6,1)' });
        const copy = img.cloneNode();
        img.classList.add('filed');
        $('i', li).before(copy);
        tally[img.dataset.to] = (tally[img.dataset.to] || 0) + 1;
        count(li, tally[img.dataset.to]);
        move($('i', li), [{ transform: 'scale(1.12)' }, { transform: 'none' }], { duration: 200 });
      }));
      filed = true;
      go.removeAttribute('aria-disabled');
      go.textContent = 'Mix them up again';
      $('#export-note').textContent = 'Three folders, one for each guest.';
    });
  }

  /* Domain */
  if ($('#domain')) {
    $('#domain').addEventListener('input', (e) => {
      const host = e.currentTarget.value.trim().toLowerCase().replace(/^https?:\/\//, '').replace(/[/?#\s].*$/, '') || 'photos.example.org';
      $$('.addresses mark').forEach((m) => { m.textContent = host; });
    });
  }

  /* Reminder: copy, then paste into a pretend group chat. */
  if ($('#nudge')) {
    const steps = ['Copy reminder', 'Paste it in the chat', 'Start again'];
    let step = 0;
    let copied = '';
    $('#nudge-key').addEventListener('click', (e) => {
      if (step === 0) copied = $('#nudge').value.trim();
      if (step === 1 && copied) {
        const p = document.createElement('p');
        p.textContent = copied;
        $('#sent').replaceChildren(p);
        move(p, [{ transform: 'translateY(40px) scale(.8)', opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 350, easing: 'cubic-bezier(.2,1.3,.4,1)' });
      }
      if (step === 2) $('#sent').replaceChildren();
      step = (step + 1) % 3;
      e.currentTarget.textContent = steps[step];
    });
  }
}

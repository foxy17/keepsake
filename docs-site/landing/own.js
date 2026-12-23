'use strict';
{
  /* Seven more feature cards, then the own-machine and open source sections. */
  const $ = (s, el = document) => el.querySelector(s);
  const $$ = (s, el = document) => [...el.querySelectorAll(s)];
  const root = document.currentScript.src.replace(/[^/]*$/, '');
  const calm = matchMedia('(prefers-reduced-motion: reduce)');
  const say = (id, text) => { const el = $(id); if (el.textContent !== text) el.textContent = text; };
  const onPick = (name, run) => $$(`input[name=${name}]`).forEach((r) => r.addEventListener('change', () => run(r.value)));
  const many = (n, word) => `${n} ${word}${n === 1 ? '' : 's'}`;

  /* Faces */
  if ($('.spotted')) {
    onPick('faces', (v) => {
      $('.spotted').dataset.show = v;
      say('#face-note', v === 'main' ? 'Two main people. Personal links use these.' : 'Solid boxes are the main people. Dashed ones are in the background.');
    });
  }

  /* Same person? */
  if ($('.twins')) {
    const twins = $('.twins');
    const twin = (state, count, note) => {
      twins.dataset.state = state;
      $('#twin-count').textContent = count;
      $('#twin-keys').hidden = state !== 'ask';
      $('#twin-again').hidden = state === 'ask';
      $(state === 'ask' ? '#twin-keys button' : '#twin-again button').focus({ preventScroll: true });
      say('#twin-note', note);
    };
    const [same, apart] = $$('#twin-keys button');
    same.addEventListener('click', () => twin('same', '32 photos', 'Merged. Meera now has all 32 photos.'));
    apart.addEventListener('click', () => twin('apart', '28 photos', 'Kept apart.'));
    $('#twin-again button').addEventListener('click', () => twin('ask', '28 photos', 'Maybe the same person?'));
  }

  /* Wider or narrower matches */
  if ($('#matches')) {
    const matches = $$('#matches img');
    let shown = 2;
    function match(step) {
      shown = Math.min(matches.length, Math.max(1, shown + step));
      matches.forEach((img, i) => img.classList.toggle('out', i >= shown));
      say('#match-note', `${many(shown, 'photo')}. ${['Only the surest match.', 'These are the surest matches.', 'One more likely match.', 'Found Riya in the background, too.'][shown - 1]}`);
    }
    match(0);
    $('#wider').addEventListener('click', () => match(1));
    $('#fewer').addEventListener('click', () => match(-1));
  }

  /* Access log */
  if ($('.visits')) {
    const visits = $$('.visits details');
    $('#log-search').addEventListener('input', (e) => {
      const q = e.currentTarget.value.trim().toLowerCase();
      visits.forEach((d) => { d.hidden = !d.dataset.name.includes(q); });
      const found = visits.filter((d) => !d.hidden);
      if (q && found.length === 1) found[0].open = true;
      say('#log-note', !q ? '3 guests visited.' : found.length ? `${many(found.length, 'guest')} found.` : 'No guest by that name.');
    });
  }

  /* Drive import */
  if ($('#drive')) {
    const files = $$('#drive img');
    const bar = $('#drive-bar');
    const drive = $('#drive-key');
    let copying = false;
    drive.addEventListener('click', async () => {
      if (copying) return;
      copying = true;
      drive.setAttribute('aria-disabled', 'true');
      files.forEach((f) => f.classList.remove('in'));
      bar.value = 0;
      say('#drive-note', 'Copying…');
      for (const f of files) {
        if (!calm.matches) await new Promise((r) => { setTimeout(r, 280); });
        f.classList.add('in');
        bar.value += 1;
        if (!calm.matches) f.animate([{ transform: 'translateY(-22px) scale(.8)' }, { transform: 'none' }], { duration: 300, easing: 'cubic-bezier(.2,1.3,.4,1)' });
      }
      say('#drive-note', 'All 6 copied. Your Drive is unchanged.');
      drive.textContent = 'Import again';
      drive.removeAttribute('aria-disabled');
      copying = false;
    });
  }

  /* Event status */
  if ($('.door')) {
    const status = {
      open: ['Can look around', 'Can come in', 'The album is open to everyone with the link.'],
      locked: ['Can look around', "Can't come in", 'No new guests, and nobody gets thrown out.'],
      closed: ["Can't look", "Can't come in", 'Shut for everyone. Your photos stay where they are.'],
    };
    onPick('status', (v) => {
      $$('.door li').forEach((li, i) => {
        $('strong', li).textContent = status[v][i];
        li.classList.toggle('no', status[v][i].startsWith("Can't"));
      });
      say('#status-note', status[v][2]);
    });
  }

  /* Link preview */
  if ($('.linked')) {
    onPick('cover', (v) => { $('#unfurl-img').src = `${root}img/${v}.webp`; });
    $('#event-name').addEventListener('input', (e) => { $('#unfurl-name').textContent = e.currentTarget.value.trim() || 'Your event'; });
  }

  /* Where does it go? */
  if ($('.route')) {
    const route = $('.route');
    const routes = {
      photos: 'They stay in the folder you chose. Keepsake makes an index and previews next to its own data.',
      selfie: "It goes to your machine and is matched there. The picture isn't saved to disk, and the match is forgotten after about an hour idle.",
      uploads: "They land in Keepsake's data folder on your machine and wait for your approval.",
      visits: "They're kept in a database file on your machine. You can export the log whenever you like.",
    };
    const send = () => {
      route.classList.remove('go');
      if (route.dataset.item === 'photos') return;
      route.getBoundingClientRect(); // restarts the animation
      route.classList.add('go');
    };
    onPick('route', (v) => {
      route.dataset.item = v;
      say('#route-note', routes[v]);
      send();
    });
  }

  /* Commands */
  if ($('.shell')) {
    const commands = {
      server: ['curl -fsSL https://foxy17.github.io/keepsake/install.sh | sh', 'Paste this into your Linux server. Stop whenever you like and run it again to continue.'],
      build: ['git clone https://github.com/foxy17/keepsake\ncd keepsake\nnpm --prefix web ci\nnpm --prefix web run build\ncargo build --release --locked -p photofinder', 'On Linux, with Rust, Node.js and the HEIC libraries installed.'],
      move: ['.\\Keepsake.exe send user@server "D:\\KeepsakeExport"', 'Index on your Windows PC, then send the gallery. If the connection drops, run it again.'],
    };
    const pre = $('.shell pre');
    const copy = $('.cmd-tools button');
    const measure = () => { $('.cmd-tools span').hidden = pre.scrollWidth <= pre.clientWidth; };
    new ResizeObserver(measure).observe(pre);
    copy.hidden = !navigator.clipboard;
    copy.addEventListener('click', async () => {
      try {
        await navigator.clipboard.writeText(pre.textContent);
        copy.textContent = 'Copied';
      } catch {
        window.getSelection().selectAllChildren(pre);
        copy.textContent = 'Selected';
      }
      setTimeout(() => { copy.textContent = 'Copy code'; }, 2000);
    });
    const tabs = $$('.shell [data-cmd]');
    tabs.forEach((b) => b.addEventListener('click', () => {
      tabs.forEach((o) => o.setAttribute('aria-pressed', String(o === b)));
      [$('#cmd').textContent, $('#cmd-note').textContent] = commands[b.dataset.cmd];
      pre.scrollLeft = 0;
      copy.textContent = 'Copy code';
      measure();
    }));
  }
}

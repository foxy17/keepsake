'use strict';
{
  const $ = (s, el = document) => el.querySelector(s);
  const $$ = (s, el = document) => [...el.querySelectorAll(s)];
  const calm = matchMedia('(prefers-reduced-motion: reduce)');
  document.documentElement.classList.add('js');

  /* ---------- The line: three ropes, the prints and the bulbs on them ---------- */

  const NODES = 25;
  const STEP = 1 / 60;
  const GRAVITY = 1500;
  const hero = $('.hero');
  const stage = $('#stage');
  const pole = $('.pole');
  const ropePaths = $$('.ropes path');
  const bulbBox = $('.bulbs');
  const prints = $$('.print').map((el, i) => ({ el, who: el.dataset.who.split(' '), rope: i < 3 ? 1 : 2, node: [4, 12, 20][i % 3], rest: [-0.05, 0.03, 0.06, 0.04, -0.06, 0.02][i], angle: 0, spin: 0 }));
  let ropes = [];
  let bulbs = [];
  let held = null;

  /** Bulb glow as printed dots that shrink towards the edge, drawn once. */
  function drawGlow() {
    const c = document.createElement('canvas');
    c.width = c.height = 260;
    const g = c.getContext('2d');
    g.fillStyle = '#ffdf8d';
    for (let y = 0; y < 38; y++) for (let x = 0; x < 38; x++) {
      const px = x * 7 + (y % 2) * 3.5, py = y * 7;
      const r = 3.1 * (1 - Math.hypot(px - 130, py - 130) / 128);
      if (r > 0.3) { g.beginPath(); g.arc(px, py, r, 0, 7); g.fill(); }
    }
    stage.style.setProperty('--glow', `url(${c.toDataURL()})`);
  }

  function makeRope(x1, y1, x2, y2, sag, loaded) {
    const chord = Math.hypot(x2 - x1, y2 - y1);
    const pts = Array.from({ length: NODES }, (_, i) => {
      const t = i / (NODES - 1);
      const x = x1 + (x2 - x1) * t, y = y1 + (y2 - y1) * t + 4 * sag * t * (1 - t);
      return { x, y, px: x, py: y, w: i === 0 || i === NODES - 1 ? 0 : loaded.includes(i) ? 0.35 : 1 };
    });
    return { pts, len: (chord * (1 + (8 / 3) * (sag / chord) ** 2)) / (NODES - 1) };
  }

  function layout() {
    const W = hero.clientWidth;
    const wide = W >= 900;
    const pw = wide ? Math.min(W * 0.137, 250) : Math.min((W - 40) / 3.15, 210);
    const ph = pw * 1.42;
    const at = prints.slice(0, 3).map((p) => p.node);
    stage.style.setProperty('--pw', `${pw}px`);
    if (wide) {
      const x = W * 0.455, top = 104, sag = W * 0.035;
      const low = top + sag + ph + 34;
      ropes = [makeRope(-10, 62, x, top, W * 0.012, []), makeRope(x, top, W + 14, top - 10, sag, at), makeRope(x, low, W + 14, low - 16, sag, at)];
      hero.style.minHeight = `${low + sag + ph + W * 0.15}px`;
      pole.setAttribute('d', `M${x} ${top - 12}V${hero.offsetHeight - W * 0.1}`);
      stage.style.height = '';
    } else {
      const sag = W * 0.05, low = 34 + sag + ph + 34;
      ropes = [makeRope(-10, -60, -10, -61, 1, []), makeRope(-12, 26, W + 12, 18, sag, at), makeRope(-12, low, W + 12, low + 10, sag, at)];
      hero.style.minHeight = '';
      pole.setAttribute('d', '');
      stage.style.height = `${low + sag + ph + 24}px`;
    }
    const spots = [wide ? [3, 6, 9, 12, 15, 18, 21] : [], [1, 8, 16, 23], [1, 8, 16, 23]];
    bulbs.forEach((b) => b.el.remove());
    bulbs = spots.flatMap((nodes, rope) => nodes.map((node) => {
      const el = document.createElement('div');
      el.className = 'bulb';
      el.innerHTML = '<svg viewBox="0 0 18 30"><path d="M5 0h8v8H5z" fill="#1c0f16"/><path class="glass" d="M9 7c5 3 8 6 8 11a8 8 0 0 1-16 0c0-5 3-8 8-11Z"/></svg>';
      bulbBox.append(el);
      return { el, rope, node };
    }));
    prints.forEach((p) => { p.angle = p.rest; p.spin = 0; });
    for (let i = 0; i < 240; i++) step();
    draw();
  }

  function step() {
    for (const { pts, len } of ropes) {
      for (const p of pts) {
        if (!p.w) continue;
        const vx = (p.x - p.px) * 0.978, vy = (p.y - p.py) * 0.978;
        p.px = p.x; p.py = p.y;
        p.x += vx; p.y += vy + GRAVITY * STEP * STEP;
      }
      for (let k = 0; k < 10; k++) for (let i = 1; i < pts.length; i++) {
        const a = pts[i - 1], b = pts[i];
        const dx = b.x - a.x, dy = b.y - a.y, d = Math.hypot(dx, dy) || 1;
        const f = (d - len) / d / (a.w + b.w || 1);
        a.x += dx * f * a.w; a.y += dy * f * a.w;
        b.x -= dx * f * b.w; b.y -= dy * f * b.w;
      }
    }
    if (held) {
      const n = ropes[held.print.rope].pts[held.print.node];
      n.x += (held.x - n.x) * 0.35; n.y += (held.y - n.y) * 0.35;
    }
    for (const p of prints) {
      const n = ropes[p.rope].pts[p.node];
      const vx = n.x - n.px;
      const push = vx - (p.vx ?? vx);
      p.vx = vx;
      p.spin += (-34 * Math.sin(p.angle - p.rest) - 1.5 * p.spin) * STEP + push * 0.16;
      p.angle = Math.max(-0.6, Math.min(0.6, p.angle + p.spin * STEP));
    }
  }

  function draw() {
    ropes.forEach(({ pts }, i) => ropePaths[i].setAttribute('d', 'M' + pts.map((p) => `${p.x.toFixed(1)} ${p.y.toFixed(1)}`).join('L')));
    const pw = parseFloat(stage.style.getPropertyValue('--pw'));
    for (const p of prints) {
      const n = ropes[p.rope].pts[p.node];
      p.el.style.transform = `translate(${(n.x - pw / 2).toFixed(1)}px, ${(n.y + 8).toFixed(1)}px) rotate(${p.angle.toFixed(4)}rad)`;
    }
    for (const b of bulbs) {
      const n = ropes[b.rope].pts[b.node];
      b.el.style.transform = `translate(${n.x.toFixed(1)}px, ${n.y.toFixed(1)}px)`;
    }
  }

  /* The loop sleeps once everything hangs still or the hero is out of view. */
  let frame = 0, last = 0, debt = 0, still = 0, seen = true;
  function tick(now) {
    debt = Math.min(debt + (now - last) / 1000, 0.05);
    last = now;
    while (debt >= STEP) { step(); debt -= STEP; }
    draw();
    const moving = held || prints.some((p) => Math.abs(p.spin) > 0.012) || ropes.some((r) => r.pts.some((p) => Math.abs(p.x - p.px) + Math.abs(p.y - p.py) > 0.06));
    still = moving ? 0 : still + 1;
    frame = seen && still < 30 ? requestAnimationFrame(tick) : 0;
  }
  function wake() {
    if (frame || calm.matches || !seen) return;
    still = 0; debt = 0; last = performance.now();
    frame = requestAnimationFrame(tick);
  }
  new IntersectionObserver(([e]) => { seen = e.isIntersecting; if (seen) wake(); }).observe(hero);

  function nudge(p, force) {
    const n = ropes[p.rope].pts[p.node];
    n.px -= force; p.spin += force * 0.35;
    wake();
  }

  /* Grab a print and pull the line. A mouse passing by stirs it like a breeze. */
  const local = (e) => { const r = stage.getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top]; };
  for (const p of prints) {
    p.el.addEventListener('pointerdown', (e) => {
      if (calm.matches || e.button) return;
      const [x, y] = local(e), n = ropes[p.rope].pts[p.node];
      held = { print: p, dx: n.x - x, dy: n.y - y, x: n.x, y: n.y };
      p.el.setPointerCapture(e.pointerId);
      p.el.classList.add('held');
      wake();
    });
    p.el.addEventListener('pointermove', (e) => {
      if (held?.print !== p) return;
      const [x, y] = local(e);
      held.x = x + held.dx; held.y = y + held.dy;
    });
    for (const type of ['pointerup', 'pointercancel', 'lostpointercapture']) p.el.addEventListener(type, () => {
      if (held?.print === p) held = null;
      p.el.classList.remove('held');
    });
    p.el.addEventListener('pointerenter', (e) => { if (e.pointerType === 'mouse' && !held && !calm.matches) nudge(p, Math.max(-5, Math.min(5, e.movementX * 0.35))); });
  }

  /* ---------- Pick a guest: only their photos stay lit ---------- */

  const result = $('#result');
  const radios = $$('.faces input');
  const petalBox = $('.petals');
  const nameOf = (id) => id[0].toUpperCase() + id.slice(1);
  let timers = [];

  function light(id, stagger) {
    timers.forEach(clearTimeout);
    timers = [];
    const later = (ms, fn) => { if (stagger) timers.push(setTimeout(fn, ms)); else fn(); };
    const near = new Set();
    let hit = 0;
    for (const p of prints) {
      const on = p.who.includes(id);
      if (on) bulbs.filter((b) => b.rope === p.rope && Math.abs(b.node - p.node) <= 4).forEach((b) => near.add(b));
      later(on ? 120 + 130 * hit++ : 0, () => {
        p.el.classList.toggle('dim', !on);
        if (on && stagger) { nudge(p, hit % 2 ? 3 : -3); petals(p); }
      });
    }
    bulbs.forEach((b) => later(60, () => b.el.classList.toggle('on', near.has(b) || b.rope === 0)));
  }

  function petals(p) {
    if (calm.matches) return;
    const n = ropes[p.rope].pts[p.node];
    const pw = p.el.offsetWidth;
    for (let i = 0; i < 6; i++) {
      const el = document.createElement('i');
      el.className = 'petal';
      el.style.background = ['#f7abb0', '#ffdf8d', '#ac333c'][i % 3];
      petalBox.append(el);
      const x = n.x + (Math.random() - 0.5) * pw, y = n.y + pw * (0.3 + Math.random() * 0.6);
      const dx = (Math.random() - 0.5) * 160, fall = 220 + Math.random() * 200;
      el.animate([
        { transform: `translate(${x}px, ${y}px) rotate(0)`, opacity: 1 },
        { transform: `translate(${x + dx}px, ${y - 30 + fall / 3}px) rotate(200deg)`, opacity: 1, offset: 0.4 },
        { transform: `translate(${x + dx * 0.6}px, ${y + fall}px) rotate(420deg)`, opacity: 0 }
      ], { duration: 1500 + Math.random() * 900, easing: 'ease-in' }).finished.finally(() => el.remove());
    }
  }

  function choose(id) {
    const count = prints.filter((p) => p.who.includes(id)).length;
    const face = $(`#guest-${id} + .face`);
    $(`#guest-${id}`).checked = true;
    face.classList.remove('snap');
    void face.offsetWidth;
    face.classList.add('snap');
    light(id, !calm.matches);
    const extra = id === 'riya' ? ' Look behind the dancers.' : '';
    result.textContent = `${nameOf(id)} is in ${count} of these ${prints.length} photos.${extra}`;
  }
  radios.forEach((r) => r.addEventListener('change', () => { clearTimeout(opening); choose(r.value); }));

  drawGlow();
  layout();
  let opening;
  if (calm.matches) choose('meera');
  else {
    // The lights come on along the line, then the first guest is found.
    bulbs.forEach((b, i) => setTimeout(() => b.el.classList.add('on'), 150 + i * 60));
    prints.forEach((p, i) => nudge(p, i % 2 ? -4 : 4));
    opening = setTimeout(() => choose('meera'), 1500);
  }
  let width = hero.clientWidth;
  addEventListener('resize', () => {
    if (hero.clientWidth === width) return;
    width = hero.clientWidth;
    layout();
    const picked = radios.find((r) => r.checked);
    if (picked) light(picked.value, false);
  });

  /* ---------- Further down ---------- */

  const table = $('#table');
  $$('.tabs button').forEach((b) => b.addEventListener('click', () => {
    table.dataset.view = b.dataset.view;
    $$('.tabs button').forEach((o) => o.setAttribute('aria-pressed', String(o === b)));
  }));

  const showLog = () => $('.tabs [data-view=host]').click();
  $('nav a[href="#log"]').addEventListener('click', showLog);
  if (location.hash === '#log') showLog();
  window.addEventListener('hashchange', () => { if (location.hash === '#log') showLog(); });

  /* Each feature shows its own screen. On narrow screens it opens under the feature. */
  const taped = $('.taped');
  const home = taped.parentElement;
  const screen = $('img', taped);
  const features = $$('.feature button');
  const narrow = matchMedia('(max-width: 899px)');
  const shots = Object.fromEntries(features.map((b) => [b.dataset.shot, `img/${b.dataset.shot}.webp`]));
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

  /* The camera prints a photo from the same album; the last three stay in the tray. */
  const tray = $('#tray');
  const booth = $('.booth');
  let shot = 0;
  function develop(moving) {
    const src = $('img', prints[[1, 4, 3, 0, 2, 5][shot % 6]].el).getAttribute('src');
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

import { $, $$, asset } from '../dom.js';
import { GUESTS } from '../story/photos.js';

const NUMBERS = ['none', 'one', 'two', 'three', 'four', 'five', 'six', 'seven', 'eight'];

let guest = 'meera';
let picked = false;
let scene = null;

export function guestName() {
  return GUESTS[guest].name;
}

/** The 3D scene follows the picker while it runs. Pass null to go back to still pictures. */
export function connectScene(next) {
  scene = next;
  render();
}

export function setUpPicker() {
  for (const input of $$('[name=guest]')) {
    input.addEventListener('change', () => pick(input.value));
    if (input.checked) pick(input.value); // browsers restore form choices on reload
  }
}

function pick(id) {
  guest = id;
  picked = true;
  $('.found').textContent = `${guestName()} is in ${NUMBERS[GUESTS[id].photos.length]} of them.`;
  render();
}

function render() {
  for (const el of $$('[data-name]')) el.textContent = guestName();
  const selfie = $('.selfie');
  selfie.src = asset(`${guest}.webp`);
  selfie.alt = `A selfie of ${guestName()}, one of the made-up guests`;

  if (scene) scene.pick(guest, picked);
  else showStills();
}

function showStills() {
  const stills = { 0: picked ? `pick-${guest}` : '0', 2: `2-${guest}`, 3: `3-${guest}` };
  for (const [beat, file] of Object.entries(stills)) {
    const still = $(`[data-beat="${beat}"] .still`);
    $$('source[type]', still).forEach((source) => source.remove()); // only the opening still has AVIF copies
    $('source', still).srcset = asset(`still-${file}-small.webp`);
    $('img', still).src = asset(`still-${file}.webp`);
  }
}

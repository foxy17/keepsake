import { $, $$ } from '../dom.js';

const BLOCKED = 'The browser blocked copying. The text is selected, so copy it with your keyboard.';

export function setUpCopyButtons() {
  for (const box of $$('.command')) {
    const button = $('button', box);
    const code = $('code', box);
    const note = box.nextElementSibling;
    button.hidden = false;
    button.addEventListener('click', async () => {
      try {
        await navigator.clipboard.writeText(code.textContent);
        note.textContent = 'Copied.';
      } catch {
        getSelection().selectAllChildren(code);
        note.textContent = BLOCKED;
      }
    });
  }
}

import { $, $$ } from './dom.js';
import { guestName } from './ui/picker.js';

/** Wraps each word so it can animate. Screen readers get an unbroken copy of the heading. */
export function splitHeading(heading) {
  const original = [...heading.childNodes];
  const readable = span(
    'sr',
    original.map((node) => node.cloneNode(true)),
  );
  const words = span('words', original.flatMap(toWords));
  words.setAttribute('aria-hidden', 'true');
  heading.replaceChildren(readable, words);

  return {
    words: $$('.word > span', words),
    undo() {
      heading.replaceChildren(...original);
      const name = $('[data-name]', heading);
      if (name) name.textContent = guestName();
    },
  };
}

function toWords(node, index, nodes) {
  if (node.nodeType !== Node.TEXT_NODE) {
    const punctuation = nodes[index + 1]?.textContent.match(/^[.,]/)?.[0] ?? '';
    return [word(node.cloneNode(true), punctuation)];
  }
  const text = index > 0 ? node.textContent.replace(/^[.,]/, '') : node.textContent;
  return text
    .split(/(\s+)/)
    .filter(Boolean)
    .map((part) => (part.trim() ? word(part) : ' '));
}

function word(...content) {
  return span('word', [span('', content)]);
}

function span(className, children) {
  const el = document.createElement('span');
  if (className) el.className = className;
  el.append(...children);
  return el;
}

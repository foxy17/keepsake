import { $, $$ } from '../dom.js';

/** On wide screens the dashboard screenshots share one frame that follows the text. */
export function setUpDashboard() {
  const articles = $$('.host-list article');
  const frame = $('.host-frame');
  const shots = articles.map((article) => {
    const shot = $('img', article).cloneNode();
    shot.alt = '';
    shot.className = article.className;
    return frame.appendChild(shot);
  });

  function show(current) {
    articles.forEach((article, i) => article.classList.toggle('on', i === current));
    shots.forEach((shot, i) => {
      shot.classList.toggle('on', i === current);
      shot.classList.toggle('past', i < current);
    });
  }

  $('.host-body').classList.add('is-live');
  show(0);

  const middleOfScreen = { rootMargin: '-50% 0px -50% 0px' };
  const observer = new IntersectionObserver((entries) => {
    const entry = entries.find((e) => e.isIntersecting);
    if (entry) show(articles.indexOf(entry.target));
  }, middleOfScreen);
  articles.forEach((article) => observer.observe(article));
}

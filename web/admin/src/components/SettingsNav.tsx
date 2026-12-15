import { useEffect, useState } from 'preact/hooks';
import './SettingsNav.css';

type Section = readonly [id: string, title: string, description?: string];

export function SettingsNav({ sections }: { sections: Section[] }) {
  const [active, setActive] = useState(sections[0][0]);

  useEffect(() => {
    const targets = sections.map(([id]) => document.getElementById(id)).filter((el): el is HTMLElement => !!el);
    function update() {
      const bottom = window.innerHeight + window.scrollY >= document.documentElement.scrollHeight - 2;
      const top = (document.querySelector('.topbar')?.getBoundingClientRect().bottom ?? 0) + 48;
      const current = bottom ? targets.at(-1) : targets.filter(el => el.getBoundingClientRect().top <= top).at(-1);
      setActive(current?.id ?? sections[0][0]);
    }
    update();
    window.addEventListener('scroll', update, { passive: true });
    const observer = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(update);
    targets.forEach(el => observer?.observe(el));
    return () => {
      window.removeEventListener('scroll', update);
      observer?.disconnect();
    };
  }, [sections]);

  return <nav class="settings-nav" aria-label="Settings sections">
    {sections.map(([id, title, description]) => (
      <button key={id} type="button" aria-controls={id} aria-current={active === id ? 'location' : undefined}
        onClick={() => {
          const section = document.getElementById(id);
          section?.focus({ preventScroll: true });
          section?.scrollIntoView({ block: 'start' });
        }}>
        {title}
        {description && <small>{description}</small>}
      </button>
    ))}
  </nav>;
}

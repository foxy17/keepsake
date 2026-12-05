import { useEffect, useState } from 'preact/hooks';

export type Route =
  | { name: 'events' }
  | { name: 'event'; id: number }
  | { name: 'live' }
  | { name: 'log' }
  | { name: 'settings' };

/** `#/events`, `#/events/:id`, `#/live`, `#/log`, `#/settings`; anything else is the events list. */
export function parseHash(hash: string): Route {
  const parts = hash.replace(/^#\/?/, '').split('/').filter(Boolean);
  switch (parts[0]) {
    case 'events': {
      const id = Number(parts[1]);
      return parts[1] && Number.isInteger(id) && id > 0 ? { name: 'event', id } : { name: 'events' };
    }
    case 'live':
      return { name: 'live' };
    case 'log':
      return { name: 'log' };
    case 'settings':
      return { name: 'settings' };
    default:
      return { name: 'events' };
  }
}

export function hrefFor(route: Route): string {
  return route.name === 'event' ? `#/events/${route.id}` : `#/${route.name}`;
}

export function navigate(route: Route): void {
  window.location.hash = hrefFor(route);
}

/** The current route, updated on `hashchange`. */
export function useRoute(): Route {
  const [route, setRoute] = useState(() => parseHash(window.location.hash));
  useEffect(() => {
    const onChange = () => setRoute(parseHash(window.location.hash));
    window.addEventListener('hashchange', onChange);
    onChange();
    return () => window.removeEventListener('hashchange', onChange);
  }, []);
  return route;
}

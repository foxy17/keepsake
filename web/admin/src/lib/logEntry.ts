import type { LogEntry } from '@photofinder/shared';
import { plural } from './format';

const num = (v: unknown): number | null => (typeof v === 'number' ? v : null);
const str = (v: unknown): string | null => (typeof v === 'string' && v ? v : null);
const field = (e: LogEntry, key: string): unknown =>
  e.detail && typeof e.detail === 'object' && !Array.isArray(e.detail) ? e.detail[key] : undefined;

/**
 * The photo a view or download names: its filename (the delivered `.jpg` for converted
 * downloads), else `photo #id` for entries logged before names were recorded.
 */
function photoLabel(e: LogEntry): string {
  const name = str(field(e, 'name'));
  if (name) return name;
  const id = num(field(e, 'photo_id'));
  return id === null ? 'a photo' : `photo #${id}`;
}

/** What happened, in plain words. */
export function describeEntry(e: LogEntry): string {
  const smaller = field(e, 'mode') === 'previews' ? ' (smaller copy)' : '';
  switch (e.kind) {
    case 'enter': {
      const folder = str(field(e, 'folder'));
      if (folder) return `Opened the folder ${folder}`;
      return num(field(e, 'link_id')) === null ? 'Entered the event' : 'Entered through a personal or family link';
    }
    case 'enter_failed': {
      const name = field(e, 'name');
      return typeof name === 'string' && name ? `Wrong password (typed name: ${name})` : 'Wrong password';
    }
    case 'search': {
      const n = num(field(e, 'matches'));
      return n === null ? 'Searched with a selfie' : `Searched with a selfie · ${plural(n, 'match', 'matches')}`;
    }
    case 'view':
      return `Viewed ${photoLabel(e)}`;
    case 'download':
      return `Downloaded ${photoLabel(e)}` + smaller;
    case 'zip': {
      const n = num(field(e, 'count'));
      return (n === null ? 'Downloaded a zip' : `Downloaded ${plural(n, 'photo')} as a zip`) + smaller;
    }
    case 'upload': {
      const name = str(field(e, 'name'));
      return name ? `Added a photo: ${name}` : 'Added a photo';
    }
    default:
      return e.kind;
  }
}

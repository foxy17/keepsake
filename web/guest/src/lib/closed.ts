// Guest text for an album whose link or downloads have closed. The server answers 410
// `event_expired` once the link has expired and 403 `downloads_closed` once downloads have.
import { ApiError } from '../api';

export const ALBUM_CLOSED = 'This album has closed.';
export const DOWNLOADS_CLOSED = 'Downloads for this album have closed.';

/** "This album closed on 14 March 2027." in the browser's locale and time zone; without a date, "This album has closed." */
export function closedText(expiresAt: number | null | undefined, locale?: string): string {
  if (expiresAt == null) return ALBUM_CLOSED;
  const date = new Date(expiresAt * 1000);
  if (Number.isNaN(date.getTime())) return ALBUM_CLOSED;
  const day = date.toLocaleDateString(locale, { day: 'numeric', month: 'long', year: 'numeric' });
  return `This album closed on ${day}.`;
}

/** Guest text for the two expiry errors; null for any other error. */
export function closedErrorMessage(e: unknown): string | null {
  if (!(e instanceof ApiError)) return null;
  if (e.code === 'event_expired') return ALBUM_CLOSED;
  if (e.code === 'downloads_closed') return DOWNLOADS_CLOSED;
  return null;
}

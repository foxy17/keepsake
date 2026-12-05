import type {
  ApiErrorBody,
  EnterRequest,
  EventPublic,
  GuestPage,
  GuestSessionInfo,
  PhotoIds,
  PhotoPage,
  Scope,
  SelfieStatus,
  SelfieTicket,
} from '@photofinder/shared';

export interface GuestApi {
  event(): Promise<EventPublic>;
  enter(req: EnterRequest): Promise<GuestSessionInfo>;
  uploadSelfie(jpeg: Blob): Promise<SelfieTicket>;
  selfieStatus(ticket: string): Promise<SelfieStatus>;
  photos(q: { scope: Scope; offset: number; limit: number; adjust: number }): Promise<PhotoPage>;
  photoIds(scope: Scope, adjust: number): Promise<PhotoIds>;
  heartbeat(page: GuestPage): Promise<void>;
  thumbUrl(id: number): string;
  previewUrl(id: number): string;
  downloadUrl(id: number): string;
  zipUrl(): string;
  coverUrl(): string;
}

export class ApiError extends Error {
  status: number;
  code: string;
  retryAfterSecs?: number;

  constructor(status: number, code: string, message: string, retryAfterSecs?: number) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.code = code;
    this.retryAfterSecs = retryAfterSecs;
  }
}

async function toError(res: Response): Promise<ApiError> {
  let body: Partial<ApiErrorBody> = {};
  try {
    body = (await res.json()) as Partial<ApiErrorBody>;
  } catch {
    // Not JSON (proxy error page, empty body): fall back to the status.
  }
  const header = Number(res.headers.get('Retry-After'));
  const retry = body.retry_after_secs ?? (Number.isFinite(header) && header > 0 ? header : undefined);
  // message stays empty unless the server sent one, so callers can tell real guest-facing text apart.
  return new ApiError(res.status, body.error ?? `http_${res.status}`, body.message ?? '', retry);
}

async function call(url: string, init?: RequestInit): Promise<Response> {
  let res: Response;
  try {
    res = await fetch(url, { credentials: 'same-origin', ...init });
  } catch {
    throw new ApiError(0, 'network', 'network error');
  }
  if (!res.ok) throw await toError(res);
  return res;
}

async function json<T>(url: string, init?: RequestInit): Promise<T> {
  return (await (await call(url, init)).json()) as T;
}

/** True for failures that may clear up on their own: no connection, or a proxy/tunnel error page. */
export function isTransient(e: unknown): boolean {
  return e instanceof ApiError && (e.code === 'network' || (e.status >= 500 && e.code.startsWith('http_')));
}

/** GET a single-photo download as a blob, so a refusal can be shown in the page instead of the browser. */
export async function fetchDownload(url: string): Promise<{ blob: Blob; filename: string | null }> {
  const res = await call(url);
  return { blob: await res.blob(), filename: filenameFrom(res.headers.get('Content-Disposition')) };
}

export function filenameFrom(disposition: string | null): string | null {
  if (!disposition) return null;
  const star = /filename\*=(?:UTF-8|utf-8)''([^;]+)/i.exec(disposition);
  if (star) {
    try {
      return decodeURIComponent(star[1].trim());
    } catch {
      // fall through to the plain form
    }
  }
  const plain = /filename="?([^";]+)"?/.exec(disposition);
  return plain ? plain[1].trim() : null;
}

function post(body: unknown): RequestInit {
  return { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) };
}

export function httpGuestApi(slug: string): GuestApi {
  const base = `/e/${encodeURIComponent(slug)}/api`;
  return {
    event: () => json(`${base}/event`),
    enter: (req) => json(`${base}/enter`, post(req)),
    uploadSelfie: (jpeg) => {
      const form = new FormData();
      form.append('selfie', jpeg, 'selfie.jpg');
      return json(`${base}/selfie`, { method: 'POST', body: form });
    },
    selfieStatus: (ticket) => json(`${base}/selfie/${encodeURIComponent(ticket)}`),
    photos: ({ scope, offset, limit, adjust }) =>
      json(`${base}/photos?${new URLSearchParams({ scope, offset: `${offset}`, limit: `${limit}`, adjust: `${adjust}` })}`),
    photoIds: (scope, adjust) => json(`${base}/photo-ids?${new URLSearchParams({ scope, adjust: `${adjust}` })}`),
    heartbeat: async (page) => {
      await call(`${base}/heartbeat`, post({ page }));
    },
    thumbUrl: (id) => `${base}/photos/${id}/thumb`,
    previewUrl: (id) => `${base}/photos/${id}/preview`,
    downloadUrl: (id) => `${base}/photos/${id}/download`,
    zipUrl: () => `${base}/zip`,
    coverUrl: () => `${base}/cover`,
  };
}

export const ALL_PHOTOS_OFF = 'All photos is no longer available. Showing your photos.';
export const DOWNLOADS_OFF = 'Downloads have been turned off for this event.';
export const RETAKE = 'Something interrupted the search. Please take your selfie again.';

/** Guest-facing text for an error from any GuestApi call. */
export function errorMessage(e: unknown): string {
  if (!(e instanceof ApiError)) return 'Something went wrong. Please try again.';
  switch (e.code) {
    case 'wrong_password':
      return "That password isn't right.";
    case 'rate_limited':
      return e.retryAfterSecs != null
        ? `Too many tries. Try again in ${e.retryAfterSecs} s.`
        : 'Too many tries. Try again in a minute.';
    case 'event_locked':
      return "This event isn't accepting new guests.";
    case 'event_closed':
      return 'This event is closed.';
    case 'not_found':
      return "This link doesn't match an event.";
    case 'invalid':
      return e.message || 'Please check your name and phone or email, then try again.';
    case 'all_photos_disabled':
      return ALL_PHOTOS_OFF;
    case 'downloads_disabled':
      return DOWNLOADS_OFF;
    case 'file_missing':
      return "This photo isn't available to download right now.";
    case 'no_selfie':
      return RETAKE;
    case 'name_required':
      return 'Please enter your name.';
    case 'contact_required':
      return 'Please enter a phone number or email.';
    case 'models_not_ready':
      return 'The gallery is still starting up. Try again in a minute.';
    case 'queue_full':
      return 'Lots of guests are searching right now. Try again in a moment.';
    case 'network':
      return "We can't reach the gallery. Check your connection and try again.";
    default:
      return 'Something went wrong. Please try again.';
  }
}

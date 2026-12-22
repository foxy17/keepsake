import type {
  ApiErrorBody,
  EnterRequest,
  LinkAttachRequest,
  EventPublic,
  FamilyInfo,
  GuestPage,
  GuestSessionInfo,
  GuestUploads,
  PhotoIds,
  PhotoPage,
  Scope,
  SelfieStatus,
  SelfieTicket,
  UploadReceipt,
} from '@photofinder/shared';
import { httpThumbBatch } from './lib/thumbFetch';

/** Called once per requested id as its record arrives; `null` means the server would not serve it. */
export type ThumbSink = (id: number, jpeg: Blob | null) => void;
export interface ThumbBatchOptions {
  signal?: AbortSignal;
  /** Keep the browser's HTTP cache out of it (the page stores thumbnails itself). */
  noStore?: boolean;
}
export type ThumbBatchFetch = (ids: number[], onThumb: ThumbSink, opts?: ThumbBatchOptions) => Promise<void>;

export interface UploadOptions {
  requestId?: string;
  signal?: AbortSignal;
  /** Bytes of the request body sent so far, and its total. */
  onProgress?: (sent: number, total: number) => void;
}

/** One page of a photo list (`GET /photos`). `showHidden` lists hidden shots too, marked `hidden`. */
export interface PhotosRequest {
  scope: Scope;
  offset: number;
  limit: number;
  adjust: number;
  showHidden?: boolean;
  ungrouped?: boolean;
  best?: boolean;
}

export interface GuestApi {
  readonly folder?: boolean;
  /** `linkToken`: the `k` of a person or family link; the answer then says whether it is live (`link_ok`). */
  event(linkToken?: string): Promise<EventPublic>;
  enter(req: EnterRequest): Promise<GuestSessionInfo>;
  /**
   * A guest who is already in opened a live person or family link: it becomes their link (replacing
   * any other). Rejects with `link_gone` when it is not live.
   */
  attachLink(token: string): Promise<GuestSessionInfo>;
  /** `member`: the photo is of a family member, not the guest. */
  uploadSelfie(jpeg: Blob, opts?: { member?: boolean }): Promise<SelfieTicket>;
  selfieStatus(ticket: string): Promise<SelfieStatus>;
  photos(q: PhotosRequest): Promise<PhotoPage>;
  photoIds(scope: Scope, adjust: number, showHidden?: boolean, ungrouped?: boolean, best?: boolean): Promise<PhotoIds>;
  /** How many family members the guest added, and how many they may. */
  family(): Promise<FamilyInfo>;
  /** Forgets every family member the guest added. */
  clearFamily(): Promise<FamilyInfo>;
  /** Takes a photo out of the guest's own matches (`notMe: false` puts it back). */
  notMe(photoId: number, notMe: boolean): Promise<void>;
  /** Resolves to the event's exclusion revision (`X-Exclusion-Rev`), or null when the server sent none. */
  heartbeat(page: GuestPage, expectSelfie?: boolean, onUploads?: (open: boolean) => void): Promise<number | null | 'selfie_expired'>;
  thumbUrl(id: number): string;
  previewUrl(id: number): string;
  downloadUrl(id: number): string;
  downloadSize?(ids: number[]): Promise<number | null>;
  zipUrl(): string;
  /** One request for many thumbnails. Absent on the mock: tiles then load `thumbUrl` one by one. */
  thumbs?: ThumbBatchFetch;
  /** The cover; `'phone'` asks for the 720 px wide copy. */
  coverUrl(size?: 'phone'): string;
  /** Whether this guest may add photos, and how many are left. */
  uploads(): Promise<GuestUploads>;
  /** One photo. Rejects with ApiError (`aborted` when `signal` fires); `onProgress` gets bytes sent and total. */
  uploadPhoto(file: Blob, name: string, opts?: UploadOptions): Promise<UploadReceipt>;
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

export async function toError(res: Response): Promise<ApiError> {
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

/**
 * True when the request was turned away for load before the gallery did any work: Cloudflare's
 * own 429 (the free link carries about 200 requests at once) or 503, or the gallery's `busy`
 * answer when the free link is nearly full. The gallery's other 429 and 503 carry their own
 * code (`rate_limited`, `queue_full`, ...) and are not this.
 */
export function isOverloaded(e: unknown): boolean {
  return e instanceof ApiError && (e.code === 'http_429' || e.code === 'http_503' || e.code === 'busy');
}

/** True for failures that may clear up on their own: no connection, a busy tunnel, or a proxy/tunnel error page. */
export function isTransient(e: unknown): boolean {
  return e instanceof ApiError && (e.code === 'network' || isOverloaded(e) || (e.status >= 500 && e.code.startsWith('http_')));
}

/**
 * Waits between tries of a request that failed transiently. A Retry-After wins, capped at 10 s;
 * {@link retryWait} then adds up to a quarter (so up to 12.5 s), or spreads our own wait over its lower half.
 */
export const RETRY_DELAYS_MS = [500, 1500, 4000];
const MAX_RETRY_AFTER_MS = 10_000;

/** How long to wait before try `attempt + 1` after `e`. */
export function retryDelay(e: unknown, attempt: number): number {
  const fallback = RETRY_DELAYS_MS[Math.min(attempt, RETRY_DELAYS_MS.length - 1)];
  if (e instanceof ApiError && e.retryAfterSecs != null) return Math.min(e.retryAfterSecs * 1000, MAX_RETRY_AFTER_MS);
  return fallback;
}

/**
 * {@link retryDelay} with jitter, so phones turned away at the same moment do not all come back
 * at the same moment. A server-given wait is never shortened, only stretched by up to a quarter;
 * our own back-off is spread over its lower half.
 */
export function retryWait(e: unknown, attempt: number): number {
  const delay = retryDelay(e, attempt);
  if (e instanceof ApiError && e.retryAfterSecs != null) return delay * (1 + 0.25 * Math.random());
  return delay * (0.5 + 0.5 * Math.random());
}

const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

/** Runs `op`, trying again (up to {@link RETRY_DELAYS_MS}.length more times) while `retryable` says so. */
export async function withRetry<T>(op: () => Promise<T>, retryable: (e: unknown) => boolean = isTransient): Promise<T> {
  for (let attempt = 0; ; attempt++) {
    try {
      return await op();
    } catch (e) {
      if (attempt >= RETRY_DELAYS_MS.length || !retryable(e)) throw e;
      await sleep(retryWait(e, attempt));
    }
  }
}

/**
 * `POST` of a multipart form with upload progress, which `fetch` cannot report. Resolves with the
 * JSON body of a 2xx answer; rejects like {@link call} (`network` when the connection drops,
 * `aborted` when `signal` fires).
 */
export function postFormWithProgress<T>(url: string, form: FormData, opts: UploadOptions = {}): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const { signal, onProgress } = opts;
    if (signal?.aborted) {
      reject(new ApiError(0, 'aborted', ''));
      return;
    }
    const xhr = new XMLHttpRequest();
    xhr.open('POST', url);
    if (opts.requestId) xhr.setRequestHeader('Idempotency-Key', opts.requestId);
    xhr.withCredentials = true;
    xhr.responseType = 'text';
    const onAbort = () => xhr.abort();
    signal?.addEventListener('abort', onAbort, { once: true });
    const done = () => signal?.removeEventListener('abort', onAbort);
    if (onProgress) xhr.upload.onprogress = (e) => onProgress(e.loaded, e.lengthComputable ? e.total : e.loaded);
    xhr.onabort = () => {
      done();
      reject(new ApiError(0, 'aborted', ''));
    };
    xhr.onerror = () => {
      done();
      reject(new ApiError(0, 'network', 'network error'));
    };
    xhr.onload = () => {
      done();
      const headers = new Headers();
      const retryAfter = xhr.getResponseHeader('Retry-After');
      if (retryAfter !== null) headers.set('Retry-After', retryAfter);
      const res = new Response(xhr.status === 204 ? null : xhr.responseText, { status: xhr.status, headers });
      if (xhr.status >= 200 && xhr.status < 300) {
        res.json().then((v) => resolve(v as T), () => reject(new ApiError(xhr.status, `http_${xhr.status}`, '')));
      } else {
        toError(res).then(reject, reject);
      }
    };
    xhr.send(form);
  });
}

function post(body: unknown): RequestInit {
  return { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) };
}

export function httpGuestApi(slug: string, folder = false): GuestApi {
  const base = `/${folder ? 's' : 'e'}/${encodeURIComponent(slug)}/api`;
  // Reads are retried on any transient failure. Writes only when the tunnel refused them
  // (they never reached the gallery), so a dropped connection cannot enter a guest twice.
  const get = <T,>(url: string) => withRetry(() => json<T>(url));
  // The event's derivative revision, from the last `event()`. Image addresses carry it once the
  // owner has rebuilt thumbnails and previews, so copies cached under the old address are not used.
  let rev = 0;
  const imageQuery = () => (rev > 0 ? `?v=${rev}` : '');
  return {
    folder,
    event: async (linkToken) => {
      const ev = folder ? await json<EventPublic>(base + '/open', post({})) : await get<EventPublic>(`${base}/event${linkToken ? `?${new URLSearchParams({ k: linkToken })}` : ''}`);
      rev = ev.derivative_rev ?? 0;
      return ev;
    },
    enter: (req) => withRetry(() => json(`${base}/enter`, post(req)), isOverloaded),
    attachLink: (token) => {
      const body: LinkAttachRequest = { link: token };
      return withRetry(() => json(`${base}/link`, post(body)), isOverloaded);
    },
    uploadSelfie: (jpeg, opts) => {
      const form = new FormData();
      form.append('selfie', jpeg, 'selfie.jpg');
      const url = `${base}/selfie${opts?.member ? '?member=1' : ''}`;
      return withRetry(() => json(url, { method: 'POST', body: form }), isOverloaded);
    },
    // The selfie screen polls every second and backs off on its own.
    selfieStatus: (ticket) => json(`${base}/selfie/${encodeURIComponent(ticket)}`),
    photos: ({ scope, offset, limit, adjust, showHidden, ungrouped, best }) => {
      const q = new URLSearchParams({ scope, offset: `${offset}`, limit: `${limit}`, adjust: `${adjust}` });
      if (best) q.set('best', 'true');
      if (ungrouped) q.set('ungrouped', 'true');
      if (showHidden !== undefined) q.set('show_hidden', `${showHidden}`);
      return get(`${base}/photos?${q}`);
    },
    photoIds: (scope, adjust, showHidden, ungrouped, best) => {
      const q = new URLSearchParams({ scope, adjust: `${adjust}` });
      if (best) q.set('best', 'true');
      if (ungrouped) q.set('ungrouped', 'true');
      if (showHidden !== undefined) q.set('show_hidden', `${showHidden}`);
      return get(`${base}/photo-ids?${q}`);
    },
    family: () => get(`${base}/family`),
    // Both writes say the same thing twice over, so a retry after a dropped connection is safe.
    clearFamily: () => withRetry(() => json(`${base}/family/clear`, { method: 'POST' })),
    notMe: async (photoId, notMe) => {
      await withRetry(() => call(`${base}/not-me`, post({ photo_id: photoId, not_me: notMe })));
    },
    heartbeat: async (page, expectSelfie, onUploads) => {
      const res = await call(`${base}/heartbeat`, post({ page }));
      if (expectSelfie && res.headers.get('X-Has-Selfie') === 'false') return 'selfie_expired';
      const uploads = res.headers.get('X-Uploads-Open');
      if (uploads !== null) onUploads?.(uploads === 'true');
      const header = res.headers.get('X-Exclusion-Rev');
      const n = header === null || header.trim() === '' ? NaN : Number(header);
      return Number.isFinite(n) ? n : null;
    },
    thumbUrl: (id) => `${base}/photos/${id}/thumb${imageQuery()}`,
    previewUrl: (id) => `${base}/photos/${id}/preview${imageQuery()}`,
    downloadUrl: (id) => `${base}/photos/${id}/download`,
    downloadSize: (ids) => json<number | null>(base + '/download-size', post({ ids })),
    zipUrl: () => `${base}/zip`,
    thumbs: httpThumbBatch(base, () => rev),
    coverUrl: (size) => `${base}/cover${size === 'phone' ? '?size=phone' : ''}`,
    uploads: () => get(`${base}/uploads`),
    // Never retried here: the upload queue decides, since a retry sends the whole file again.
    uploadPhoto: (file, name, opts) => {
      const form = new FormData();
      form.append('photo', file, name);
      return postFormWithProgress(`${base}/uploads`, form, opts);
    },
  };
}

export const ALL_PHOTOS_OFF = 'All photos is no longer available. Showing your photos.';
export const DOWNLOADS_OFF = 'Downloads have been turned off for this event.';
export const RETAKE = 'Something interrupted the search. Please take your selfie again.';

export const BUSY = 'Lots of guests are here right now. Please try again in a moment.';
/** A person or family link that was revoked, is unknown, or whose sharing was turned off. */
export const LINK_GONE = 'This link is no longer active. Ask the hosts for a new one.';

/**
 * The wrong-password limit is shared by everyone on the same Wi-Fi or mobile network, so the
 * entry form says so and how long is left, in whole minutes.
 */
export function networkTooManyTries(retryAfterSecs?: number): string {
  if (retryAfterSecs == null) return 'Too many tries from this network — please wait a few minutes.';
  const minutes = Math.max(1, Math.ceil(retryAfterSecs / 60));
  return `Too many tries from this network — please wait ${minutes} ${minutes === 1 ? 'minute' : 'minutes'}.`;
}

/** Guest-facing text for an error from `enter`. */
export function enterErrorMessage(e: unknown): string {
  if (e instanceof ApiError && e.code === 'rate_limited') return networkTooManyTries(e.retryAfterSecs);
  return errorMessage(e);
}

/** Guest-facing text for an error from any GuestApi call. */
export function errorMessage(e: unknown): string {
  if (!(e instanceof ApiError)) return 'Something went wrong. Please try again.';
  if (isOverloaded(e)) return BUSY;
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
      return e.message || 'Please check your details, then try again.';
    case 'all_photos_disabled':
      return ALL_PHOTOS_OFF;
    case 'downloads_disabled':
      return DOWNLOADS_OFF;
    case 'file_missing':
      return "This photo isn't available to download right now.";
    case 'no_selfie':
      return RETAKE;
    case 'folder_gone':
      return 'This folder link is no longer active.';
    case 'event_expired':
      return 'This link has expired.';
    case 'link_gone':
      return LINK_GONE;
    case 'family_off':
      return 'Adding family members is turned off for this album.';
    case 'no_family':
      return 'Add a family member to see these photos.';
    case 'family_full':
      return 'You have added as many family members as this album allows.';
    case 'name_required':
      return 'Please enter your name.';
    case 'phone_required':
      return 'Please enter your phone number.';
    case 'email_required':
      return 'Please enter your email address.';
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

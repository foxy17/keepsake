import type {
  AdminPhotoPage,
  AdminState,
  ApiErrorBody,
  ChangePassword,
  EventAdmin,
  EventCreate,
  EventPatch,
  ExclusionRequest,
  ExclusionResult,
  FamilyPatch,
  FamilySummary,
  GlobalSettings,
  GlobalSettingsPatch,
  GuestAdmin,
  Highlights,
  HighlightPage,
  HighlightSearch,
  ShareFolder,
  ShareFolderChange,
  IndexAction,
  IndexErrorItem,
  IndexStatus,
  LinkCreate,
  LiveStatus,
  LogKind,
  LogPage,
  LogPeoplePage,
  ModelsStatus,
  PeopleList,
  PersonFacePage,
  PersonGroupFilter,
  PersonPatch,
  PersonSummary,
  PhotoAnalysis,
  PhotoFilter,
  PhotoFolder,
  RebuildAction,
  RebuildStatus,
  ShareLink,
  SplitRequest,
  SplitResult,
  TunnelAction,
  TunnelStatus,
  UnhideResult,
  UploadDecision,
  UploadExport,
  UploadPage,
  UploadStatus,
} from '@photofinder/shared';
import { APP_NAME } from '@photofinder/shared';
import { createContext } from 'preact';
import { useContext, useEffect, useRef, useState } from 'preact/hooks';

/** Which log entries to read; the CSV export takes the same. */
export interface LogFilter {
  event_id?: number;
  kind?: LogKind;
  hide_failed?: boolean;
  /** Part of a guest's name, phone or email. */
  q?: string;
}

/** Which page of an event's photos to list (`GET /events/{id}/photos`). */
export interface PhotoQuery {
  offset?: number;
  limit?: number;
  filter?: PhotoFilter;
  /** A subfolder of the photo folder; every depth below it matches. */
  folder?: string;
}

export interface LogQuery extends LogFilter {
  /** Any guest id of a person: the entries of all their visits. */
  person?: number;
  offset?: number;
  limit?: number;
}

/** Which page of an event's guest uploads to list (`GET /events/{id}/uploads`; default `pending`, oldest first). */
export interface UploadQuery {
  status?: UploadStatus;
  offset?: number;
  limit?: number;
}

/** Which of a person's photos to list (`GET /events/{id}/people/{pid}/photos`). */
export interface PersonPhotoQuery {
  /** By the photo's number of main subjects. */
  group?: PersonGroupFilter;
  /** Other people who must also be main subjects of the photo. */
  with?: number[];
  /** Only photos where the person is a main subject. */
  mainOnly?: boolean;
  offset?: number;
  limit?: number;
}

export interface FolderListing {
  path: string;
  parent: string | null;
  folders: string[];
  drives: string[];
}

export interface DriveImport {
  folder: string;
  service: boolean;
  photo_dir: string;
  count: number;
  updated_at: number;
}

export interface DriveStatus {
  oauth_configured: boolean;
  connected: boolean;
  service_configured: boolean;
  service_email: string | null;
  imports: DriveImport[];
  busy: boolean;
  error: string | null;
}

export interface HostingReport {
  gallery_only: boolean;
  photo_dir: string;
  data_dir: string;
  host_photos: string | null;
  host_data: string | null;
  readable: boolean;
  checked: number;
  unavailable: number;
  writable: boolean;
  low_space: boolean | null;
  guest_port: number;
  listening: boolean;
  domain: string | null;
  resolves: boolean | null;
}

/** One method per row of the Admin HTTP table (base `/admin/api`). */
export interface AdminApi {
  drive(): Promise<DriveStatus>;
  driveStart(redirectUri: string): Promise<{ url: string }>;
  driveFinish(code: string, state: string): Promise<void>;
  driveDisconnect(): Promise<void>;
  driveImport(folder: string, service: boolean): Promise<{ folder: string }>;
  diagnostics(id: number): Promise<HostingReport>;
  state(): Promise<AdminState>;
  setup(password: string): Promise<void>;
  login(password: string): Promise<void>;
  logout(): Promise<void>;
  events(): Promise<EventAdmin[]>;
  createEvent(body: EventCreate): Promise<EventAdmin>;
  pickFolder?: () => Promise<string | null>;
  folders?: (path?: string) => Promise<FolderListing>;
  event(id: number): Promise<EventAdmin>;
  patchEvent(id: number, patch: EventPatch): Promise<EventAdmin>;
  deleteEvent(id: number): Promise<void>;
  indexStatus(id: number): Promise<IndexStatus>;
  indexCommand(id: number, action: IndexAction): Promise<IndexStatus>;
  indexErrors(id: number): Promise<IndexErrorItem[]>;
  rebuildStatus(id: number): Promise<RebuildStatus>;
  rebuildCommand(id: number, action: RebuildAction): Promise<RebuildStatus>;
  shareFolders(id: number): Promise<ShareFolder[]>;
  editShareFolder(id: number, change: ShareFolderChange): Promise<ShareFolder[]>;
  highlightPhotos(id: number, query: HighlightSearch): Promise<HighlightPage>;
  highlights(id: number): Promise<Highlights>;
  saveHighlights(id: number, picks: Highlights): Promise<Highlights>;
  eventPhotos(id: number, q?: PhotoQuery): Promise<AdminPhotoPage>;
  eventPhotoThumbUrl(id: number, photoId: number): string;
  photoFolders(id: number): Promise<PhotoFolder[]>;
  setExclusion(id: number, body: ExclusionRequest): Promise<ExclusionResult>;
  tunnel(): Promise<TunnelStatus>;
  tunnelCommand(action: TunnelAction): Promise<TunnelStatus>;
  setOrigin(origin: string): Promise<TunnelStatus>;
  tunnelAck(): Promise<void>;
  live(): Promise<LiveStatus>;
  guests(eventId?: number): Promise<GuestAdmin[]>;
  revokeGuest(guestId: number): Promise<void>;
  log(query: LogQuery): Promise<LogPage>;
  /** Who the matching entries belong to, most recently active first. */
  logPeople(query: LogQuery): Promise<LogPeoplePage>;
  logCsvUrl(filter: LogFilter): string;
  settings(): Promise<GlobalSettings>;
  patchSettings(patch: GlobalSettingsPatch): Promise<GlobalSettings>;
  changePassword(body: ChangePassword): Promise<void>;
  models(): Promise<ModelsStatus>;
  analysisStatus(id: number): Promise<RebuildStatus>;
  analysisCommand(id: number, action: RebuildAction): Promise<RebuildStatus>;
  photoAnalysis(id: number, photoId: number): Promise<PhotoAnalysis>;
  photoPreviewUrl(id: number, photoId: number): string;
  uploads(id: number, q?: UploadQuery): Promise<UploadPage>;
  uploadThumbUrl(id: number, uploadId: number): string;
  decideUploads(id: number, ids: number[], approve: boolean): Promise<UploadDecision>;
  exportUploads(id: number, dest: string): Promise<UploadExport>;
  people(id: number): Promise<PeopleList>;
  regroupPeople(id: number): Promise<PeopleList>;
  patchPerson(id: number, personId: number, patch: PersonPatch): Promise<PersonSummary>;
  personPhotos(id: number, personId: number, q?: PersonPhotoQuery): Promise<AdminPhotoPage>;
  personFaces(id: number, personId: number, q?: { offset?: number; limit?: number }): Promise<PersonFacePage>;
  mergePeople(id: number, into: number, from: number[]): Promise<PersonSummary>;
  splitFaces(id: number, body: SplitRequest): Promise<SplitResult>;
  markDistinct(id: number, a: number, b: number): Promise<void>;
  saveFamily(id: number, body: { id?: number; name: string; person_ids: number[]; selfie_access: boolean }): Promise<FamilySummary>;
  patchFamily(id: number, familyId: number, patch: FamilyPatch): Promise<FamilySummary>;
  faceCropUrl(id: number, faceId: number): string;
  links(id: number): Promise<ShareLink[]>;
  createLink(id: number, body: LinkCreate): Promise<ShareLink>;
  revokeLink(id: number, linkId: number): Promise<ShareLink>;
  setUnhidden(id: number, photoIds: number[], unhidden: boolean): Promise<UnhideResult>;
}

/** A failed request. `code` is the server's machine code (`wrong_password`, …), `network` or `http_<status>`. */
export class ApiError extends Error {
  readonly status: number;
  readonly code: string;
  readonly retryAfterSecs: number | null;

  constructor(status: number, code: string, message: string, retryAfterSecs: number | null = null) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.code = code;
    this.retryAfterSecs = retryAfterSecs;
  }
}

/** Query string from defined values, with a leading `?` (or empty). */
export function query(params: Record<string, number | string | boolean | undefined>): string {
  const q = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) if (v !== undefined && v !== '') q.set(k, String(v));
  const s = q.toString();
  return s ? `?${s}` : '';
}

export function httpAdminApi(base = '/admin/api'): AdminApi {
  async function call<T>(method: string, path: string, body?: unknown): Promise<T> {
    let res: Response;
    try {
      res = await fetch(base + path, {
        method,
        credentials: 'same-origin',
        headers: body === undefined ? undefined : { 'Content-Type': 'application/json' },
        body: body === undefined ? undefined : JSON.stringify(body),
      });
    } catch {
      throw new ApiError(0, 'network', `Can't reach ${APP_NAME}. Check that it's still running.`);
    }
    if (!res.ok) {
      let err: Partial<ApiErrorBody> = {};
      try {
        err = (await res.json()) as ApiErrorBody;
      } catch {
        // not JSON; fall through
      }
      throw new ApiError(
        res.status,
        err.error ?? `http_${res.status}`,
        err.message ?? `Request failed (${res.status})`,
        err.retry_after_secs ?? null,
      );
    }
    if (res.status === 204) return undefined as T;
    const text = await res.text();
    return (text ? JSON.parse(text) : undefined) as T;
  }
  const get = <T>(path: string) => call<T>('GET', path);
  const post = <T>(path: string, body?: unknown) => call<T>('POST', path, body);

  const local = ['localhost', '127.0.0.1', '[::1]'].includes(location.hostname);
  return {
    drive: () => get('/drive'),
    driveStart: (redirect_uri) => post('/drive/start', { redirect_uri }),
    driveFinish: (code, state) => post('/drive/finish', { code, state }),
    driveDisconnect: () => post('/drive/disconnect'),
    driveImport: (folder, service) => post('/drive/import', { folder, service }),
    state: () => get('/state'),
    setup: (password) => post('/setup', { password }),
    login: (password) => post('/login', { password }),
    logout: () => post('/logout'),
    events: () => get('/events'),
    createEvent: (body) => post('/events', body),
    folders: (path) => post<FolderListing>('/folders', { path }),
    pickFolder: /Windows/i.test(navigator.userAgent) && local
      ? () => post<string | null>('/pick-folder')
      : undefined,
    event: (id) => get(`/events/${id}`),
    patchEvent: (id, patch) => call('PATCH', `/events/${id}`, patch),
    deleteEvent: (id) => call('DELETE', `/events/${id}`),
    indexStatus: (id) => get(`/events/${id}/index`),
    indexCommand: (id, action) => post(`/events/${id}/index`, { action }),
    indexErrors: (id) => get(`/events/${id}/index/errors`),
    rebuildStatus: (id) => get(`/events/${id}/rebuild`),
    rebuildCommand: (id, action) => post(`/events/${id}/rebuild`, { action }),
    shareFolders: (id) => call('GET', '/events/' + id + '/share-folders'),
    editShareFolder: (id, change) => post('/events/' + id + '/share-folders', change),
    highlightPhotos: (id, q) => post('/events/' + id + '/highlights/photos', q),
    highlights: (id) => call('GET', '/events/' + id + '/highlights'),
    saveHighlights: (id, picks) => call('POST', '/events/' + id + '/highlights', picks),
    eventPhotos: (id, q = {}) =>
      get(`/events/${id}/photos${query({ offset: q.offset, limit: q.limit, filter: q.filter, folder: q.folder })}`),
    eventPhotoThumbUrl: (id, photoId) => `${base}/events/${id}/photos/${photoId}/thumb`,
    photoFolders: (id) => get(`/events/${id}/photo-folders`),
    setExclusion: (id, body) => post(`/events/${id}/photos/exclusion`, body),
    diagnostics: (id) => post('/events/' + id + '/diagnostics'),
    tunnel: () => get('/tunnel'),
    tunnelCommand: (action) => post('/tunnel', { action }),
    setOrigin: (origin) => post('/tunnel/origin', { origin }),
    tunnelAck: () => post('/tunnel/ack'),
    live: () => get('/live'),
    guests: (eventId) => get(`/guests${query({ event_id: eventId })}`),
    revokeGuest: (guestId) => post(`/guests/${guestId}/revoke`),
    log: (q) => get(`/log${query({ ...q })}`),
    logPeople: (q) => get(`/log/people${query({ ...q })}`),
    logCsvUrl: (f) => `${base}/log.csv${query({ ...f })}`,
    settings: () => get('/settings'),
    patchSettings: (patch) => call('PATCH', '/settings', patch),
    changePassword: (body) => post('/settings/password', body),
    models: () => get('/models'),
    analysisStatus: (id) => get(`/events/${id}/analysis`),
    analysisCommand: (id, action) => post(`/events/${id}/analysis`, { action }),
    photoAnalysis: (id, photoId) => get(`/events/${id}/photos/${photoId}/analysis`),
    photoPreviewUrl: (id, photoId) => `${base}/events/${id}/photos/${photoId}/preview`,
    uploads: (id, q = {}) => get(`/events/${id}/uploads${query({ status: q.status, offset: q.offset, limit: q.limit })}`),
    uploadThumbUrl: (id, uploadId) => `${base}/events/${id}/uploads/${uploadId}/thumb`,
    decideUploads: (id, ids, approve) => post(`/events/${id}/uploads/decide`, { ids, approve }),
    exportUploads: (id, dest) => post(`/events/${id}/uploads/export`, { dest }),
    people: (id) => get(`/events/${id}/people`),
    regroupPeople: (id) => post(`/events/${id}/people/regroup`),
    patchPerson: (id, personId, patch) => call('PATCH', `/events/${id}/people/${personId}`, patch),
    personPhotos: (id, personId, q = {}) =>
      get(
        `/events/${id}/people/${personId}/photos${query({
          group: q.group,
          with: q.with?.join(','),
          main_only: q.mainOnly === undefined ? undefined : String(q.mainOnly),
          offset: q.offset,
          limit: q.limit,
        })}`,
      ),
    personFaces: (id, personId, q = {}) =>
      get(`/events/${id}/people/${personId}/faces${query({ offset: q.offset, limit: q.limit })}`),
    mergePeople: (id, into, from) => post(`/events/${id}/people/merge`, { into, from }),
    splitFaces: (id, body) => post(`/events/${id}/people/split`, body),
    markDistinct: (id, a, b) => post(`/events/${id}/people/distinct`, { a, b }),
    saveFamily: (id, body) => post('/events/' + id + '/families', body),
    patchFamily: (id, familyId, patch) => call('PATCH', `/events/${id}/families/${familyId}`, patch),
    faceCropUrl: (id, faceId) => `${base}/events/${id}/faces/${faceId}/crop`,
    links: (id) => get(`/events/${id}/links`),
    createLink: (id, body) => post(`/events/${id}/links`, body),
    revokeLink: (id, linkId) => post(`/events/${id}/links/${linkId}/revoke`),
    setUnhidden: (id, photoIds, unhidden) => post(`/events/${id}/photos/unhide`, { photo_ids: photoIds, unhidden }),
  };
}

/** Wraps every method so an `unauthorized` error also calls `onUnauthorized` (the session expired). */
export function guardApi(api: AdminApi, state: AdminState | undefined, onUnauthorized: () => void): AdminApi {
  const out = {} as Record<string, unknown>;
  for (const key of Object.keys(api) as (keyof AdminApi)[]) {
    if (!api[key]) continue;
    if (key === 'folders' && !state?.can_browse_folders) continue;
    if (key === 'pickFolder' && !state?.can_pick_folder) continue;
    out[key] = (...args: unknown[]) => {
      const r = (api[key] as (...a: unknown[]) => unknown)(...args);
      if (r instanceof Promise) {
        return r.catch((e: unknown) => {
          if (e instanceof ApiError && e.code === 'unauthorized') onUnauthorized();
          throw e;
        });
      }
      return r;
    };
  }
  return out as unknown as AdminApi;
}

/** Plain-language text for an error, with fixed copy for the codes the owner can act on. */
export function errorText(e: unknown): string {
  if (e instanceof ApiError) {
    switch (e.code) {
      case 'wrong_password':
        return "That password isn't right.";
      case 'rate_limited':
        return e.retryAfterSecs ? `Too many tries. Try again in ${e.retryAfterSecs} s.` : 'Too many tries. Wait a moment and try again.';
      case 'photo_not_shared':
        return 'Some photos are no longer shared. Refresh the list and check your selection.';
      case 'folder_not_found':
        return "That folder doesn't exist on this computer.";
      case 'name_required':
        return 'Give the event a name.';
      case 'models_not_ready':
        return 'Face models are still loading';
      case 'not_found':
        return "That couldn't be found. It may have been deleted.";
      case 'links_off':
        return 'Person links are turned off for this event.';
      case 'family_not_accepted':
        return 'Accept this family before sharing it.';
      case 'unauthorized':
        return 'Please log in again.';
      default:
        return e.message || 'Something went wrong. Try again.';
    }
  }
  return e instanceof Error && e.message ? e.message : 'Something went wrong. Try again.';
}

export const ApiContext = createContext<AdminApi | null>(null);

export function useApi(): AdminApi {
  const api = useContext(ApiContext);
  if (!api) throw new Error('ApiContext missing');
  return api;
}

/** The latest face-model status, polled by the app shell (null until the first answer). */
export const ModelsContext = createContext<ModelsStatus | null>(null);

export interface Polled<T> {
  data: T | undefined;
  error: unknown;
  /** Fetch now (and reschedule). */
  reload: () => void;
  /** Replace the data locally, e.g. with a command's response, and reschedule from it. */
  set: (value: T) => void;
}

/**
 * Loads `load()` now and again after `nextDelay(latest)` ms; `null` stops polling.
 * Restarts when `deps` change; stops on unmount. After an error it retries on the same schedule (at least 2 s apart).
 */
export function usePoll<T>(load: () => Promise<T>, nextDelay: (latest: T | undefined) => number | null, deps: unknown[]): Polled<T> {
  const [data, setData] = useState<T | undefined>(undefined);
  const [error, setError] = useState<unknown>(undefined);
  const loadRef = useRef(load);
  const delayRef = useRef(nextDelay);
  loadRef.current = load;
  delayRef.current = nextDelay;
  const ctl = useRef<{ gen: number; timer?: ReturnType<typeof setTimeout>; last?: T; tick?: () => void; schedule?: (v: T | undefined, failed: boolean) => void }>({
    gen: 0,
  });

  useEffect(() => {
    const c = ctl.current;
    const gen = ++c.gen;
    c.last = undefined;
    setData(undefined);
    setError(undefined);
    const schedule = (v: T | undefined, failed: boolean) => {
      clearTimeout(c.timer);
      if (gen !== c.gen) return;
      const delay = delayRef.current(v);
      if (delay !== null) c.timer = setTimeout(tick, failed ? Math.max(delay, 2000) : delay);
    };
    const tick = async () => {
      clearTimeout(c.timer);
      try {
        const v = await loadRef.current();
        if (gen !== c.gen) return;
        c.last = v;
        setData(v);
        setError(undefined);
        schedule(v, false);
      } catch (e) {
        if (gen !== c.gen) return;
        setError(e);
        schedule(c.last, true);
      }
    };
    c.tick = () => void tick();
    c.schedule = schedule;
    void tick();
    return () => {
      c.gen++;
      clearTimeout(c.timer);
    };
  }, deps);

  return {
    data,
    error,
    reload: () => ctl.current.tick?.(),
    set: (v: T) => {
      ctl.current.last = v;
      setData(v);
      setError(undefined);
      ctl.current.schedule?.(v, false);
    },
  };
}

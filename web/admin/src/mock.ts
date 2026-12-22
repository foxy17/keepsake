import type {
  AdminPhoto,
  EventAdmin,
  ExclusionResult,
  FaceAnalysis,
  FamilySummary,
  GlobalSettings,
  GuestAdmin,
  GuestPage,
  IndexErrorItem,
  IndexStatus,
  LogEntry,
  LogKind,
  LogPerson,
  MergeSuggestion,
  ModelsStatus,
  PersonFace,
  PersonSummary,
  PhotoAnalysis,
  PhotoFolder,
  RebuildStatus,
  ShareLink,
  TunnelStatus,
  UploadAdmin,
} from '@photofinder/shared';
import { APP_NAME, DEFAULT_FEATURES } from '@photofinder/shared';
import { type AdminApi, ApiError, type DriveStatus, type LogFilter, type LogQuery, query } from './api';

/** Total size of the three extra model files (the Settings screen shows it before a download). */
export const EXTRA_MODELS_BYTES = 5_030_888 + 7_272_678 + 16_049_834;

/**
 * An in-memory AdminApi for tests and `npm run dev:mock`. Deterministic: models are ready, the
 * tunnel is stopped, and indexing (or a thumbnail rebuild, or the photo analysis) advances one
 * step per status call while running. Event 1 has guest uploads switched on with four waiting,
 * photos not analysed yet, and bursts of three among its first photos (see `burstOf`). Event 1
 * also has ten people (two of the couple, one hidden), two merge suggestions, three families
 * (suggested, accepted, dismissed) and one person link; a regroup runs for two `people` calls.
 * Any method can be replaced through `overrides` (and spied on with `vi.spyOn`).
 */
export function mockAdminApi(overrides: Partial<AdminApi> = {}): AdminApi {
  const folders = new Map<number, import('@photofinder/shared').ShareFolder[]>();
  let folderId = 0;
  const highlights = new Map<number, { enabled: boolean; ids: number[] }>();
  const now = () => Math.floor(Date.now() / 1000);
  const t0 = now();
  const clone = <T>(v: T): T => structuredClone(v);

  let authenticated = true;
  let needsSetup = false;
  let adminPassword = 'admin-password';

  const photoTotals = new Map<number, number>([
    [1, 300],
    [2, 0],
  ]);
  const events: EventAdmin[] = [
    {
      id: 1,
      slug: 'asha-rohan',
      name: 'Asha & Rohan',
      photo_dir: 'C:\\Users\\owner\\Pictures\\Engagement',
      status: 'open',
      cover_photo_id: 3,
      match_threshold: 0.4,
      allow_all_photos: true,
      download_mode: 'originals',
      entry_fields: { phone: 'hidden', email: 'hidden' },
      theme: 'ledger',
      created_at: t0 - 86_400 * 3,
      photo_count: 300,
      face_count: 512,
      guest_count: 4,
      excluded_count: 0,
      features: { ...DEFAULT_FEATURES, uploads_enabled: true },
      pending_uploads: 4,
      unanalysed_count: 300,
    },
    {
      id: 2,
      slug: 'sangeet-night',
      name: 'Sangeet Night',
      photo_dir: 'C:\\Users\\owner\\Pictures\\Sangeet',
      status: 'open',
      cover_photo_id: null,
      match_threshold: 0.4,
      allow_all_photos: true,
      download_mode: 'originals',
      entry_fields: { phone: 'hidden', email: 'hidden' },
      theme: 'ledger',
      created_at: t0 - 3600,
      photo_count: 0,
      face_count: 0,
      guest_count: 0,
      excluded_count: 0,
      features: { ...DEFAULT_FEATURES },
      pending_uploads: 0,
      unanalysed_count: 0,
    },
  ];
  let nextEventId = 3;

  const blankStatus = (): IndexStatus => ({
    state: 'idle',
    total: 0,
    done: 0,
    faces: 0,
    errors: 0,
    photos_per_sec: 0,
    eta_secs: null,
    message: null,
  });
  const index = new Map<number, IndexStatus>([
    [1, { ...blankStatus(), state: 'done', total: 300, done: 300, faces: 512, errors: 2 }],
    [2, blankStatus()],
  ]);
  const indexErrors = new Map<number, IndexErrorItem[]>([
    [
      1,
      [
        { rel_path: 'DSC_0412.jpg', message: 'not a valid JPEG file', ts: t0 - 7200 },
        { rel_path: 'reception/IMG_9921.png', message: 'the file is cut short (truncated)', ts: t0 - 7100 },
      ],
    ],
  ]);

  const blankRebuild = (): RebuildStatus => ({ state: 'idle', total: 0, done: 0, skipped: 0, message: null });
  const rebuilds = new Map<number, RebuildStatus>();
  const analyses = new Map<number, RebuildStatus>();
  const indexBusy = (id: number) => {
    const st = index.get(id)?.state;
    return st === 'scanning' || st === 'running';
  };

  /** Advance a running rebuild by one step; it counts `done` up to `total`, then ends `done`. */
  function stepRebuild(id: number) {
    const st = rebuilds.get(id) ?? blankRebuild();
    if (st.state === 'running') {
      st.done = Math.min(st.total, st.done + 30);
      if (st.done >= st.total) st.state = 'done';
    }
    rebuilds.set(id, st);
    return st;
  }

  /** Advance a running analysis by one step; when it ends `done`, the event has nothing left to analyse. */
  function stepAnalysis(id: number) {
    const st = analyses.get(id) ?? blankRebuild();
    if (st.state === 'running') {
      st.done = Math.min(st.total, st.done + 30);
      const e = eventById(id);
      e.unanalysed_count = st.total - st.done;
      if (st.done >= st.total) st.state = 'done';
    }
    analyses.set(id, st);
    return st;
  }

  let tunnel: TunnelStatus = { state: 'stopped', url: null, url_changed: false, error: null };
  let permanentUrl: string | undefined;
  function tunnelStatus() {
    const current = permanentUrl || tunnel.url;
    return { ...tunnel, permanent_url: permanentUrl, public_port: 8471, url_changed: !!current && !!lastSharedUrl && current !== lastSharedUrl };
  }
  let tunnelTicks = 0;
  let lastSharedUrl: string | null = 'https://old-meadow-cards.trycloudflare.com';
  const TUNNEL_URL = 'https://quiet-river-lamp.trycloudflare.com';

  const guests: GuestAdmin[] = [
    guest(1, 'Smoke Tester', 'smoke@example.com', 'Windows · Chrome', 'IN', 30, 3, 14, 2),
    guest(2, 'Priya', '+91 98765 43210', 'iPhone · Safari', 'IN', 600, 2, 31, 6),
    guest(3, 'Kabir', null, 'Android · Chrome', 'AE', 2400, 1, 8, 0),
    guest(4, 'Meera Aunty', null, 'iPhone · Safari', 'GB', 86_000, 1, 3, 1),
  ];
  guests[3].revoked = true;
  function guest(
    id: number,
    name: string,
    phone: string | null,
    device: string,
    country: string,
    ago: number,
    searches: number,
    views: number,
    downloads: number,
  ): GuestAdmin {
    return {
      id,
      event_id: 1,
      name,
      phone,
      email: null,
      first_seen: t0 - ago - 1800,
      last_seen: t0 - ago,
      ip: `203.0.113.${10 + id}`,
      country,
      device,
      revoked: false,
      searches,
      views,
      downloads,
    };
  }

  const log: LogEntry[] = [];
  {
    let id = 1;
    const add = (g: GuestAdmin | null, kind: LogKind, detail: LogEntry['detail'], ago: number, name?: string) =>
      log.push({
        id: id++,
        ts: t0 - ago,
        event_id: 1,
        event_name: 'Asha & Rohan',
        guest_id: g?.id ?? null,
        guest_name: g?.name ?? name ?? null,
        phone: g?.phone ?? null,
        email: g?.email ?? null,
        kind,
        detail,
        ip: g?.ip ?? '203.0.113.99',
        country: g?.country ?? null,
        device: g?.device ?? 'Android · Chrome',
      });
    add(null, 'enter_failed', { name: 'Smoke Tester' }, 900, 'Smoke Tester');
    add(guests[0], 'enter', {}, 880);
    add(guests[0], 'search', { matches: 24 }, 860);
    // Views and downloads name the photo (the delivered file for downloads), as the server logs them.
    add(guests[0], 'view', { photo_id: 12, name: 'IMG_1011.jpg' }, 840);
    add(guests[0], 'download', { photo_id: 12, mode: 'originals', name: 'IMG_1011.jpg' }, 820);
    add(guests[0], 'zip', { count: 3, mode: 'originals' }, 800);
    add(guests[1], 'enter', {}, 3000);
    add(guests[1], 'search', { matches: 41 }, 2950);
    for (let i = 0; i < 6; i++) add(guests[1], 'view', { photo_id: 40 + i, name: `IMG_${1039 + i}.jpg` }, 2900 - i * 30);
    add(guests[1], 'download', { photo_id: 41, mode: 'previews', name: 'IMG_1040.jpg' }, 2700);
    add(guests[2], 'enter', {}, 5000);
    add(guests[2], 'search', { matches: 9 }, 4990);
    // An entry from before photo names were logged.
    add(guests[2], 'view', { photo_id: 7 }, 4980);
    log.sort((a, b) => b.ts - a.ts);
  }

  const matchingLog = (q: LogQuery) =>
    log.filter(
      (e) =>
        (q.event_id === undefined || e.event_id === q.event_id) &&
        (q.person === undefined || e.guest_id === q.person) &&
        (q.kind === undefined || e.kind === q.kind) &&
        (!q.hide_failed || e.kind !== 'enter_failed') &&
        [e.guest_name, e.phone, e.email].join(' ').toLowerCase().includes((q.q ?? '').toLowerCase()),
    );
  const pageOf = <T>(all: T[], { offset = 0, limit = 100 }: LogQuery) => ({
    items: clone(all.slice(offset, offset + limit)),
    next_offset: offset + limit < all.length ? offset + limit : null,
  });

  let settings: GlobalSettings = {
    port: 8470,
    data_dir: `C:\\Users\\owner\\${APP_NAME}\\data`,
    detector_model: 'scrfd_10g',
    index_threads: 4,
    use_directml: true,
    expose_admin: false,
    extra_models: false,
  };

  // Guest uploads of event 1, oldest first: four waiting, one approved, one rejected.
  const uploads: UploadAdmin[] = [
    upload(1, guests[1], 'IMG_2041.jpg', 'pending', 5400),
    upload(2, guests[1], 'IMG_2042.jpg', 'pending', 5300),
    upload(3, guests[2], 'PXL_20261205_183012.jpg', 'approved', 5000),
    upload(4, guests[2], 'PXL_20261205_183544.jpg', 'pending', 4800),
    upload(5, guests[0], 'screenshot.png', 'rejected', 4000),
    upload(6, guests[0], 'family-photo.jpg', 'pending', 3600),
  ];
  function upload(id: number, g: GuestAdmin, file_name: string, status: UploadAdmin['status'], ago: number): UploadAdmin {
    const portrait = id % 2 === 0;
    return {
      id,
      guest_id: g.id,
      guest_name: g.name,
      file_name,
      bytes: 1_800_000 + id * 310_000,
      width: portrait ? 3024 : 4032,
      height: portrait ? 4032 : 3024,
      status,
      created_at: t0 - ago,
    };
  }
  const pendingCount = (eventId: number) =>
    eventId === 1 ? uploads.filter((u) => u.status === 'pending').length : 0;

  const eventById = (id: number) => {
    const e = events.find((x) => x.id === id);
    if (!e) throw new ApiError(404, 'not_found', 'not found');
    return e;
  };

  /** Advance a running index by one step (each poll ≈ one second of work). */
  function stepIndex(id: number) {
    const st = index.get(id) ?? blankStatus();
    if (st.state === 'scanning') {
      st.state = 'running';
      st.total = photoTotals.get(id) || 240;
    } else if (st.state === 'running') {
      st.done = Math.min(st.total, st.done + 9);
      st.faces = Math.round(st.done * 1.7);
      st.photos_per_sec = 9;
      st.eta_secs = Math.ceil((st.total - st.done) / 9);
      if (st.done >= st.total) {
        st.state = 'done';
        st.eta_secs = null;
        st.photos_per_sec = 0;
        const e = eventById(id);
        e.photo_count = st.total;
        e.face_count = st.faces;
        photoTotals.set(id, st.total);
      }
    }
    index.set(id, st);
    return st;
  }

  /** Photo ids the owner marked "Not shared", per event. */
  const excluded = new Map<number, Set<number>>();
  const allHidden = new Map<number, Set<number>>();
  const excludedOf = (eventId: number, map = excluded) => {
    let set = map.get(eventId);
    if (!set) map.set(eventId, (set = new Set()));
    return set;
  };

  /**
   * The burst of photo i (id i + 1) of event 1, as `{ first, size }`, or null. Photos 0 to 59 come in
   * bursts of three every ten photos (i % 10 < 3); the third frame of each is hidden.
   */
  const burstOf = (eventId: number, i: number) =>
    eventId === 1 && i < 60 && i % 10 < 3 ? { first: i - (i % 10), size: 3 } : null;

  // Photo i of an event has id i + 1. The first 20 of event 1 sit in a `family/` subfolder.
  const photo = (eventId: number, i: number): AdminPhoto => {
    const burst = burstOf(eventId, i);
    const p: AdminPhoto = {
      id: i + 1,
      rel_path: `${eventId === 1 && i < 20 ? 'family/' : ''}IMG_${String(1000 + i)}.jpg`,
      face_count: ((i * 7) % 5) + (eventId === 1 ? 1 : 0),
      excluded: excludedOf(eventId).has(i + 1),
    };
    if (excludedOf(eventId, allHidden).has(p.id)) p.all_hidden = true;
    if (burst) p.burst_id = burst.first + 1;
    if (burst && i % 10 === 2) p.hidden = true;
    if (p.hidden && unhiddenOf(eventId).has(p.id)) p.unhidden = true;
    return p;
  };
  const photoMatches = (p: AdminPhoto, filter: string) => {
    switch (filter) {
      case 'all':
        return true;
      case 'shared':
        return !p.excluded;
      case 'excluded':
        return p.excluded;
      case 'all_hidden':
        return p.all_hidden === true;
      case 'in_burst':
        return p.burst_id !== undefined;
      case 'hidden':
        return p.hidden === true;
      default:
        return false;
    }
  };
  /** Photo ids the owner showed to guests again although they are hidden shots, per event. */
  const unhidden = new Map<number, Set<number>>();
  const unhiddenOf = (eventId: number) => {
    let set = unhidden.get(eventId);
    if (!set) unhidden.set(eventId, (set = new Set()));
    return set;
  };

  /** A score in 0..1 for photo i, stable across calls. */
  const scoreOf = (i: number) => 0.45 + ((i * 37) % 50) / 100;
  const allPhotos = (eventId: number): AdminPhoto[] =>
    Array.from({ length: photoTotals.get(eventId) ?? 0 }, (_, i) => photo(eventId, i));
  const inFolder = (p: AdminPhoto, folder: string) => p.rel_path.startsWith(`${folder}/`);

  /** Apply an exclusion change to `ids`; mirrors the server's result (cover cleared when it is excluded). */
  function applyExclusion(eventId: number, ids: number[], exclude: boolean, allOnly = false): ExclusionResult {
    const e = eventById(eventId);
    const set = excludedOf(eventId, allOnly ? allHidden : excluded);
    let changed = 0;
    for (const id of ids) {
      if (set.has(id) === exclude) continue;
      if (exclude) set.add(id);
      else set.delete(id);
      changed++;
    }
    const coverCleared = exclude && e.cover_photo_id !== null && set.has(e.cover_photo_id);
    if (coverCleared) e.cover_photo_id = null;
    e.excluded_count = excludedOf(eventId).size;
    return { changed, excluded_count: e.excluded_count, cover_cleared: coverCleared };
  }

  // ---- people (event 1)

  /** A person of the mock: the summary's fields plus where their faces are. */
  interface MockPerson {
    id: number;
    name: string | null;
    hidden: boolean;
    is_couple: boolean;
    pinned: boolean;
    /** The person's faces by face id: the photo, and whether the face is a main subject there. */
    faces: Map<number, { photo: number; main: boolean }>;
  }
  const PEOPLE_SEED: [string | null, boolean, boolean][] = [
    // name, is_couple, hidden
    ['Asha', true, false],
    ['Rohan', true, false],
    ['Priya', false, false],
    ['Kabir', false, false],
    [null, false, false],
    [null, false, false],
    ['Meera Aunty', false, false],
    [null, false, false],
    [null, false, false],
    ['Photographer', false, true],
  ];
  const people = new Map<number, MockPerson[]>([[1, []], [2, []]]);
  PEOPLE_SEED.forEach(([name, couple, hidden], k) => {
    const id = k + 1;
    // The couple are main subjects in four photos of ten, everyone else in one; one more slice
    // of photos has them in the background.
    // A face's id is its photo id times 100 plus the person it was first grouped into.
    const share = couple ? 4 : 1;
    const faces = new Map<number, { photo: number; main: boolean }>();
    for (let photoId = 1; photoId <= 300; photoId++) {
      const slot = (photoId * 31 + id * 17) % 10;
      if (slot <= share) faces.set(photoId * 100 + id, { photo: photoId, main: slot < share });
    }
    people.get(1)!.push({ id, name, hidden, is_couple: couple, pinned: name !== null || couple || hidden, faces });
  });
  let nextPersonId = PEOPLE_SEED.length + 1;
  const suggestions = new Map<number, MergeSuggestion[]>([
    [
      1,
      [
        { a: 5, b: 6, score: 0.41 },
        { a: 8, b: 9, score: 0.38 },
      ],
    ],
  ]);
  const families = new Map<number, FamilySummary[]>([
    [
      1,
      [
        { id: 1, name: null, status: 'suggested', person_ids: [3, 4, 5] },
        { id: 2, name: 'The Kapoors', status: 'accepted', person_ids: [7, 8] },
        { id: 3, name: null, status: 'dismissed', person_ids: [6, 9] },
      ],
    ],
  ]);
  const links = new Map<number, ShareLink[]>();
  let nextLinkId = 1;
  const ungrouped = new Map<number, number>([[1, 37]]);
  const regroupTicks = new Map<number, number>();

  const peopleOf = (eventId: number) => {
    eventById(eventId);
    let list = people.get(eventId);
    if (!list) people.set(eventId, (list = []));
    return list;
  };
  const personById = (eventId: number, personId: number) => {
    const p = peopleOf(eventId).find((x) => x.id === personId);
    if (!p) throw new ApiError(404, 'not_found', 'not found');
    return p;
  };
  const facesOf = (p: MockPerson): PersonFace[] =>
    [...p.faces].map(([face_id, f]) => ({ face_id, photo_id: f.photo })).sort((a, b) => a.photo_id - b.photo_id || a.face_id - b.face_id);
  /** Photo ids where the person is a main subject (`main`) or has any face. */
  const photosOf = (p: MockPerson, main: boolean) =>
    new Set([...p.faces.values()].filter((f) => f.main || !main).map((f) => f.photo));
  const summary = (p: MockPerson): PersonSummary => {
    const faces = facesOf(p);
    return {
      id: p.id,
      name: p.name,
      photo_count: photosOf(p, true).size,
      face_count: faces.length,
      hidden: p.hidden,
      is_couple: p.is_couple,
      pinned: p.pinned,
      cover_face_id: faces.length > 0 ? faces[0].face_id : null,
    };
  };
  /** People who are main subjects of the photo. */
  const mainCount = (eventId: number, photoId: number) =>
    peopleOf(eventId).filter((p) => [...p.faces.values()].some((f) => f.main && f.photo === photoId)).length;
  const linkLabel = (eventId: number, l: ShareLink) => {
    if (l.kind === 'person') return peopleOf(eventId).find((p) => p.id === l.target_id)?.name ?? 'Photos picked for you';
    return families.get(eventId)?.find((f) => f.id === l.target_id)?.name ?? 'Family photos';
  };
  const linksOf = (eventId: number) => {
    let list = links.get(eventId);
    if (!list) links.set(eventId, (list = []));
    for (const l of list) l.label = linkLabel(eventId, l);
    return list;
  };
  const peopleList = (eventId: number) => {
    const ticks = regroupTicks.get(eventId) ?? 0;
    if (ticks > 0) regroupTicks.set(eventId, ticks - 1);
    return {
      people: peopleOf(eventId).map(summary),
      suggestions: clone(suggestions.get(eventId) ?? []),
      families: clone(families.get(eventId) ?? []),
      regrouping: ticks > 0,
      ungrouped_faces: ungrouped.get(eventId) ?? 0,
    };
  };
  const newToken = () => `mock${String(nextLinkId).padStart(4, '0')}${'x'.repeat(28)}`;
  /** A link made at load: Priya's, visited by two guests. */
  {
    const l: ShareLink = {
      id: nextLinkId,
      kind: 'person',
      target_id: 3,
      label: '',
      path: `/e/asha-rohan/?k=${newToken()}`,
      created_at: t0 - 7200,
      revoked: false,
      visits: 2,
    };
    nextLinkId++;
    links.set(1, [l]);
  }

  const drive: DriveStatus = {
    oauth_configured: false, connected: false, service_configured: true, service_email: 'album@example.org', imports: [], busy: false, error: null,
  };
  const base: AdminApi = {
    async drive() { return clone(drive); },
    async driveStart() { throw new Error('Google sign-in requires a running server.'); },
    async driveFinish() { drive.connected = true; },
    async driveDisconnect() { drive.connected = false; },
    async driveImport(input, service) {
      const folder = input.match(/folders\/([\w-]+)/)?.[1] ?? input;
      const photo_dir = '/data/.sources/google/' + folder + '/photos';
      drive.imports = drive.imports.filter(item => item.photo_dir !== photo_dir);
      drive.imports.push({ folder, photo_dir, service, count: 24, updated_at: Math.floor(Date.now() / 1000) });
      return { folder };
    },
    async state() {
      return { can_browse_folders: true, can_pick_folder: true, needs_setup: needsSetup, authenticated, version: '0.1.0-mock' };
    },
    async setup(password) {
      if (password.length < 8) throw new ApiError(422, 'invalid', 'Use at least 8 characters.');
      adminPassword = password;
      needsSetup = false;
      authenticated = true;
    },
    async login(password) {
      if (password !== adminPassword && password !== 'admin') throw new ApiError(401, 'wrong_password', 'wrong password');
      authenticated = true;
    },
    async logout() {
      authenticated = false;
    },
    async events() {
      return clone(events);
    },
    pickFolder: async () => 'C:\\Users\\owner\\Pictures',
    folders: async (path = 'C:\\Users\\owner') => ({
      path,
      parent: path === 'C:\\' ? null : path.slice(0, Math.max(3, path.lastIndexOf('\\'))),
      folders: path === 'C:\\Users\\owner' ? ['C:\\Users\\owner\\Pictures'] : [],
      drives: ['C:\\'],
    }),
    async createEvent(body) {
      if (!body.name.trim()) throw new ApiError(422, 'name_required', 'name required');
      if (!body.photo_dir.trim() || /missing|nowhere/i.test(body.photo_dir)) {
        throw new ApiError(422, 'folder_not_found', 'folder not found');
      }
      const stem =
        body.name
          .toLowerCase()
          .replace(/[^a-z0-9\s-]/g, '')
          .trim()
          .replace(/\s+/g, '-') || 'event';
      let slug = stem;
      for (let n = 2; events.some((e) => e.slug === slug); n++) slug = `${stem}-${n}`;
      const ev: EventAdmin = {
        features: { ...DEFAULT_FEATURES },
        pending_uploads: 0,
        unanalysed_count: 0,
        passwordless: !body.password,
        id: nextEventId++,
        slug,
        name: body.name.trim(),
        photo_dir: body.photo_dir.trim(),
        status: 'open',
        cover_photo_id: null,
        match_threshold: 0.4,
        allow_all_photos: true,
        download_mode: 'originals',
        entry_fields: { phone: 'hidden', email: 'hidden' },
        theme: 'ledger',
        created_at: now(),
        photo_count: 0,
        face_count: 0,
        guest_count: 0,
        excluded_count: 0,
      };
      events.push(ev);
      index.set(ev.id, blankStatus());
      photoTotals.set(ev.id, 0);
      return clone(ev);
    },
    async event(id) {
      return clone(eventById(id));
    },
    async patchEvent(id, patch) {
      const e = eventById(id);
      const { password, clear_password, features, ...rest } = patch;
      if (clear_password || password) e.passwordless = !!clear_password;
      if (features) e.features = { ...e.features, ...features };
      if (rest.match_threshold !== undefined) rest.match_threshold = Math.min(0.6, Math.max(0.25, rest.match_threshold));
      if (rest.cover_photo_id != null && (excludedOf(id).has(rest.cover_photo_id) || excludedOf(id, allHidden).has(rest.cover_photo_id))) {
        throw new ApiError(422, 'invalid', 'That photo is not shared with guests. Share it again to use it as the cover.');
      }
      Object.assign(e, rest);
      return clone(e);
    },
    async deleteEvent(id) {
      eventById(id);
      events.splice(
        events.findIndex((e) => e.id === id),
        1,
      );
    },
    async indexStatus(id) {
      eventById(id);
      return clone(stepIndex(id));
    },
    async indexCommand(id, action) {
      eventById(id);
      const st = index.get(id) ?? blankStatus();
      if (action === 'pause') {
        if (st.state === 'running' || st.state === 'scanning') {
          st.state = 'paused';
          st.eta_secs = null;
          st.photos_per_sec = 0;
        }
      } else if (st.state !== 'running' && st.state !== 'scanning' && analyses.get(id)?.state === 'running') {
        throw new ApiError(409, 'analysis_running', 'Photos are being analysed. Wait for that to finish, or stop it.');
      } else if (st.state !== 'running' && st.state !== 'scanning' && rebuilds.get(id)?.state === 'running') {
        throw new ApiError(409, 'rebuild_running', 'Thumbnails are being rebuilt. Wait for that to finish, or cancel it.');
      } else if (st.state === 'paused') {
        st.state = 'running';
      } else if (st.state !== 'running' && st.state !== 'scanning') {
        Object.assign(st, blankStatus(), { state: 'scanning', errors: st.errors });
      }
      index.set(id, st);
      return clone(st);
    },
    async indexErrors(id) {
      return clone(indexErrors.get(id) ?? []);
    },
    async rebuildStatus(id) {
      eventById(id);
      return clone(stepRebuild(id));
    },
    async rebuildCommand(id, action) {
      const e = eventById(id);
      const st = rebuilds.get(id) ?? blankRebuild();
      if (action === 'cancel') {
        if (st.state === 'running') st.state = st.done >= st.total ? 'done' : 'cancelled';
      } else if (st.state !== 'running') {
        if (indexBusy(id)) {
          throw new ApiError(409, 'indexing_running', 'Wait for indexing to finish, or pause it, before rebuilding thumbnails.');
        }
        if (analyses.get(id)?.state === 'running') {
        throw new ApiError(409, 'analysis_running', 'Photos are being analysed. Wait for that to finish, or stop it.');
        }
        Object.assign(st, blankRebuild(), { state: 'running', total: e.photo_count });
      }
      rebuilds.set(id, st);
      return clone(st);
    },
    async shareFolders(id) { return folders.get(id) ?? []; },
    async editShareFolder(id, change) {
      let rows = folders.get(id) ?? [];
      if (change.action === 'create') {
        rows = [{ id: ++folderId, name: change.name, ids: change.ids, path: '/s/demo-' + folderId + '/' }, ...rows];
      } else if (change.action === 'revoke') {
        rows = rows.filter((row) => row.id !== change.id);
      } else {
        rows = rows.map((row) => {
          if (row.id !== change.id) return row;
          if (change.action === 'rename') return { ...row, name: change.name };
          return { ...row, ids: change.action === 'add' ? [...new Set([...row.ids, ...change.ids])] : row.ids.filter((n) => !change.ids.includes(n)) };
        });
      }
      folders.set(id, rows);
      return rows;
    },
    async highlightPhotos(id, q) {
      const term = q.search.trim().toLowerCase();
      const people = term && eventById(id).features.people_enabled
        ? peopleOf(id).filter((p) => !p.hidden && p.name?.toLowerCase().includes(term))
        : [];
      const matches = new Set(people.flatMap((p) => [...photosOf(p, false)]));
      const selected = q.selected && new Set(q.selected);
      const results = allPhotos(id)
        .filter((p) => !p.excluded && !p.all_hidden && (!selected || selected.has(p.id)))
        .filter((p) => p.rel_path.toLowerCase().includes(term) || matches.has(p.id))
        .map((p) => ({ id: p.id, rel_path: p.rel_path, taken_at: t0 - 86400 * 4 + (p.id - 1) * 7, taken_exif: false }))
        .filter((p) => (q.file_from === null || p.taken_at >= q.file_from) && (q.file_until === null || p.taken_at < q.file_until));
      return { items: results.slice(q.offset, q.offset + q.limit), total: results.length };
    },
    async highlights(id) {
      return highlights.get(id) ?? { enabled: false, ids: [] };
    },
    async saveHighlights(id, picks) {
      eventById(id).highlights = picks.enabled && picks.ids.length > 0;
      highlights.set(id, picks);
      return picks;
    },
    async eventPhotos(id, { offset = 0, limit = 60, filter = 'all', folder } = {}) {
      const all = allPhotos(id).filter((p) => (!folder || inFolder(p, folder)) && photoMatches(p, filter));
      const total = all.length;
      return { items: all.slice(offset, offset + limit), total, next_offset: offset + limit < total ? offset + limit : null };
    },
    async photoFolders(id) {
      const byPath = new Map<string, PhotoFolder>();
      for (const p of allPhotos(id)) {
        const parts = p.rel_path.split('/').slice(0, -1);
        for (let d = 1; d <= parts.length; d++) {
          const path = parts.slice(0, d).join('/');
          const f = byPath.get(path) ?? { path, photo_count: 0, excluded_count: 0 };
          f.photo_count++;
          if (p.excluded) f.excluded_count++;
          byPath.set(path, f);
        }
      }
      return [...byPath.values()].sort((a, b) => (a.path < b.path ? -1 : a.path > b.path ? 1 : 0));
    },
    async setExclusion(id, body) {
      eventById(id);
      const byIds = body.photo_ids.length > 0;
      const byFolder = body.folder !== null && body.folder !== undefined;
      if (byIds === byFolder || body.photo_ids.length > 1000 || (byFolder && !body.folder)) {
        throw new ApiError(422, 'invalid', 'Choose some photos or one folder.');
      }
      const photos = allPhotos(id);
      const ids = byIds
        ? body.photo_ids.filter((pid) => photos.some((p) => p.id === pid))
        : photos.filter((p) => inFolder(p, body.folder!)).map((p) => p.id);
      return applyExclusion(id, ids, body.excluded, body.all_only);
    },
    eventPhotoThumbUrl(id, photoId) {
      const hue = (photoId * 47 + id * 90) % 360;
      const svg =
        `<svg xmlns="http://www.w3.org/2000/svg" width="160" height="120" viewBox="0 0 160 120">` +
        `<rect width="160" height="120" fill="hsl(${hue} 45% 72%)"/>` +
        `<circle cx="80" cy="52" r="20" fill="hsl(${hue} 35% 52%)"/>` +
        `<rect x="48" y="78" width="64" height="30" rx="14" fill="hsl(${hue} 35% 52%)"/>` +
        `<text x="8" y="18" font-family="sans-serif" font-size="13" fill="#fff">${photoId}</text></svg>`;
      return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
    },
    async diagnostics(id) {
      return {
        gallery_only: false, photo_dir: eventById(id).photo_dir, data_dir: '/data',
        host_photos: null, host_data: null, readable: true, checked: 0, unavailable: 0,
        writable: true, low_space: false, guest_port: 8471, listening: true, domain: null, resolves: null,
      };
    },
    async tunnel() {
      if (tunnel.state === 'downloading' || tunnel.state === 'starting') {
        tunnelTicks++;
        if (tunnelTicks === 2) tunnel = { ...tunnel, state: 'starting' };
        if (tunnelTicks >= 3) {
          tunnel = { state: 'running', url: TUNNEL_URL, url_changed: lastSharedUrl !== null && lastSharedUrl !== TUNNEL_URL, error: null };
        }
      }
      return tunnelStatus();
    },
    async tunnelCommand(action) {
      if (action === 'stop') tunnel = { state: 'stopped', url: null, url_changed: false, error: null };
      else if (tunnel.state === 'stopped' || tunnel.state === 'error') {
        tunnelTicks = 0;
        tunnel = { state: 'downloading', url: null, url_changed: false, error: null };
      }
      return tunnelStatus();
    },
    async setOrigin(origin) {
      permanentUrl = origin ? new URL(origin).origin : undefined;
      return tunnelStatus();
    },
    async tunnelAck() {
      lastSharedUrl = permanentUrl || tunnel.url;
      tunnel = { ...tunnel, url_changed: false };
    },
    async live() {
      const n = now();
      const pages: GuestPage[] = ['mine', 'viewer', 'all'];
      const active = guests.filter((g) => !g.revoked).slice(0, 3);
      return {
        guests: active.map((g, i) => ({
          guest_id: g.id,
          event_id: g.event_id,
          event_name: events.find((e) => e.id === g.event_id)?.name ?? '',
          name: g.name,
          device: g.device,
          country: g.country,
          page: pages[i % pages.length],
          last_seen: n - ((i * 11 + (n % 7)) % 40),
        })),
        bandwidth_bps: 600_000 + ((n * 7919) % 1_900_000),
        selfie_queue: n % 4 === 0 ? 2 : 0,
        tunnel_load: { in_flight: 20 + ((n * 37) % 41), peak: 80 + (n % 40), soft_limit: 150, cap: 200 },
      };
    },
    async guests(eventId) {
      return clone(guests.filter((g) => eventId === undefined || g.event_id === eventId));
    },
    async revokeGuest(guestId) {
      const g = guests.find((x) => x.id === guestId);
      if (!g) throw new ApiError(404, 'not_found', 'not found');
      g.revoked = true;
    },
    async log(q) {
      return pageOf(matchingLog(q), q);
    },
    async logPeople(q) {
      const people = new Map<string, LogPerson>();
      // Newest first, so a person's first entry is their latest.
      for (const e of matchingLog(q)) {
        const key = `${e.event_id}:${e.guest_id}`;
        const known = people.get(key);
        if (known) known.entries += 1;
        else {
          const { event_id, event_name, guest_id, phone, email, ts } = e;
          people.set(key, { event_id, event_name, guest_id, name: guest_id === null ? null : e.guest_name, phone, email, last_ts: ts, entries: 1 });
        }
      }
      return pageOf([...people.values()], q);
    },
    logCsvUrl(f: LogFilter) {
      return `/admin/api/log.csv${query({ ...f })}`;
    },
    async settings() {
      return clone(settings);
    },
    async patchSettings(patch) {
      if (patch.port !== undefined && (patch.port < 1024 || patch.port > 65534)) {
        throw new ApiError(422, 'invalid', 'The port must be between 1024 and 65534.');
      }
      if (patch.index_threads !== undefined && (patch.index_threads < 1 || patch.index_threads > 64)) {
        throw new ApiError(422, 'invalid', 'Threads must be between 1 and 64.');
      }
      settings = { ...settings, ...patch };
      return clone(settings);
    },
    async changePassword(body) {
      if (body.current !== adminPassword && body.current !== 'admin') throw new ApiError(401, 'wrong_password', 'wrong password');
      if (body.new.length < 8) throw new ApiError(422, 'invalid', 'Use at least 8 characters.');
      adminPassword = body.new;
    },
    async models() {
      return {
        state: 'ready',
        files: [],
        provider: 'DirectML',
        error: null,
        extras: {
          enabled: settings.extra_models,
          state: settings.extra_models ? 'ready' : 'missing',
          files: [],
          total_bytes: EXTRA_MODELS_BYTES,
          error: null,
        },
      };
    },
    async analysisStatus(id) {
      eventById(id);
      return clone(stepAnalysis(id));
    },
    async analysisCommand(id, action) {
      const e = eventById(id);
      const st = analyses.get(id) ?? blankRebuild();
      if (action === 'cancel') {
        if (st.state === 'running') st.state = st.done >= st.total ? 'done' : 'cancelled';
      } else if (st.state !== 'running') {
        if (indexBusy(id)) {
          throw new ApiError(409, 'indexing_running', 'Wait for indexing to finish, or pause it, before analysing photos.');
        }
        if (rebuilds.get(id)?.state === 'running') {
          throw new ApiError(409, 'rebuild_running', 'Thumbnails are being rebuilt. Wait for that to finish, or cancel it.');
        }
        Object.assign(st, blankRebuild(), { state: 'running', total: e.unanalysed_count ?? 0 });
      }
      analyses.set(id, st);
      return clone(st);
    },
    async photoAnalysis(id, photoId) {
      eventById(id);
      const i = photoId - 1;
      const p = allPhotos(id)[i];
      if (!p) throw new ApiError(404, 'not_found', 'not found');
      const analysed = (eventById(id).unanalysed_count ?? 0) === 0;
      const faces: FaceAnalysis[] = Array.from({ length: p.face_count }, (_, f) => {
        const size = f === 0 ? 1 : f === 1 ? 0.62 : 0.18;
        const closed = analysed && f === 0 && i % 10 === 2;
        return {
          face_id: photoId * 10 + f,
          x: 0.08 + f * 0.27,
          y: 0.2 + (f % 2) * 0.1,
          w: 0.2 * Math.sqrt(size),
          h: 0.27 * Math.sqrt(size),
          det_score: 0.9 - f * 0.05,
          analysed,
          rel_size: size,
          main_subject: size >= eventById(id).features.bg_face_ratio,
          blur: analysed ? 40 + ((i * 13 + f * 29) % 120) : 0,
          roll: 0.02 * f,
          yaw: 0.05 + 0.1 * f,
          pitch: 0.5,
          eyes: !analysed || !settings.extra_models ? 'unknown' : closed ? 'closed' : 'open',
          eye_ratio: analysed && settings.extra_models ? (closed ? 0.08 : 0.28) : null,
          quality: analysed && settings.extra_models ? 0.6 + f * 0.05 : null,
          smile: analysed && settings.extra_models ? 0.4 + ((i + f) % 5) / 10 : null,
          score: analysed ? scoreOf(i + f) : null,
        };
      });
      const burst = burstOf(id, i);
      const frames = burst
        ? Array.from({ length: burst.size }, (_, k) => {
            const j = burst.first + k;
            return { photo_id: j + 1, score: analysed ? scoreOf(j) : null, best: k === 0, hidden: j % 10 === 2 };
          })
        : [];
      const result: PhotoAnalysis = {
        photo_id: photoId,
        rel_path: p.rel_path,
        analysed,
        graded: analysed && settings.extra_models,
        taken_at: analysed ? t0 - 86_400 * 4 + i * 7 : null,
        taken_exif: analysed,
        dhash: analysed ? ((photoId * 2654435761) >>> 0).toString(16).padStart(8, '0').repeat(2) : null,
        score: analysed ? scoreOf(i) : null,
        hidden: p.hidden === true,
        faces,
        burst: frames,
      };
      return result;
    },
    photoPreviewUrl(id, photoId) {
      const hue = (photoId * 47 + id * 90) % 360;
      const svg =
        `<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="800" viewBox="0 0 1200 800">` +
        `<rect width="1200" height="800" fill="hsl(${hue} 45% 72%)"/>` +
        `<circle cx="300" cy="300" r="110" fill="hsl(${hue} 35% 52%)"/>` +
        `<circle cx="720" cy="340" r="80" fill="hsl(${hue} 35% 52%)"/>` +
        `<text x="24" y="48" font-family="sans-serif" font-size="36" fill="#fff">${photoId}</text></svg>`;
      return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
    },
    async uploads(id, { status = 'pending', offset = 0, limit = 60 } = {}) {
      eventById(id);
      const all = id === 1 ? uploads.filter((u) => u.status === status) : [];
      const total = all.length;
      return {
        items: clone(all.slice(offset, offset + limit)),
        total,
        next_offset: offset + limit < total ? offset + limit : null,
        pending_count: pendingCount(id),
      };
    },
    uploadThumbUrl(id, uploadId) {
      const hue = (uploadId * 71 + id * 30) % 360;
      const svg =
        `<svg xmlns="http://www.w3.org/2000/svg" width="160" height="120" viewBox="0 0 160 120">` +
        `<rect width="160" height="120" fill="hsl(${hue} 50% 70%)"/>` +
        `<circle cx="80" cy="56" r="24" fill="hsl(${hue} 40% 48%)"/>` +
        `<text x="8" y="18" font-family="sans-serif" font-size="13" fill="#fff">U${uploadId}</text></svg>`;
      return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
    },
    async decideUploads(id, ids, approve) {
      const e = eventById(id);
      let changed = 0;
      for (const u of uploads) {
        if (id !== 1 || !ids.includes(u.id) || u.status !== 'pending') continue;
        u.status = approve ? 'approved' : 'rejected';
        changed++;
      }
      e.pending_uploads = pendingCount(id);
      return { changed, pending_count: e.pending_uploads };
    },
    async exportUploads(id, dest) {
      eventById(id);
      if (!dest.trim() || /missing|nowhere/i.test(dest)) throw new ApiError(422, 'folder_not_found', 'folder not found');
      const copied = id === 1 ? uploads.filter((u) => u.status === 'approved').length : 0;
      return { copied, skipped: 0, dest: dest.trim() };
    },
    async people(id) {
      return peopleList(id);
    },
    async regroupPeople(id) {
      eventById(id);
      regroupTicks.set(id, 3);
      return peopleList(id);
    },
    async patchPerson(id, personId, patch) {
      const p = personById(id, personId);
      if (patch.name !== undefined) p.name = patch.name?.trim() ? patch.name.trim().slice(0, 80) : null;
      if (patch.hidden !== undefined) p.hidden = patch.hidden;
      if (patch.is_couple !== undefined) p.is_couple = patch.is_couple;
      p.pinned = true;
      return summary(p);
    },
    async personPhotos(id, personId, { group = 'any', with: others = [], mainOnly = true, offset = 0, limit = 60 } = {}) {
      const p = personById(id, personId);
      const withMain = others.map((o) => photosOf(personById(id, o), true));
      const ids = [...photosOf(p, mainOnly)]
        .sort((a, b) => a - b)
        .filter((photoId) => {
          const n = mainCount(id, photoId);
          if (group === 'alone' && n !== 1) return false;
          if (group === 'with_others' && (n < 2 || n > 4)) return false;
          if (group === 'group' && n < 5) return false;
          return withMain.every((set) => set.has(photoId));
        });
      const all = allPhotos(id).filter((ph) => ids.includes(ph.id));
      return { items: all.slice(offset, offset + limit), total: all.length, next_offset: offset + limit < all.length ? offset + limit : null };
    },
    async personFaces(id, personId, { offset = 0, limit = 60 } = {}) {
      const faces = facesOf(personById(id, personId));
      return { items: faces.slice(offset, offset + limit), total: faces.length, next_offset: offset + limit < faces.length ? offset + limit : null };
    },
    async mergePeople(id, into, from) {
      if (from.length === 0 || from.includes(into)) throw new ApiError(422, 'invalid', 'Choose other people to merge.');
      const target = personById(id, into);
      const others = from.map((f) => personById(id, f));
      for (const o of others) for (const [fid, f] of o.faces) target.faces.set(fid, f);
      target.pinned = true;
      const gone = new Set(from);
      people.set(id, peopleOf(id).filter((p) => !gone.has(p.id)));
      suggestions.set(id, (suggestions.get(id) ?? []).filter((x) => !gone.has(x.a) && !gone.has(x.b)));
      for (const f of families.get(id) ?? []) {
        f.person_ids = [...new Set(f.person_ids.map((pid) => (gone.has(pid) ? into : pid)))].sort((a, b) => a - b);
      }
      for (const l of linksOf(id)) if (l.kind === 'person' && gone.has(l.target_id)) l.target_id = into;
      return summary(target);
    },
    async splitFaces(id, body) {
      if (body.to === 'person' && body.person_id == null) throw new ApiError(422, 'invalid', 'Choose who these faces are.');
      const list = peopleOf(id);
      const owners = body.face_ids.map((fid) => {
        const owner = list.find((p) => p.faces.has(fid));
        if (!owner) throw new ApiError(422, 'invalid', 'That face is not in any person.');
        if (body.to === 'person' && owner.id === body.person_id) throw new ApiError(422, 'invalid', 'Those faces are already that person.');
        return owner;
      });
      const moved = new Map<number, { photo: number; main: boolean }>();
      body.face_ids.forEach((fid, k) => {
        moved.set(fid, owners[k].faces.get(fid)!);
        owners[k].faces.delete(fid);
        owners[k].pinned = true;
      });
      let target: MockPerson | null = null;
      if (body.to === 'new') {
        target = { id: nextPersonId++, name: null, hidden: false, is_couple: false, pinned: true, faces: new Map() };
        list.push(target);
      } else if (body.to === 'person') {
        target = personById(id, body.person_id!);
        target.pinned = true;
      } else {
        ungrouped.set(id, (ungrouped.get(id) ?? 0) + moved.size);
      }
      if (target) for (const [fid, f] of moved) target.faces.set(fid, f);
      return { person_id: target?.id ?? null };
    },
    async markDistinct(id, a, b) {
      personById(id, a);
      personById(id, b);
      const [lo, hi] = a < b ? [a, b] : [b, a];
      suggestions.set(id, (suggestions.get(id) ?? []).filter((x) => x.a !== lo || x.b !== hi));
    },
    async saveFamily(id, body) {
      const list = families.get(id) ?? [];
      const family: FamilySummary = { ...body, id: body.id ?? Math.max(0, ...list.map(f => f.id)) + 1, status: 'accepted' };
      families.set(id, [...list.filter(f => f.id !== family.id), family]);
      return clone(family);
    },
    async patchFamily(id, familyId, patch) {
      eventById(id);
      const f = (families.get(id) ?? []).find((x) => x.id === familyId);
      if (!f) throw new ApiError(404, 'not_found', 'not found');
      if (patch.status !== undefined) f.status = patch.status;
      if (patch.name !== undefined) f.name = patch.name?.trim() ? patch.name.trim().slice(0, 80) : null;
      if (f.status === 'accepted') for (const pid of f.person_ids) personById(id, pid).pinned = true;
      return clone(f);
    },
    faceCropUrl(id, faceId) {
      // Faces first grouped into one person share a colour; the photo id shifts it a little.
      const hue = ((faceId % 100) * 67 + id * 30 + (Math.floor(faceId / 100) % 7) * 4) % 360;
      const svg =
        `<svg xmlns="http://www.w3.org/2000/svg" width="160" height="160" viewBox="0 0 160 160">` +
        `<rect width="160" height="160" fill="hsl(${hue} 40% 82%)"/>` +
        `<ellipse cx="80" cy="74" rx="40" ry="50" fill="hsl(${hue} 35% 58%)"/>` +
        `<rect x="34" y="126" width="92" height="40" rx="20" fill="hsl(${hue} 35% 48%)"/></svg>`;
      return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
    },
    async links(id) {
      eventById(id);
      return clone(linksOf(id));
    },
    async createLink(id, body) {
      const e = eventById(id);
      if (!e.features.person_links) throw new ApiError(409, 'links_off', 'Person links are turned off for this event.');
      if (body.kind === 'person') personById(id, body.target_id).pinned = true;
      else {
        const f = (families.get(id) ?? []).find((x) => x.id === body.target_id);
        if (!f) throw new ApiError(404, 'not_found', 'not found');
        if (f.status !== 'accepted') throw new ApiError(409, 'family_not_accepted', 'Accept this family before sharing it.');
      }
      const l: ShareLink = {
        id: nextLinkId,
        kind: body.kind,
        target_id: body.target_id,
        label: '',
        path: `/e/${e.slug}/?k=${newToken()}`,
        created_at: now(),
        revoked: false,
        visits: 0,
      };
      nextLinkId++;
      linksOf(id).push(l);
      l.label = linkLabel(id, l);
      return clone(l);
    },
    async revokeLink(id, linkId) {
      const l = linksOf(id).find((x) => x.id === linkId);
      if (!l) throw new ApiError(404, 'not_found', 'not found');
      l.revoked = true;
      return clone(l);
    },
    async setUnhidden(id, photoIds, value) {
      const set = unhiddenOf(id);
      const photos = allPhotos(id);
      let changed = 0;
      for (const pid of photoIds) {
        if (!photos.some((p) => p.id === pid && p.hidden) || set.has(pid) === value) continue;
        if (value) set.add(pid);
        else set.delete(pid);
        changed++;
      }
      return { changed };
    },
  };
  return { ...base, ...overrides };
}

/** A `models()` that walks through a first-run download (for `dev:mock`): downloading, loading, ready. */
export function simulatedModels(): () => Promise<ModelsStatus> {
  let calls = 0;
  const sizes = [16_923_827, 260_665_334];
  const names = ['scrfd_10g_bnkps.onnx', 'glintr100.onnx'];
  return async () => {
    calls++;
    if (calls > 12) return { state: 'ready', files: [], provider: 'DirectML', error: null };
    if (calls > 9) return { state: 'loading', files: [], provider: null, error: null };
    const frac = calls / 9;
    const total = sizes[0] + sizes[1];
    let left = Math.round(total * frac);
    const files = sizes.map((size, i) => {
      const done = Math.min(size, left);
      left -= done;
      return { name: names[i], done, total: size };
    });
    return { state: 'downloading', files, provider: null, error: null };
  };
}

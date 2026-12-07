import type { EventFeatures } from './generated/EventFeatures';

// An event's settings before the owner changes any. Must match `EventFeatures::default()` in
// pf_core::api (a Rust contract test checks every line, so keep the `name: value` spelling).
export const DEFAULT_FEATURES: EventFeatures = {
  expires_at: null,
  downloads_until: null,
  people_enabled: true,
  people_strictness: "normal",
  bg_face_ratio: 0.33,
  guest_family: true,
  person_links: true,
  cleanup: "collapse",
  cleanup_strictness: "normal",
  uploads_enabled: false,
  upload_max_count: 50,
  upload_max_mb: 40,
  uploads_until: null,
};

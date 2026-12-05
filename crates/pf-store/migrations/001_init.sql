CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
-- keys: admin_password_hash, cookie_key, port, detector_model, index_threads, use_directml, expose_admin, last_shared_url
CREATE TABLE events (
  id INTEGER PRIMARY KEY, slug TEXT NOT NULL UNIQUE, name TEXT NOT NULL, photo_dir TEXT NOT NULL,
  password_hash TEXT NOT NULL, password_version INTEGER NOT NULL DEFAULT 1, cover_photo_id INTEGER,
  status TEXT NOT NULL DEFAULT 'open', match_threshold REAL NOT NULL DEFAULT 0.40,
  allow_all_photos INTEGER NOT NULL DEFAULT 1, download_mode TEXT NOT NULL DEFAULT 'originals',
  require_contact INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL);
CREATE TABLE photos (
  id INTEGER PRIMARY KEY, event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  rel_path TEXT NOT NULL, file_size INTEGER NOT NULL, mtime_ms INTEGER NOT NULL,
  width INTEGER NOT NULL, height INTEGER NOT NULL, face_count INTEGER NOT NULL, indexed_at INTEGER NOT NULL,
  UNIQUE(event_id, rel_path));
CREATE TABLE faces (
  id INTEGER PRIMARY KEY, photo_id INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
  event_id INTEGER NOT NULL, x REAL NOT NULL, y REAL NOT NULL, w REAL NOT NULL, h REAL NOT NULL,
  det_score REAL NOT NULL, embedding BLOB NOT NULL);          -- 512 little-endian f32 = 2048 bytes
CREATE INDEX faces_event ON faces(event_id);
CREATE TABLE index_errors (
  id INTEGER PRIMARY KEY, event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  rel_path TEXT NOT NULL, file_size INTEGER NOT NULL, mtime_ms INTEGER NOT NULL, message TEXT NOT NULL,
  ts INTEGER NOT NULL, UNIQUE(event_id, rel_path));
CREATE TABLE guests (
  id INTEGER PRIMARY KEY, event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  name TEXT NOT NULL, contact TEXT, token_hash BLOB NOT NULL UNIQUE, password_version INTEGER NOT NULL,
  ip TEXT, country TEXT, user_agent TEXT, created_at INTEGER NOT NULL, last_seen INTEGER NOT NULL, revoked_at INTEGER);
CREATE TABLE access_log (
  id INTEGER PRIMARY KEY, ts INTEGER NOT NULL, event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  guest_id INTEGER, kind TEXT NOT NULL, detail TEXT NOT NULL DEFAULT '{}', ip TEXT, country TEXT, user_agent TEXT);
CREATE INDEX access_log_event_ts ON access_log(event_id, ts DESC);
CREATE TABLE admin_sessions (token_hash BLOB PRIMARY KEY, created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL);

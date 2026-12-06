-- Guest image URLs embed event slug + photo id and are cached as immutable for a year, so
-- event, photo and guest ids must never be handed out twice. Rebuild those three tables with
-- AUTOINCREMENT (same columns, same order). Runs with foreign_keys OFF (see `migrate`), so
-- dropping the old tables does not cascade into faces, guests or the access log.
CREATE TABLE events_new (
  id INTEGER PRIMARY KEY AUTOINCREMENT, slug TEXT NOT NULL UNIQUE, name TEXT NOT NULL, photo_dir TEXT NOT NULL,
  password_hash TEXT NOT NULL, password_version INTEGER NOT NULL DEFAULT 1, cover_photo_id INTEGER,
  status TEXT NOT NULL DEFAULT 'open', match_threshold REAL NOT NULL DEFAULT 0.30,
  allow_all_photos INTEGER NOT NULL DEFAULT 1, download_mode TEXT NOT NULL DEFAULT 'originals',
  require_contact INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL);
INSERT INTO events_new SELECT * FROM events;
DROP TABLE events;
ALTER TABLE events_new RENAME TO events;

CREATE TABLE photos_new (
  id INTEGER PRIMARY KEY AUTOINCREMENT, event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  rel_path TEXT NOT NULL, file_size INTEGER NOT NULL, mtime_ms INTEGER NOT NULL,
  width INTEGER NOT NULL, height INTEGER NOT NULL, face_count INTEGER NOT NULL, indexed_at INTEGER NOT NULL,
  UNIQUE(event_id, rel_path));
INSERT INTO photos_new SELECT * FROM photos;
DROP TABLE photos;
ALTER TABLE photos_new RENAME TO photos;

CREATE TABLE guests_new (
  id INTEGER PRIMARY KEY AUTOINCREMENT, event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  name TEXT NOT NULL, contact TEXT, token_hash BLOB NOT NULL UNIQUE, password_version INTEGER NOT NULL,
  ip TEXT, country TEXT, user_agent TEXT, created_at INTEGER NOT NULL, last_seen INTEGER NOT NULL, revoked_at INTEGER);
INSERT INTO guests_new SELECT * FROM guests;
DROP TABLE guests;
ALTER TABLE guests_new RENAME TO guests;

-- Photos the owner chose not to share. Keyed on the path, not the photo id: re-indexing a
-- changed file gives it a new id, and a file that is removed and put back loses its row in
-- `photos`; the path survives both. `exclusion_rev` is bumped whenever an event's set of
-- excluded photos changes, so an open guest page knows to drop withdrawn photos.
CREATE TABLE photo_exclusions (
  event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  rel_path TEXT NOT NULL, excluded_at INTEGER NOT NULL,
  PRIMARY KEY (event_id, rel_path)) WITHOUT ROWID;
ALTER TABLE events ADD COLUMN exclusion_rev INTEGER NOT NULL DEFAULT 0;

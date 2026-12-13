-- Preserve the owner's choice across re-indexing, like photo_exclusions.
CREATE TABLE photo_all_hidden (
  event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  rel_path TEXT NOT NULL,
  PRIMARY KEY (event_id, rel_path)) WITHOUT ROWID;

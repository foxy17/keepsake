ALTER TABLE events ADD COLUMN highlights_enabled INTEGER NOT NULL DEFAULT 0;
ALTER TABLE photos ADD COLUMN highlighted INTEGER NOT NULL DEFAULT 0;
CREATE INDEX event_highlights ON photos(event_id, rel_path) WHERE highlighted = 1;

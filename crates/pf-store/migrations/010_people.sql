-- People, families, person and family links, "Not me" and the owner's un-hidden photos.
CREATE TABLE persons (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  name TEXT, hidden INTEGER NOT NULL DEFAULT 0, is_couple INTEGER NOT NULL DEFAULT 0,
  pinned INTEGER NOT NULL DEFAULT 0,          -- the owner corrected, named or shared it: survives regrouping
  created_at INTEGER NOT NULL);
ALTER TABLE faces ADD COLUMN person_id INTEGER;   -- cleared by the store when its person is deleted
CREATE INDEX faces_person ON faces(person_id);
-- A correction: "the face in the photo at rel_path that looks like embedding is / is not person_id".
-- Keyed on the path and the embedding, so it survives new photo and face ids.
CREATE TABLE person_pins (
  id INTEGER PRIMARY KEY,
  event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  person_id INTEGER NOT NULL REFERENCES persons(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK (kind IN ('is', 'is_not')),
  rel_path TEXT NOT NULL, embedding BLOB NOT NULL);
CREATE INDEX person_pins_event ON person_pins(event_id);
CREATE TABLE person_distinct (               -- "not the same person" (a dismissed suggestion), a < b
  a INTEGER NOT NULL REFERENCES persons(id) ON DELETE CASCADE,
  b INTEGER NOT NULL REFERENCES persons(id) ON DELETE CASCADE, PRIMARY KEY (a, b)) WITHOUT ROWID;
CREATE TABLE merge_suggestions (             -- replaced by every regroup, a < b
  event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  a INTEGER NOT NULL REFERENCES persons(id) ON DELETE CASCADE,
  b INTEGER NOT NULL REFERENCES persons(id) ON DELETE CASCADE,
  score REAL NOT NULL, PRIMARY KEY (a, b)) WITHOUT ROWID;
CREATE TABLE families (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  name TEXT, status TEXT NOT NULL CHECK (status IN ('suggested', 'accepted', 'dismissed')),
  created_at INTEGER NOT NULL);
CREATE TABLE family_members (
  family_id INTEGER NOT NULL REFERENCES families(id) ON DELETE CASCADE,
  person_id INTEGER NOT NULL REFERENCES persons(id) ON DELETE CASCADE,
  PRIMARY KEY (family_id, person_id)) WITHOUT ROWID;
CREATE TABLE share_links (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  token TEXT NOT NULL UNIQUE,
  person_id INTEGER REFERENCES persons(id) ON DELETE CASCADE,
  family_id INTEGER REFERENCES families(id) ON DELETE CASCADE,
  created_at INTEGER NOT NULL, revoked_at INTEGER,
  CHECK ((person_id IS NULL) <> (family_id IS NULL)));
ALTER TABLE guests ADD COLUMN link_id INTEGER;
CREATE TABLE guest_not_me (
  guest_id INTEGER NOT NULL REFERENCES guests(id) ON DELETE CASCADE,
  photo_id INTEGER NOT NULL, PRIMARY KEY (guest_id, photo_id)) WITHOUT ROWID;
-- A hidden photo the owner chose to show. Keyed on the path so it survives re-analysis and re-indexing.
CREATE TABLE photo_unhide (
  event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  rel_path TEXT NOT NULL, PRIMARY KEY (event_id, rel_path)) WITHOUT ROWID;
-- Goes up with every correction; a regroup that started on an older value throws its result away.
ALTER TABLE events ADD COLUMN people_rev INTEGER NOT NULL DEFAULT 0;

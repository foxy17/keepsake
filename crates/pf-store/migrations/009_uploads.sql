CREATE TABLE uploads (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  guest_id INTEGER NOT NULL, guest_name TEXT NOT NULL,
  file_name TEXT NOT NULL,            -- sanitised name the guest's file had
  ext TEXT NOT NULL CHECK (ext IN ('jpg', 'png')),
  file_size INTEGER NOT NULL, width INTEGER NOT NULL, height INTEGER NOT NULL,
  status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'approved', 'rejected')),
  rel_path TEXT,                      -- set on approval: UPLOAD_PREFIX || ...
  created_at INTEGER NOT NULL, decided_at INTEGER);
CREATE INDEX uploads_event_status ON uploads(event_id, status, id);
CREATE INDEX uploads_guest ON uploads(guest_id, status);

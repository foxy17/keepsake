CREATE TABLE share_folders (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    token TEXT NOT NULL UNIQUE
);
CREATE INDEX share_folders_event ON share_folders(event_id);
CREATE TABLE share_folder_photos (
    folder_id INTEGER NOT NULL REFERENCES share_folders(id) ON DELETE CASCADE,
    photo_id INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    PRIMARY KEY(folder_id, photo_id)
) WITHOUT ROWID;
CREATE INDEX share_folder_photo ON share_folder_photos(photo_id);

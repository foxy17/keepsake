-- Every new column is NULL / 0 for rows indexed before this change.
ALTER TABLE photos ADD COLUMN taken_at INTEGER;
ALTER TABLE photos ADD COLUMN taken_exif INTEGER NOT NULL DEFAULT 0;
ALTER TABLE photos ADD COLUMN dhash INTEGER;                       -- the u64 stored as i64, bit for bit
ALTER TABLE photos ADD COLUMN analysis_ver INTEGER NOT NULL DEFAULT 0;
ALTER TABLE photos ADD COLUMN graded INTEGER NOT NULL DEFAULT 0;
ALTER TABLE photos ADD COLUMN burst_id INTEGER;                    -- smallest photo id of the burst
ALTER TABLE photos ADD COLUMN burst_best INTEGER NOT NULL DEFAULT 0;
ALTER TABLE photos ADD COLUMN photo_score REAL;
ALTER TABLE photos ADD COLUMN auto_hidden INTEGER NOT NULL DEFAULT 0;
CREATE INDEX photos_burst ON photos(event_id, burst_id);
ALTER TABLE faces ADD COLUMN lm BLOB;                              -- 10 little-endian f32
ALTER TABLE faces ADD COLUMN emb_norm REAL;
ALTER TABLE faces ADD COLUMN rel_size REAL;
ALTER TABLE faces ADD COLUMN blur REAL;
ALTER TABLE faces ADD COLUMN roll REAL;
ALTER TABLE faces ADD COLUMN yaw REAL;
ALTER TABLE faces ADD COLUMN pitch REAL;
ALTER TABLE faces ADD COLUMN eye_ratio REAL;
ALTER TABLE faces ADD COLUMN quality REAL;
ALTER TABLE faces ADD COLUMN smile REAL;

-- HEIC photos are indexed with a full-size JPEG copy in the data folder; `converted` tells the
-- guest routes to serve that copy instead of the source file. Index errors recorded before
-- HEIC support (e.g. a HEIC named `.jpg`) are cleared so every such file is retried once.
ALTER TABLE photos ADD COLUMN converted INTEGER NOT NULL DEFAULT 0;
DELETE FROM index_errors;

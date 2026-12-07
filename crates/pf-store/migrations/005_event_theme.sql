ALTER TABLE events ADD COLUMN theme TEXT NOT NULL DEFAULT 'ledger'
    CHECK (theme IN ('ledger', 'nocturne', 'limon', 'blush'));

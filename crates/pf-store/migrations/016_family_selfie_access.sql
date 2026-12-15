ALTER TABLE families ADD COLUMN selfie_access INTEGER NOT NULL DEFAULT 0 CHECK (selfie_access IN (0, 1));
CREATE INDEX family_members_person ON family_members(person_id, family_id);

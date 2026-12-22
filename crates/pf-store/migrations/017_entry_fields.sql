-- What the entry form asks besides the name: 'hidden', 'optional' or 'required' for each field.
ALTER TABLE events ADD COLUMN entry_phone TEXT NOT NULL DEFAULT 'hidden';
ALTER TABLE events ADD COLUMN entry_email TEXT NOT NULL DEFAULT 'hidden';
-- Events made before this had one "phone or email" box, always shown.
UPDATE events SET entry_phone = CASE WHEN require_contact THEN 'required' ELSE 'optional' END,
                  entry_email = 'optional';
ALTER TABLE events DROP COLUMN require_contact;

ALTER TABLE guests RENAME COLUMN contact TO phone;
ALTER TABLE guests ADD COLUMN email TEXT;
UPDATE guests SET email = phone, phone = NULL WHERE phone LIKE '%@%';

-- Folder links did not ask for a name. End those sessions, so the next visit does; the guest
-- rows and their log entries stay.
UPDATE guests SET token_hash = randomblob(32)
WHERE name LIKE 'Folder: %' AND id IN (
    SELECT guest_id FROM access_log
    WHERE kind = 'enter' AND json_extract(detail, '$.folder_id') IS NOT NULL);

ALTER TABLE uploads ADD COLUMN request_id TEXT;
ALTER TABLE uploads ADD COLUMN content_hash BLOB;
CREATE UNIQUE INDEX upload_request ON uploads(event_id, guest_id, request_id)
    WHERE request_id IS NOT NULL;

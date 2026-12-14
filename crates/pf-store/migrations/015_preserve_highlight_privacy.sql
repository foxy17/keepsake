-- Older albums used All photos to hide both collections. Keep the picks for opt-in.
UPDATE events SET highlights_enabled = 0, exclusion_rev = exclusion_rev + 1
WHERE allow_all_photos = 0 AND highlights_enabled = 1;

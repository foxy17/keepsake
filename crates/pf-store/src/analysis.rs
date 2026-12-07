//! Analysis signals of photos and faces: bursts, scores and hidden flags (filled by later tasks).
//!
//! `insert_photo` already writes a photo's and its faces' signals; this module will hold the
//! queries that read them back and store the cleanup results.

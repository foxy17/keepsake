//! `GET /thumbs?ids=1,2,3`: many thumbnails in one response, so a page of tiles costs one
//! request through a tunnel with a request cap.
//!
//! The batch applies the access rule of the single thumbnail route ([`super::accessible_photos`])
//! to every id. A refused id (unknown, another event's, not shared, outside the guest's allowed
//! set) and one whose file is missing get the same empty record, so the batch tells a guest
//! nothing the single route would not.
//!
//! Body: `"KST1" | count: u16 BE | count × ( photo id: u64 BE | len: u32 BE (0 = not
//! available) | len bytes of JPEG )`, one record per distinct requested id, in request order.
//! No access-log row is written: thumbnails are not views.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;

use axum::body::Body;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::{HeaderValue, header};
use axum::response::Response;
use pf_core::config::{THUMB_BATCH_CONTENT_TYPE, THUMB_BATCH_MAGIC, THUMB_BATCH_MAX};
use pf_core::types::{EventId, PhotoId};
use serde::Deserialize;

use super::{IMMUTABLE, accessible_photos, invalid};
use crate::auth::GuestSession;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// A thumbnail file larger than this is left out of a batch (thumbnails are a few tens of KB).
const THUMB_FILE_MAX: u64 = 1 << 20;

/// Most comma-separated tokens `ids` may hold, repeats included, so a long run of one id is
/// refused like too many distinct ids.
const IDS_TOKENS_MAX: usize = 4 * THUMB_BATCH_MAX;

/// Cache policy of a batch with at least one empty record: an absent thumbnail may appear later
/// (indexing finishes, a selfie widens the allowed set), so the answer must not be reused.
const INCOMPLETE: &str = "private, no-store";

/// `?ids=1,2,3`. Other parameters (`v`, the derivative revision) are ignored.
#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct BatchQuery {
    ids: String,
}

pub(super) async fn batch(
    State(state): State<AppState>,
    session: GuestSession,
    query: Result<Query<BatchQuery>, QueryRejection>,
) -> ApiResult<Response> {
    let Query(q) = query.map_err(|_| bad_query())?;
    let ids = parse_ids(&q.ids).ok_or_else(bad_query)?;
    // Only these ids get bytes; every other id stays an empty record.
    let open: HashMap<PhotoId, EventId> = accessible_photos(&state, &session, &ids)
        .await?
        .into_iter()
        .map(|p| (p.id, p.event_id))
        .collect();
    let cache_dir = state.cache_dir();
    // Each file is read straight into the body, so the batch is held in memory once.
    let (body, complete) = tokio::task::spawn_blocking(move || {
        encode(&ids, |id, out| match open.get(&id) {
            Some(&event) => append_thumb(&pf_indexer::cache_paths(&cache_dir, event, id).0, out),
            None => 0,
        })
    })
    .await
    .map_err(ApiError::internal)?;
    let len = body.len();
    let mut resp = Response::new(Body::from(body));
    let headers = resp.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(THUMB_BATCH_CONTENT_TYPE),
    );
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(if complete { IMMUTABLE } else { INCOMPLETE }),
    );
    Ok(resp)
}

fn bad_query() -> ApiError {
    invalid("Unrecognised query.")
}

/// 1 to [`THUMB_BATCH_MAX`] distinct decimal ids separated by commas, first occurrence kept.
/// `None` for an empty list, an empty or non-decimal token, more than [`IDS_TOKENS_MAX`]
/// tokens, or too many distinct ids.
fn parse_ids(csv: &str) -> Option<Vec<PhotoId>> {
    let mut seen = HashSet::new();
    let mut ids = Vec::new();
    for (i, token) in csv.split(',').enumerate() {
        if i == IDS_TOKENS_MAX || token.is_empty() || !token.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let id: PhotoId = token.parse().ok()?;
        if seen.insert(id) {
            if ids.len() == THUMB_BATCH_MAX {
                return None;
            }
            ids.push(id);
        }
    }
    Some(ids)
}

/// Blocking: appends the thumbnail at `path` to `out` when it is a regular file of 1 to
/// [`THUMB_FILE_MAX`] bytes and returns how many bytes it appended; else leaves `out` as it was
/// and returns 0.
fn append_thumb(path: &Path, out: &mut Vec<u8>) -> usize {
    let start = out.len();
    let Ok(file) = std::fs::File::open(path) else {
        return 0;
    };
    match file.metadata() {
        Ok(meta) if meta.is_file() && meta.len() <= THUMB_FILE_MAX => {
            // At most THUMB_FILE_MAX, so the cast cannot truncate.
            out.reserve(meta.len() as usize);
        }
        _ => return 0,
    }
    // `take` keeps a file that grew since `metadata` from going over the limit.
    let read = file.take(THUMB_FILE_MAX + 1).read_to_end(out);
    let n = out.len() - start;
    if read.is_err() || n == 0 || n as u64 > THUMB_FILE_MAX {
        out.truncate(start);
        return 0;
    }
    n
}

/// The wire format of the module docs: one record per id of `ids`, whose bytes `append` adds to
/// the body and counts (0 = not available). Returns the body and whether every record has
/// bytes. `ids` holds at most [`THUMB_BATCH_MAX`] non-negative ids; `append` adds at most
/// [`THUMB_FILE_MAX`] bytes per id.
fn encode(
    ids: &[PhotoId],
    mut append: impl FnMut(PhotoId, &mut Vec<u8>) -> usize,
) -> (Vec<u8>, bool) {
    let mut out = Vec::with_capacity(6 + ids.len() * 12);
    out.extend_from_slice(&THUMB_BATCH_MAGIC);
    let count = u16::try_from(ids.len()).expect("at most THUMB_BATCH_MAX ids");
    out.extend_from_slice(&count.to_be_bytes());
    let mut complete = true;
    for &id in ids {
        out.extend_from_slice(&id.unsigned_abs().to_be_bytes());
        let len_at = out.len();
        out.extend_from_slice(&[0; 4]);
        let n = append(id, &mut out);
        let len = u32::try_from(n).expect("thumbnail at most THUMB_FILE_MAX bytes");
        out[len_at..len_at + 4].copy_from_slice(&len.to_be_bytes());
        complete &= n > 0;
    }
    (out, complete)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_parsed_strictly() {
        assert_eq!(parse_ids("3,1,3,2"), Some(vec![3, 1, 2]));
        assert_eq!(parse_ids("7"), Some(vec![7]));
        for bad in ["", ",", "1,", ",1", "1,,2", "1, 2", "x", "-1", "+1", "1.0"] {
            assert_eq!(parse_ids(bad), None, "{bad:?}");
        }
        let max: Vec<String> = (1..=THUMB_BATCH_MAX).map(|i| i.to_string()).collect();
        assert_eq!(
            parse_ids(&max.join(",")).map(|v| v.len()),
            Some(THUMB_BATCH_MAX)
        );
        assert_eq!(
            parse_ids(&format!("{},1", max.join(","))).map(|v| v.len()),
            Some(THUMB_BATCH_MAX)
        );
        assert_eq!(
            parse_ids(&format!("{},{}", max.join(","), THUMB_BATCH_MAX + 1)),
            None
        );
        // Repeats count towards the token limit.
        let ones = |n: usize| vec!["1"; n].join(",");
        assert_eq!(parse_ids(&ones(IDS_TOKENS_MAX)), Some(vec![1]));
        assert_eq!(parse_ids(&ones(IDS_TOKENS_MAX + 1)), None);
    }

    #[test]
    fn encodes_the_wire_format() {
        let append = |id, out: &mut Vec<u8>| {
            if id == 5 {
                out.extend_from_slice(&[0xAA, 0xBB]);
                2
            } else {
                0
            }
        };
        let (body, complete) = encode(&[5, 0x0102], append);
        assert!(!complete);
        assert_eq!(
            body,
            [
                b"KST1".as_slice(),
                &[0, 2],
                &[0, 0, 0, 0, 0, 0, 0, 5, 0, 0, 0, 2, 0xAA, 0xBB],
                &[0, 0, 0, 0, 0, 0, 1, 2, 0, 0, 0, 0],
            ]
            .concat()
        );
        assert!(encode(&[5], append).1);
    }

    #[test]
    fn append_thumb_leaves_the_body_alone_when_it_refuses() {
        let dir = tempfile::tempdir().unwrap();
        let mut out = b"head".to_vec();
        let ok = dir.path().join("ok.jpg");
        std::fs::write(&ok, b"jpeg").unwrap();
        assert_eq!(append_thumb(&ok, &mut out), 4);
        assert_eq!(out, b"headjpeg");
        let big = dir.path().join("big.jpg");
        std::fs::write(&big, vec![1u8; THUMB_FILE_MAX as usize + 1]).unwrap();
        let empty = dir.path().join("empty.jpg");
        std::fs::write(&empty, b"").unwrap();
        for refused in [
            big,
            empty,
            dir.path().join("missing.jpg"),
            dir.path().to_path_buf(),
        ] {
            assert_eq!(append_thumb(&refused, &mut out), 0, "{refused:?}");
            assert_eq!(out, b"headjpeg", "{refused:?}");
        }
    }
}

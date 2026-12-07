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
use pf_core::types::PhotoId;
use serde::Deserialize;

use super::{IMMUTABLE, accessible_photos, invalid};
use crate::auth::GuestSession;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// A thumbnail file larger than this is left out of a batch (thumbnails are a few tens of KB).
const THUMB_FILE_MAX: u64 = 1 << 20;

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
    let photos = accessible_photos(&state, &session, &ids).await?;
    let cache_dir = state.cache_dir();
    let thumbs: HashMap<PhotoId, Vec<u8>> = tokio::task::spawn_blocking(move || {
        photos
            .into_iter()
            .filter_map(|p| {
                let (thumb, _) = pf_indexer::cache_paths(&cache_dir, p.event_id, p.id);
                read_thumb(&thumb).map(|bytes| (p.id, bytes))
            })
            .collect()
    })
    .await
    .map_err(ApiError::internal)?;

    let complete = ids.iter().all(|id| thumbs.contains_key(id));
    let body = encode(&ids, &thumbs);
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
/// `None` for an empty list, an empty or non-decimal token, or too many distinct ids.
fn parse_ids(csv: &str) -> Option<Vec<PhotoId>> {
    let mut seen = HashSet::new();
    let mut ids = Vec::new();
    for token in csv.split(',') {
        if token.is_empty() || !token.bytes().all(|b| b.is_ascii_digit()) {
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

/// Blocking: the bytes of a regular file of 1 to [`THUMB_FILE_MAX`] bytes, else `None`.
fn read_thumb(path: &Path) -> Option<Vec<u8>> {
    let file = std::fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > THUMB_FILE_MAX {
        return None;
    }
    let mut bytes = Vec::new();
    // `take` keeps a file that grew since `metadata` from going over the limit.
    file.take(THUMB_FILE_MAX + 1).read_to_end(&mut bytes).ok()?;
    let fits = !bytes.is_empty() && bytes.len() as u64 <= THUMB_FILE_MAX;
    fits.then_some(bytes)
}

/// The wire format of the module docs: one record per id of `ids`, empty when `thumbs` has no
/// bytes for it. `ids` holds at most [`THUMB_BATCH_MAX`] non-negative ids.
fn encode(ids: &[PhotoId], thumbs: &HashMap<PhotoId, Vec<u8>>) -> Vec<u8> {
    let size = 6 + ids.len() * 12 + thumbs.values().map(Vec::len).sum::<usize>();
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(&THUMB_BATCH_MAGIC);
    let count = u16::try_from(ids.len()).expect("at most THUMB_BATCH_MAX ids");
    out.extend_from_slice(&count.to_be_bytes());
    for &id in ids {
        let bytes = thumbs.get(&id).map_or(&[][..], Vec::as_slice);
        out.extend_from_slice(&id.unsigned_abs().to_be_bytes());
        let len = u32::try_from(bytes.len()).expect("thumbnail at most THUMB_FILE_MAX bytes");
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(bytes);
    }
    out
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
    }

    #[test]
    fn encodes_the_wire_format() {
        let thumbs = HashMap::from([(5, vec![0xAA, 0xBB])]);
        assert_eq!(
            encode(&[5, 0x0102], &thumbs),
            [
                b"KST1".as_slice(),
                &[0, 2],
                &[0, 0, 0, 0, 0, 0, 0, 5, 0, 0, 0, 2, 0xAA, 0xBB],
                &[0, 0, 0, 0, 0, 0, 1, 2, 0, 0, 0, 0],
            ]
            .concat()
        );
    }
}

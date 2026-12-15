//! The event's people: the list with merge suggestions and families, a person's photos and
//! faces, the owner's corrections (rename, hide, mark as couple, merge, split, "not the same
//! person"), families and face crops. The store does the work; these handlers check that ids
//! belong to the event and map its refusals.
//!
//! An id in the path that is not the event's is 404. An id in the body that is not the event's
//! is 422 `invalid`, like any other bad body.

use axum::extract::{Json, State};
use axum::http::StatusCode;
use axum::response::Response;
use pf_core::api::{
    AdminPhoto, AdminPhotoPage, DistinctRequest, FamilyPatch, FamilySummary, MergeRequest,
    PeopleList, PersonFacePage, PersonGroupFilter, PersonPatch, PersonSummary, SplitRequest,
    SplitResult, SplitTo,
};
use pf_core::config::{PAGE_DEFAULT, PAGE_MAX};
use pf_core::types::{EventId, FaceId};
use pf_store::PersonQuery;
use serde::Deserialize;

use super::cleanup::fill_unhidden;
use super::events::admin_photo;
use super::{ApiJson, ApiPath, ApiQuery, invalid, load_event};
use crate::auth::AdminSession;
use crate::error::{ApiError, ApiResult, db, now};
use crate::state::AppState;

/// Longest person or family name, in characters.
const MAX_NAME_CHARS: usize = 80;
/// Most ids one merge, split or `with` filter may name.
const MAX_IDS: usize = 1000;

fn people_off() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "people_off",
        "People are turned off for this event.",
    )
}

/// A name patch, trimmed: absent keeps the name, `null` or blank clears it, more than
/// [`MAX_NAME_CHARS`] characters is 422.
fn check_name(name: Option<Option<String>>) -> ApiResult<Option<Option<String>>> {
    let Some(Some(name)) = name else {
        return Ok(name);
    };
    let name = name.trim();
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(invalid(format!(
            "Keep the name to {MAX_NAME_CHARS} characters."
        )));
    }
    Ok(Some((!name.is_empty()).then(|| name.to_string())))
}

/// A refusal of ids sent in the body: the store's `NotFound` (not one of the event's) and
/// `Invalid` both become 422 `invalid` with `message`.
fn bad_body(message: &'static str) -> impl FnOnce(ApiError) -> ApiError {
    move |e| {
        if e.status() == StatusCode::NOT_FOUND || e.code() == "invalid" {
            invalid(message)
        } else {
            e
        }
    }
}

fn too_many(n: usize) -> ApiResult<()> {
    if n > MAX_IDS {
        return Err(invalid(format!("Choose at most {MAX_IDS} at a time.")));
    }
    Ok(())
}

/// The person's summary as the list shows it, or 404.
async fn summary(state: &AppState, event: EventId, person: i64) -> ApiResult<PersonSummary> {
    let ratio = load_event(state, event).await?.features.bg_face_ratio;
    db(state, move |s| s.list_people(event, ratio))
        .await?
        .into_iter()
        .find(|p| p.id == person)
        .ok_or_else(ApiError::not_found)
}

async fn people_list(state: &AppState, event: EventId, ratio: f32) -> ApiResult<PeopleList> {
    let mut list = db(state, move |s| {
        Ok(PeopleList {
            people: s.list_people(event, ratio)?,
            suggestions: s.list_merge_suggestions(event)?,
            families: s.list_families(event)?,
            regrouping: false,
            ungrouped_faces: s.count_ungrouped_faces(event)?,
        })
    })
    .await?;
    list.regrouping = state.indexer.regrouping(event);
    Ok(list)
}

/// `GET /events/{id}/people`.
pub(crate) async fn list(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
) -> ApiResult<Json<PeopleList>> {
    let ev = load_event(&state, id).await?;
    Ok(Json(
        people_list(&state, id, ev.features.bg_face_ratio).await?,
    ))
}

/// `POST /events/{id}/people/regroup`: asks for a regroup; the list with `regrouping: true`.
/// 409 `people_off` while people are turned off for the event.
pub(crate) async fn regroup(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
) -> ApiResult<Json<PeopleList>> {
    let ev = load_event(&state, id).await?;
    state.require_processing()?;
    if !ev.features.people_enabled {
        return Err(people_off());
    }
    state.indexer.regroup(id);
    let mut list = people_list(&state, id, ev.features.bg_face_ratio).await?;
    list.regrouping = true;
    Ok(Json(list))
}

/// `PATCH /events/{id}/people/{pid}` (`PersonPatch`): rename, hide or mark as one of the couple.
pub(crate) async fn patch(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath((id, pid)): ApiPath<(EventId, i64)>,
    ApiJson(p): ApiJson<PersonPatch>,
) -> ApiResult<Json<PersonSummary>> {
    load_event(&state, id).await?;
    let p = PersonPatch {
        name: check_name(p.name)?,
        ..p
    };
    db(&state, move |s| s.patch_person(id, pid, &p)).await?;
    Ok(Json(summary(&state, id, pid).await?))
}

#[derive(Deserialize)]
pub(crate) struct PhotosQuery {
    group: Option<PersonGroupFilter>,
    /// Comma-separated person ids.
    with: Option<String>,
    main_only: Option<bool>,
    offset: Option<u32>,
    limit: Option<u32>,
}

/// `1,2, 3` as ids; anything else is 422.
fn parse_ids(list: Option<&str>) -> ApiResult<Vec<i64>> {
    let ids = list
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.parse::<i64>()
                .map_err(|_| invalid("Choose people by id."))
        })
        .collect::<ApiResult<Vec<_>>>()?;
    too_many(ids.len())?;
    Ok(ids)
}

/// `GET /events/{id}/people/{pid}/photos?group=&with=1,2&main_only=&offset=&limit=`: the
/// person's photos (shared or not), by `rel_path`.
pub(crate) async fn photos(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath((id, pid)): ApiPath<(EventId, i64)>,
    ApiQuery(q): ApiQuery<PhotosQuery>,
) -> ApiResult<Json<AdminPhotoPage>> {
    let ratio = load_event(&state, id).await?.features.bg_face_ratio;
    let offset = q.offset.unwrap_or(0);
    let query = PersonQuery {
        group: q.group.unwrap_or(PersonGroupFilter::Any),
        with: parse_ids(q.with.as_deref())?,
        main_only: q.main_only.unwrap_or(false),
        offset,
        limit: q.limit.unwrap_or(PAGE_DEFAULT).clamp(1, PAGE_MAX),
    };
    let (rows, total) = db(&state, move |s| s.person_photos(id, pid, ratio, &query)).await?;
    let end = offset.saturating_add(rows.len() as u32);
    let mut items: Vec<AdminPhoto> = rows.into_iter().map(admin_photo).collect();
    fill_unhidden(&state, id, &mut items).await?;
    Ok(Json(AdminPhotoPage {
        items,
        total,
        next_offset: (end < total).then_some(end),
    }))
}

#[derive(Deserialize)]
pub(crate) struct FacesQuery {
    offset: Option<u32>,
    limit: Option<u32>,
}

/// `GET /events/{id}/people/{pid}/faces?offset=&limit=`: by the photo's `rel_path`.
pub(crate) async fn faces(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath((id, pid)): ApiPath<(EventId, i64)>,
    ApiQuery(q): ApiQuery<FacesQuery>,
) -> ApiResult<Json<PersonFacePage>> {
    load_event(&state, id).await?;
    let offset = q.offset.unwrap_or(0);
    let limit = q.limit.unwrap_or(PAGE_DEFAULT).clamp(1, PAGE_MAX);
    let (items, total) = db(&state, move |s| s.person_faces(id, pid, offset, limit)).await?;
    let end = offset.saturating_add(items.len() as u32);
    Ok(Json(PersonFacePage {
        items,
        total,
        next_offset: (end < total).then_some(end),
    }))
}

/// `POST /events/{id}/people/merge` (`MergeRequest`): the merged person. `into` in `from`, an
/// empty `from` or an id that is not one of the event's people is 422 `invalid`.
pub(crate) async fn merge(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
    ApiJson(req): ApiJson<MergeRequest>,
) -> ApiResult<Json<PersonSummary>> {
    load_event(&state, id).await?;
    too_many(req.from.len())?;
    let into = req.into;
    db(&state, move |s| s.merge_people(id, into, &req.from))
        .await
        .map_err(bad_body(
            "Choose two or more different people of this event.",
        ))?;
    Ok(Json(summary(&state, id, into).await?))
}

/// `POST /events/{id}/people/split` (`SplitRequest`): takes faces out of their person, into a
/// new person, no person, or `person_id`. An empty list, `to: person` without `person_id` or
/// with a face already that person's, or an id that is not the event's is 422 `invalid`.
pub(crate) async fn split(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
    ApiJson(req): ApiJson<SplitRequest>,
) -> ApiResult<Json<SplitResult>> {
    load_event(&state, id).await?;
    too_many(req.face_ids.len())?;
    if req.to == SplitTo::Person && req.person_id.is_none() {
        return Err(invalid("Choose the person these faces belong to."));
    }
    let faces: Vec<FaceId> = req.face_ids;
    let person_id = db(&state, move |s| {
        s.split_faces(id, &faces, req.to, req.person_id, now())
    })
    .await
    .map_err(bad_body("Choose faces of this event and where they go."))?;
    Ok(Json(SplitResult { person_id }))
}

/// `POST /events/{id}/people/distinct` (`DistinctRequest`): the two are not the same person;
/// their merge suggestion goes away. 204.
pub(crate) async fn distinct(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
    ApiJson(req): ApiJson<DistinctRequest>,
) -> ApiResult<StatusCode> {
    load_event(&state, id).await?;
    db(&state, move |s| s.mark_distinct(id, req.a, req.b))
        .await
        .map_err(bad_body("Choose two different people of this event."))?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub(super) struct SaveFamily {
    id: Option<i64>,
    name: String,
    person_ids: Vec<i64>,
    selfie_access: bool,
}

pub(super) async fn save_family(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(event): ApiPath<EventId>,
    ApiJson(body): ApiJson<SaveFamily>,
) -> ApiResult<Json<FamilySummary>> {
    let _op = super::event_op_lock(&state, event).await;
    if !load_event(&state, event).await?.features.people_enabled {
        return Err(people_off());
    }
    let name = check_name(Some(Some(body.name)))?
        .flatten()
        .ok_or_else(|| invalid("Give the family a name."))?;
    if body.person_ids.len() > MAX_IDS {
        return Err(invalid("Too many family members."));
    }
    db(&state, move |s| {
        s.save_family(
            event,
            body.id,
            &name,
            &body.person_ids,
            body.selfie_access,
            now(),
        )
    })
    .await
    .map(Json)
    .map_err(bad_body(
        "Choose at least two different visible people in this event.",
    ))
}

/// `PATCH /events/{id}/families/{fid}` (`FamilyPatch`): accept, dismiss or rename a family.
pub(crate) async fn patch_family(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath((id, fid)): ApiPath<(EventId, i64)>,
    ApiJson(p): ApiJson<FamilyPatch>,
) -> ApiResult<Json<FamilySummary>> {
    load_event(&state, id).await?;
    let p = FamilyPatch {
        name: check_name(p.name)?,
        ..p
    };
    Ok(Json(
        db(&state, move |s| s.patch_family(id, fid, &p)).await?,
    ))
}

/// `GET /events/{id}/faces/{fid}/crop`: a 160 px square JPEG of the face (owner only).
pub(crate) async fn face_crop(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath((id, fid)): ApiPath<(EventId, FaceId)>,
) -> ApiResult<Response> {
    crate::faces::face_crop(&state, id, fid).await
}

#[cfg(test)]
pub(super) mod tests {
    use std::collections::HashSet;

    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use axum::response::Response;
    use pf_core::api::EventFeaturesPatch;
    use pf_core::types::{EventId, FaceId};
    use pf_store::{EventRow, EventUpdate, GroupWrite};
    use serde_json::{Value, json};

    use crate::error::now;
    use crate::testing::{SeedPhoto, TestApp, body_json, call, test_app};

    pub(crate) const RED: [u8; 3] = [255, 0, 0];
    pub(crate) const GREEN: [u8; 3] = [0, 255, 0];
    pub(crate) const BLUE: [u8; 3] = [0, 0, 255];
    pub(crate) const YELLOW: [u8; 3] = [255, 255, 0];

    pub(crate) fn seed(rel_path: &'static str, left: [u8; 3], right: [u8; 3]) -> SeedPhoto {
        SeedPhoto {
            rel_path,
            left,
            right,
        }
    }

    /// The fake analyzer's one-hot embedding index of a colour.
    fn colour_index(c: [u8; 3]) -> usize {
        usize::from(c[0] >= 128) + 2 * usize::from(c[1] >= 128) + 4 * usize::from(c[2] >= 128)
    }

    /// The event's faces of one colour, in id order.
    pub(crate) fn faces_of(app: &TestApp, ev: EventId, colour: [u8; 3]) -> Vec<FaceId> {
        let i = colour_index(colour);
        let inputs = app.state.store.people_inputs(ev).unwrap();
        inputs
            .faces
            .iter()
            .filter(|f| f.embedding[i] > 0.5)
            .map(|f| f.id)
            .collect()
    }

    /// One person per colour of `colours`, in that order (other faces stay ungrouped), with
    /// `merges` and `families` indexing into `colours`. Returns the person ids.
    pub(crate) fn group_by_colour(
        app: &TestApp,
        ev: EventId,
        colours: &[[u8; 3]],
        merges: &[(usize, usize, f32)],
        families: &[Vec<usize>],
    ) -> Vec<i64> {
        let store = &app.state.store;
        let inputs = store.people_inputs(ev).unwrap();
        let groups: Vec<GroupWrite> = colours
            .iter()
            .map(|&c| GroupWrite {
                person: None,
                faces: faces_of(app, ev, c),
            })
            .collect();
        store
            .apply_grouping(
                ev,
                inputs.rev,
                inputs.max_face_id,
                &groups,
                merges,
                families,
                now(),
            )
            .unwrap()
            .expect("not stale")
    }

    pub(crate) fn set_features(app: &TestApp, ev: EventId, features: EventFeaturesPatch) {
        app.state
            .store
            .update_event(
                ev,
                EventUpdate {
                    features: Some(features),
                    ..Default::default()
                },
            )
            .unwrap();
    }

    pub(crate) fn rev(app: &TestApp, ev: EventId) -> i64 {
        app.state.store.people_inputs(ev).unwrap().rev
    }

    pub(crate) async fn send(
        app: &TestApp,
        method: &str,
        uri: &str,
        cookie: &str,
        body: Option<Value>,
    ) -> Response {
        let b = Request::builder()
            .method(method)
            .uri(format!("/admin/api{uri}"))
            .header(header::COOKIE, cookie);
        let req = match body {
            Some(v) => b
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(v.to_string())),
            None => b.body(Body::empty()),
        };
        call(&app.local, req.unwrap()).await
    }

    /// The JSON body of a request that must answer 200.
    pub(crate) async fn ok(
        app: &TestApp,
        method: &str,
        uri: &str,
        cookie: &str,
        body: Option<Value>,
    ) -> Value {
        let resp = send(app, method, uri, cookie, body).await;
        let status = resp.status();
        let json = body_json(resp).await;
        assert_eq!(status, StatusCode::OK, "{method} {uri}: {json}");
        json
    }

    /// The status and error code of a request that must fail.
    pub(crate) async fn refused(
        app: &TestApp,
        method: &str,
        uri: &str,
        cookie: &str,
        body: Option<Value>,
    ) -> (StatusCode, String) {
        let resp = send(app, method, uri, cookie, body).await;
        let status = resp.status();
        let json = body_json(resp).await;
        (
            status,
            json["error"].as_str().unwrap_or_default().to_string(),
        )
    }

    /// Alpha: `a` red alone, `b` red with green, `c` green with blue, `d` blue alone, `e`
    /// yellow alone. Red, green and blue are people; yellow is ungrouped. Red and green are
    /// suggested as one person, and green and blue as a family.
    pub(crate) struct Fixture {
        pub app: TestApp,
        pub cookie: String,
        pub ev: EventRow,
        pub red: i64,
        pub green: i64,
        pub blue: i64,
        pub family: i64,
    }

    impl Fixture {
        pub fn base(&self) -> String {
            format!("/events/{}", self.ev.id)
        }

        pub async fn people(&self) -> Value {
            ok(
                &self.app,
                "GET",
                &format!("{}/people", self.base()),
                &self.cookie,
                None,
            )
            .await
        }

        pub fn person(list: &Value, id: i64) -> &Value {
            list["people"]
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["id"] == id)
                .unwrap_or_else(|| panic!("no person {id} in {list}"))
        }
    }

    pub(crate) async fn fixture() -> Fixture {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        let ev = app
            .seed_event(
                "Alpha",
                "pw",
                &[
                    seed("a.png", RED, RED),
                    seed("b.png", RED, GREEN),
                    seed("c.png", GREEN, BLUE),
                    seed("d.png", BLUE, BLUE),
                    seed("e.png", YELLOW, YELLOW),
                ],
            )
            .await;
        let ids = group_by_colour(
            &app,
            ev.id,
            &[RED, GREEN, BLUE],
            &[(0, 1, 0.9)],
            &[vec![1, 2]],
        );
        let family = app.state.store.list_families(ev.id).unwrap()[0].id;
        Fixture {
            app,
            cookie,
            ev,
            red: ids[0],
            green: ids[1],
            blue: ids[2],
            family,
        }
    }

    fn paths(page: &Value) -> Vec<String> {
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["rel_path"].as_str().unwrap().to_string())
            .collect()
    }

    fn ids(list: &Value) -> HashSet<i64> {
        list["people"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["id"].as_i64().unwrap())
            .collect()
    }

    #[tokio::test]
    async fn manual_family_rejects_other_events_and_preserves_members_on_failed_edits() {
        let f = fixture().await;
        let other = f
            .app
            .seed_event("Other", "pw", &[seed("other.png", RED, RED)])
            .await;
        let stranger = group_by_colour(&f.app, other.id, &[RED], &[], &[])[0];
        let url = format!("{}/families", f.base());
        let saved = ok(
            &f.app,
            "POST",
            &url,
            &f.cookie,
            Some(json!({
                "name":"Home","person_ids":[f.red,f.blue],"selfie_access":false
            })),
        )
        .await;
        let before = f.people().await;
        for ids in [vec![f.red], vec![f.red, f.red], vec![f.green, stranger]] {
            let (status, _) = refused(
                &f.app,
                "POST",
                &url,
                &f.cookie,
                Some(json!({
                    "id":saved["id"],"name":"Changed","person_ids":ids,"selfie_access":true
                })),
            )
            .await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        }
        assert_eq!(before["families"], f.people().await["families"]);
        assert!(!f.app.state.store.has_selfie_families(f.ev.id).unwrap());
    }

    #[tokio::test]
    async fn the_list_has_people_suggestions_and_families() {
        let f = fixture().await;
        let list = f.people().await;
        assert_eq!(
            ids(&list),
            HashSet::from([f.red, f.green, f.blue]),
            "{list}"
        );
        for id in [f.red, f.green, f.blue] {
            let p = Fixture::person(&list, id);
            assert_eq!(
                (p["photo_count"].as_u64(), p["face_count"].as_u64()),
                (Some(2), Some(2)),
                "{p}"
            );
            assert_eq!(p["name"], Value::Null, "{p}");
            assert_eq!(
                (p["hidden"].as_bool(), p["is_couple"].as_bool()),
                (Some(false), Some(false))
            );
            assert!(p["cover_face_id"].is_i64(), "{p}");
        }
        let (a, b) = (f.red.min(f.green), f.red.max(f.green));
        let suggestions = list["suggestions"].as_array().unwrap();
        assert_eq!(suggestions.len(), 1, "{list}");
        assert_eq!(
            (suggestions[0]["a"].as_i64(), suggestions[0]["b"].as_i64()),
            (Some(a), Some(b))
        );
        assert!((suggestions[0]["score"].as_f64().unwrap() - 0.9).abs() < 1e-4);
        let mut members = vec![f.green, f.blue];
        members.sort();
        assert_eq!(
            list["families"],
            json!([{"id": f.family, "name": null, "status": "suggested", "person_ids": members}])
        );
        assert_eq!(list["ungrouped_faces"], 1, "the yellow face");
        assert_eq!(list["regrouping"], false);
    }

    #[tokio::test]
    async fn rename_hide_and_couple() {
        let f = fixture().await;
        let uri = format!("{}/people/{}", f.base(), f.red);
        let before = rev(&f.app, f.ev.id);

        let p = ok(
            &f.app,
            "PATCH",
            &uri,
            &f.cookie,
            Some(json!({"name": "  Asha  "})),
        )
        .await;
        assert_eq!(
            (p["id"].as_i64(), &p["name"]),
            (Some(f.red), &json!("Asha")),
            "{p}"
        );
        assert_eq!(p["pinned"], true, "a correction pins the person");
        assert_eq!(p["face_count"], 2, "the summary is complete: {p}");
        assert!(rev(&f.app, f.ev.id) > before);

        let p = ok(
            &f.app,
            "PATCH",
            &uri,
            &f.cookie,
            Some(json!({"hidden": true, "is_couple": true})),
        )
        .await;
        assert_eq!(
            (&p["name"], &p["hidden"], &p["is_couple"]),
            (&json!("Asha"), &json!(true), &json!(true))
        );
        let list = f.people().await;
        let listed = Fixture::person(&list, f.red);
        assert_eq!(
            (&listed["hidden"], &listed["is_couple"]),
            (&json!(true), &json!(true)),
            "hidden people stay listed"
        );

        // At most 80 characters, counted as characters; a refused name changes nothing.
        let long = "x".repeat(81);
        let (status, code) = refused(
            &f.app,
            "PATCH",
            &uri,
            &f.cookie,
            Some(json!({"name": long})),
        )
        .await;
        assert_eq!(
            (status, code.as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, "invalid")
        );
        let name = "é".repeat(80);
        let p = ok(
            &f.app,
            "PATCH",
            &uri,
            &f.cookie,
            Some(json!({"name": name})),
        )
        .await;
        assert_eq!(p["name"], json!(name));

        // Blank and null both mean no name.
        let p = ok(
            &f.app,
            "PATCH",
            &uri,
            &f.cookie,
            Some(json!({"name": "   "})),
        )
        .await;
        assert_eq!(p["name"], Value::Null, "{p}");
        ok(
            &f.app,
            "PATCH",
            &uri,
            &f.cookie,
            Some(json!({"name": "Asha"})),
        )
        .await;
        let p = ok(
            &f.app,
            "PATCH",
            &uri,
            &f.cookie,
            Some(json!({"name": null})),
        )
        .await;
        assert_eq!(p["name"], Value::Null, "{p}");
        let p = ok(
            &f.app,
            "PATCH",
            &uri,
            &f.cookie,
            Some(json!({"is_couple": false})),
        )
        .await;
        assert_eq!(
            (&p["hidden"], &p["is_couple"]),
            (&json!(true), &json!(false))
        );

        // A family is named and accepted the same way.
        let uri = format!("{}/families/{}", f.base(), f.family);
        let fam = ok(
            &f.app,
            "PATCH",
            &uri,
            &f.cookie,
            Some(json!({"name": " The Rao family ", "status": "accepted"})),
        )
        .await;
        assert_eq!(
            (&fam["name"], &fam["status"]),
            (&json!("The Rao family"), &json!("accepted")),
            "{fam}"
        );
        let (status, _) = refused(
            &f.app,
            "PATCH",
            &uri,
            &f.cookie,
            Some(json!({"name": "y".repeat(81)})),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        let fam = ok(&f.app, "PATCH", &uri, &f.cookie, Some(json!({"name": ""}))).await;
        assert_eq!(fam["name"], Value::Null);
    }

    #[tokio::test]
    async fn merge_and_split_change_the_list() {
        let f = fixture().await;
        let ev = f.ev.id;
        let r0 = rev(&f.app, ev);

        let merged = ok(
            &f.app,
            "POST",
            &format!("{}/people/merge", f.base()),
            &f.cookie,
            Some(json!({"into": f.red, "from": [f.green]})),
        )
        .await;
        assert_eq!(merged["id"], f.red);
        assert_eq!(merged["face_count"], 4, "{merged}");
        assert_eq!(merged["photo_count"], 3, "a, b and c: {merged}");
        let r1 = rev(&f.app, ev);
        assert!(r1 > r0, "merge bumps people_rev");
        let list = f.people().await;
        assert_eq!(ids(&list), HashSet::from([f.red, f.blue]));

        // The two green faces go to a new person.
        let green = faces_of(&f.app, ev, GREEN);
        assert_eq!(green.len(), 2);
        let split = ok(
            &f.app,
            "POST",
            &format!("{}/people/split", f.base()),
            &f.cookie,
            Some(json!({"face_ids": green, "to": "new"})),
        )
        .await;
        let new = split["person_id"].as_i64().expect("a new person");
        let r2 = rev(&f.app, ev);
        assert!(r2 > r1, "split bumps people_rev");
        let list = f.people().await;
        assert_eq!(ids(&list), HashSet::from([f.red, f.blue, new]));
        assert_eq!(Fixture::person(&list, f.red)["face_count"], 2);
        assert_eq!(Fixture::person(&list, new)["face_count"], 2);

        // One to nobody, the other to blue.
        let split = ok(
            &f.app,
            "POST",
            &format!("{}/people/split", f.base()),
            &f.cookie,
            Some(json!({"face_ids": [green[0]], "to": "nobody"})),
        )
        .await;
        assert_eq!(split, json!({"person_id": null}));
        let r3 = rev(&f.app, ev);
        assert!(r3 > r2);
        assert_eq!(
            f.people().await["ungrouped_faces"],
            2,
            "yellow and one green"
        );
        let split = ok(
            &f.app,
            "POST",
            &format!("{}/people/split", f.base()),
            &f.cookie,
            Some(json!({"face_ids": [green[1]], "to": "person", "person_id": f.blue})),
        )
        .await;
        assert_eq!(split, json!({"person_id": f.blue}));
        assert!(rev(&f.app, ev) > r3);
        let list = f.people().await;
        assert_eq!(Fixture::person(&list, f.blue)["face_count"], 3, "{list}");
    }

    #[tokio::test]
    async fn bad_merge_and_split_requests_are_422() {
        let f = fixture().await;
        let ev = f.ev.id;
        let other = f
            .app
            .seed_event("Beta", "pw", &[seed("x.png", RED, RED)])
            .await;
        let theirs = group_by_colour(&f.app, other.id, &[RED], &[], &[])[0];
        let their_face = faces_of(&f.app, other.id, RED)[0];
        let my_red_face = faces_of(&f.app, ev, RED)[0];
        let before = (rev(&f.app, ev), f.people().await);

        let merge = format!("{}/people/merge", f.base());
        let split = format!("{}/people/split", f.base());
        let distinct = format!("{}/people/distinct", f.base());
        let bad = [
            (&merge, json!({"into": f.red, "from": [f.red]})),
            (&merge, json!({"into": f.red, "from": [f.green, f.red]})),
            (&merge, json!({"into": f.red, "from": []})),
            (&merge, json!({"into": f.red, "from": [999_999]})),
            (&merge, json!({"into": 999_999, "from": [f.red]})),
            (&merge, json!({"into": f.red, "from": [theirs]})),
            (&merge, json!({"into": f.red})),
            (&split, json!({"face_ids": [my_red_face], "to": "person"})),
            (
                &split,
                json!({"face_ids": [my_red_face], "to": "person", "person_id": f.red}),
            ),
            (
                &split,
                json!({"face_ids": [my_red_face], "to": "person", "person_id": theirs}),
            ),
            (&split, json!({"face_ids": [], "to": "new"})),
            (&split, json!({"face_ids": [their_face], "to": "new"})),
            (&split, json!({"face_ids": [999_999], "to": "nobody"})),
            (
                &split,
                json!({"face_ids": [my_red_face], "to": "elsewhere"}),
            ),
            (&distinct, json!({"a": f.red, "b": f.red})),
            (&distinct, json!({"a": f.red, "b": theirs})),
        ];
        for (uri, body) in bad {
            let (status, code) = refused(&f.app, "POST", uri, &f.cookie, Some(body.clone())).await;
            assert_eq!(
                (status, code.as_str()),
                (StatusCode::UNPROCESSABLE_ENTITY, "invalid"),
                "{uri} {body}"
            );
        }
        assert_eq!(
            (rev(&f.app, ev), f.people().await),
            before,
            "nothing changed"
        );
    }

    #[tokio::test]
    async fn highlight_picker_matches_named_people_without_duplicate_photos() {
        let f = fixture().await;
        let person = format!("{}/people/{}", f.base(), f.red);
        let picker = format!("{}/highlights/photos", f.base());
        ok(
            &f.app,
            "PATCH",
            &person,
            &f.cookie,
            Some(json!({"name":"Asha"})),
        )
        .await;
        let query = json!({"search":"ASH","limit":24,"offset":0});
        let page = ok(&f.app, "POST", &picker, &f.cookie, Some(query.clone())).await;
        assert_eq!(paths(&page), ["a.png", "b.png"]);
        ok(
            &f.app,
            "PATCH",
            &person,
            &f.cookie,
            Some(json!({"hidden":true})),
        )
        .await;
        let page = ok(&f.app, "POST", &picker, &f.cookie, Some(query)).await;
        assert_eq!(page["total"], 0);
    }

    #[tokio::test]
    async fn person_photos_apply_the_filters() {
        let f = fixture().await;
        let photos = |pid: i64, q: &str| format!("{}/people/{pid}/photos{q}", f.base());
        let page = ok(&f.app, "GET", &photos(f.red, ""), &f.cookie, None).await;
        assert_eq!(paths(&page), ["a.png", "b.png"]);
        assert_eq!(
            (page["total"].as_u64(), &page["next_offset"]),
            (Some(2), &Value::Null)
        );
        assert_eq!(page["items"][1]["face_count"], 2, "{page}");
        let alone = ok(
            &f.app,
            "GET",
            &photos(f.red, "?group=alone"),
            &f.cookie,
            None,
        )
        .await;
        assert_eq!(paths(&alone), ["a.png"]);
        let others = ok(
            &f.app,
            "GET",
            &photos(f.red, "?group=with_others"),
            &f.cookie,
            None,
        )
        .await;
        assert_eq!(paths(&others), ["b.png"]);
        let with = ok(
            &f.app,
            "GET",
            &photos(f.red, &format!("?with={}", f.green)),
            &f.cookie,
            None,
        )
        .await;
        assert_eq!(paths(&with), ["b.png"]);
        let with = ok(
            &f.app,
            "GET",
            &photos(f.green, &format!("?with={},{}", f.red, f.blue)),
            &f.cookie,
            None,
        )
        .await;
        assert_eq!(paths(&with), Vec::<String>::new(), "no photo has all three");
        let paged = ok(&f.app, "GET", &photos(f.red, "?limit=1"), &f.cookie, None).await;
        assert_eq!(
            (paths(&paged), &paged["next_offset"]),
            (vec!["a.png".to_string()], &json!(1))
        );
        let paged = ok(
            &f.app,
            "GET",
            &photos(f.red, "?offset=1&limit=1"),
            &f.cookie,
            None,
        )
        .await;
        assert_eq!(
            (paths(&paged), &paged["next_offset"]),
            (vec!["b.png".to_string()], &Value::Null)
        );

        // With the background ratio at 0.6, the right third of a photo (half the size of the
        // left face) is in the background.
        set_features(
            &f.app,
            f.ev.id,
            EventFeaturesPatch {
                bg_face_ratio: Some(0.6),
                ..Default::default()
            },
        );
        let all = ok(&f.app, "GET", &photos(f.green, ""), &f.cookie, None).await;
        assert_eq!(paths(&all), ["b.png", "c.png"]);
        let main = ok(
            &f.app,
            "GET",
            &photos(f.green, "?main_only=true"),
            &f.cookie,
            None,
        )
        .await;
        assert_eq!(paths(&main), ["c.png"]);

        for q in ["?with=red", "?group=crowd", "?main_only=maybe"] {
            let (status, code) = refused(&f.app, "GET", &photos(f.red, q), &f.cookie, None).await;
            assert_eq!(
                (status, code.as_str()),
                (StatusCode::UNPROCESSABLE_ENTITY, "invalid"),
                "{q}"
            );
        }

        let faces = ok(
            &f.app,
            "GET",
            &format!("{}/people/{}/faces?limit=1", f.base(), f.red),
            &f.cookie,
            None,
        )
        .await;
        assert_eq!(
            (
                faces["total"].as_u64(),
                faces["items"].as_array().map(Vec::len)
            ),
            (Some(2), Some(1))
        );
        assert_eq!(faces["next_offset"], 1);
        let red_faces = faces_of(&f.app, f.ev.id, RED);
        assert!(red_faces.contains(&faces["items"][0]["face_id"].as_i64().unwrap()));
    }

    #[tokio::test]
    async fn ids_of_another_event_are_404() {
        let f = fixture().await;
        let other = f
            .app
            .seed_event("Beta", "pw", &[seed("x.png", RED, GREEN)])
            .await;
        let theirs = group_by_colour(&f.app, other.id, &[RED, GREEN], &[], &[vec![0, 1]]);
        let their_family = f.app.state.store.list_families(other.id).unwrap()[0].id;
        let base = f.base();
        let not_found = [
            (
                "PATCH",
                format!("{base}/people/{}", theirs[0]),
                Some(json!({"name": "X"})),
            ),
            ("GET", format!("{base}/people/{}/photos", theirs[0]), None),
            ("GET", format!("{base}/people/{}/faces", theirs[0]), None),
            (
                "PATCH",
                format!("{base}/families/{their_family}"),
                Some(json!({"status": "accepted"})),
            ),
            (
                "PATCH",
                format!("{base}/people/999999"),
                Some(json!({"hidden": true})),
            ),
            ("GET", "/events/999999/people".to_string(), None),
            ("POST", "/events/999999/people/regroup".to_string(), None),
            (
                "POST",
                "/events/999999/people/merge".to_string(),
                Some(json!({"into": f.red, "from": [f.green]})),
            ),
        ];
        for (method, uri, body) in not_found {
            let (status, _) = refused(&f.app, method, &uri, &f.cookie, body).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{method} {uri}");
        }
        // Nothing of Beta changed.
        let row = f.app.state.store.list_people(other.id, 0.33).unwrap();
        assert!(row.iter().all(|p| p.name.is_none() && !p.hidden));
        let fam = &f.app.state.store.list_families(other.id).unwrap()[0];
        assert_eq!(fam.status, pf_core::api::FamilyStatus::Suggested);
    }

    /// A pinned person whose faces were all taken away stays listed, with no faces and no
    /// cover, and can still be renamed.
    #[tokio::test]
    async fn a_person_with_no_faces() {
        let f = fixture().await;
        let red = faces_of(&f.app, f.ev.id, RED);
        ok(
            &f.app,
            "POST",
            &format!("{}/people/split", f.base()),
            &f.cookie,
            Some(json!({"face_ids": red, "to": "nobody"})),
        )
        .await;
        let list = f.people().await;
        let p = Fixture::person(&list, f.red);
        assert_eq!(
            (&p["face_count"], &p["photo_count"], &p["cover_face_id"]),
            (&json!(0), &json!(0), &Value::Null),
            "{p}"
        );
        let uri = format!("{}/people/{}", f.base(), f.red);
        let p = ok(
            &f.app,
            "PATCH",
            &uri,
            &f.cookie,
            Some(json!({"name": "Asha"})),
        )
        .await;
        assert_eq!(
            (&p["name"], &p["face_count"], &p["cover_face_id"]),
            (&json!("Asha"), &json!(0), &Value::Null),
            "{p}"
        );
        let photos = ok(&f.app, "GET", &format!("{uri}/photos"), &f.cookie, None).await;
        assert_eq!(
            photos,
            json!({"items": [], "total": 0, "next_offset": null})
        );
        let faces = ok(&f.app, "GET", &format!("{uri}/faces"), &f.cookie, None).await;
        assert_eq!(faces, json!({"items": [], "total": 0, "next_offset": null}));
    }

    #[tokio::test]
    async fn regroup_is_refused_when_people_are_off() {
        let f = fixture().await;
        let uri = format!("{}/people/regroup", f.base());
        // The regroup itself runs in the background; only the answer is checked here.
        let list = ok(&f.app, "POST", &uri, &f.cookie, None).await;
        assert_eq!(list["regrouping"], true);

        set_features(
            &f.app,
            f.ev.id,
            EventFeaturesPatch {
                people_enabled: Some(false),
                ..Default::default()
            },
        );
        let (status, code) = refused(&f.app, "POST", &uri, &f.cookie, None).await;
        assert_eq!(
            (status, code.as_str()),
            (StatusCode::CONFLICT, "people_off")
        );
    }

    #[tokio::test]
    async fn dismissing_a_suggestion_removes_it() {
        let f = fixture().await;
        let before = rev(&f.app, f.ev.id);
        let resp = send(
            &f.app,
            "POST",
            &format!("{}/people/distinct", f.base()),
            &f.cookie,
            Some(json!({"a": f.green, "b": f.red})),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::NO_CONTENT);
        assert!(rev(&f.app, f.ev.id) > before);
        let list = f.people().await;
        assert_eq!(list["suggestions"], json!([]), "{list}");
        assert_eq!(ids(&list).len(), 3, "both people stay");
        assert_eq!(Fixture::person(&list, f.red)["pinned"], true);
        assert_eq!(Fixture::person(&list, f.green)["pinned"], true);
        // The same pair is never suggested again.
        let inputs = f.app.state.store.people_inputs(f.ev.id).unwrap();
        assert!(
            inputs
                .distinct
                .contains(&(f.red.min(f.green), f.red.max(f.green)))
        );
    }
}

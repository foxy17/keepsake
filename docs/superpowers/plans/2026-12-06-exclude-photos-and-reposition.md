# Exclude Photos From Sharing + Keepsake Repositioning Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Let the owner mark photos as "not shared" so no guest route can ever return them, and reword the product as **Keepsake**: wedding and engagement photo sharing where every guest gets their own photos (the selfie is only how a guest finds theirs).

**Architecture:** Exclusion is one SQLite table keyed on `(event_id, rel_path)`, so the flag outlives re-indexing (which gives a changed file a new photo id). `pf-store` gains a set of `*_shared_*` queries that can never return an excluded photo; the guest API uses only those, and face search skips excluded photos at query time (the in-memory index is not mutated). An `exclusion_rev` counter per event rides on the guest heartbeat so an open guest page drops withdrawn photos within 15 s. The product name lives in one constant per codebase.

**Tech Stack:** unchanged. Rust workspace (axum, rusqlite, ts-rs), Preact + Vite + TS + Vitest, Playwright.

**Spec:** the **Requirements** section below is the spec for this change. Conventions and the existing contract: `docs/superpowers/specs/2026-12-06-selfie-photo-finder-design.md` and `docs/superpowers/plans/2026-12-06-selfie-photo-finder.md` (sections "Shared contract" and "HTTP API"). Read all three before a task.

## Requirements

**R1. Exclusion.** The owner can mark photos as not shared (private, unflattering, family-only).
- R1.1 An excluded photo never reaches a guest: not in face-search results or their count, not in "All photos" (list, total, pagination, photo-ids), not as thumbnail, preview, single download, zip entry, or cover. Enforced on the server. Every guest route answers an excluded id exactly as it answers an id that does not exist.
- R1.2 A photo excluded after a guest loaded it stops being served at once, even when it is in that guest's cached allowed set, and leaves an open guest page without a reload.
- R1.3 Dashboard: a paged thumbnail grid of an event's photos showing excluded ones marked; toggle one photo; multi-select with "select all on page" and shift-click range; a filter (all / shared / not shared); exclude or re-share a whole subfolder.
- R1.4 The flag survives rescans (changed file, file removed and put back) and restarts. Re-sharing restores the photo everywhere.
- R1.5 The event cover is never an excluded photo.
- R1.6 The access log has no admin-action concept (every `LogKind` is a guest action), so exclusion changes are not logged.

**R2. Repositioning.** Product name **Keepsake**. Tagline: `Wedding and engagement photos, shared so every guest gets their own.` Guest- and owner-facing copy, the invite message and the README lead with photo sharing; selfie search is described as how a guest finds their photos. The name is one constant in Rust and one in the web code.

## Global Constraints

- Integration branch: `feat/photofinder`. Never touch `docs/images/**` (the owner has uncommitted work there).
- A task edits only the files in its **Files** block. Dependency manifests (`Cargo.toml`, `Cargo.lock`, `package.json`, `package-lock.json`) do not change.
- Guest code in `crates/pf-server/src/guest/**` reads photos only through the `*_shared_*` store methods and `search_expanded_excluding` (Task 5 adds a test that enforces this).
- Guests never see a trace of an excluded photo: no placeholder tile, no "hidden" count, no different error.
- Owner-facing wording for the flag: **"Not shared"** (state), **"Don't share"** / **"Share again"** (actions). The word "excluded" stays in code only.
- The name appears in code only as `pf_core::config::APP_NAME` (Rust) and `APP_NAME` from `@photofinder/shared` (web). No other string literal `Keepsake`, `PhotoFinder` or `SelfieSift` in `crates/**/src` user-facing output or `web/{guest,admin}`.
- Not renamed: crates, the `photofinder` binary, Docker image, `PHOTOFINDER_*` env vars, `photofinder.db`, `photofinder-log.csv`, the `@photofinder/*` npm scope.
- All constraints of the original plan still hold (originals never modified, selfie never on disk, every photo URL needs a session, no Python).

## Review Focus

1. **A guest has the gallery open when the owner excludes a photo.** The tile goes within one heartbeat and every URL for it is refused from that moment, including for a guest whose allowed set still holds the id. (Task 5 `exclusion_after_search_revokes_access`, Task 3 `removes a photo the owner stopped sharing`, Task 7 e2e.)
2. **The excluded file is re-exported, or removed and put back, then rescanned.** It gets a new photo id and must still be excluded. (Task 2 `exclusion_survives_replace_and_delete_readd`, Task 6 `exclusion_survives_rescan_of_a_changed_file`.)
3. **A guest walks sequential ids.** An excluded id is indistinguishable from an unknown one on thumb, preview, download and zip, with "All photos" on or off. (Task 5 `excluded_photo_answers_like_an_unknown_id_on_every_route`.)
4. **Folder names that look like patterns or prefixes:** `fam` vs `family`, names with `%`, `_`, spaces, Unicode. Excluding `fam` touches only `fam/…`. (Task 2 `folder_exclusion_matches_only_that_folder`.)
5. **Bulk actions that hit special photos:** the selection contains the cover; the owner picks an excluded photo as cover; a long zip is already streaming when a photo in it is excluded. (Task 2 `cover_and_exclusion_never_overlap`, Task 6 `cover_rules`, Task 5 `zip_skips_photos_excluded_mid_download`.)

## Decisions made in this plan

| Topic | Decision |
|---|---|
| Flag storage | Table `photo_exclusions(event_id, rel_path)`, not a column on `photos`. A changed file is re-inserted under a new id and a removed file loses its row; the path survives both. A file that is renamed or moved is a new path and is shared again. |
| Search | The in-memory index keeps every face. `refresh_matches` loads the event's excluded ids per search and calls `search_expanded_excluding`, so excluded faces neither match nor feed query expansion. No index mutation, nothing to invalidate. |
| Browser cache | Thumbnails and previews keep `private, max-age=31536000, immutable`. The server refuses an excluded photo immediately and the guest page drops it within 15 s, but bytes a browser already holds cannot be recalled. Revalidating instead would cost one request per thumbnail per visit through a tunnel with a request cap. |
| Open guest pages | `POST /heartbeat` stays 204 and adds the header `X-Exclusion-Rev: <n>`. When the number changes, the gallery re-reads `/photo-ids` and prunes its loaded list. |
| Folder exclusion | A one-time bulk action over the photos currently under `folder/` (all depths), not a standing rule. Photos added to that folder later are shared until excluded; the UI says so. |
| Cover | Excluding the cover photo clears the cover (reported as `cover_cleared`). Setting an excluded photo as cover is refused. Re-sharing does not restore the cover. |
| Counts | `EventAdmin.photo_count` stays "all indexed photos"; new `excluded_count`. Guests see only shared counts. |
| Zip | Each entry is re-checked just before its file is opened; a photo excluded mid-download is skipped silently (not listed in `MISSING.txt`). |
| Access log | Not extended (R1.6). |
| Copy | The guest selfie screen keeps "Take a selfie to find your photos" (it is the how-step). Changed: landing tagline, invite message, dashboard copy, CLI text, README. |
| README banner | The banner block points at `docs/images/keepsake-banner.png` (produced by the owner outside this plan). If that file is not committed on the branch when Task 8 runs, the block is removed instead. No task edits image files. |

## Execution model

Each parallel task runs in its own git worktree and branch (`task/NN-name`) cut from `feat/photofinder` at the start of its wave; the orchestrator merges at the end of the wave and runs the gate. Set `PF_ASSETS_DIR=C:\Users\arnav\orca\projects\PhotoAI\assets` for every worker. A fresh worktree needs `npm --prefix web ci` once.

| Wave | Tasks | Needs | Files owned |
|---|---|---|---|
| 0 (sequential, on `feat/photofinder`) | 1 Contract + brand constants | — | `crates/pf-core/**`, `web/shared/**`, two brand lines in `pf-server/src/router.rs` and `photofinder/src/main.rs`, placeholder fields in `pf-server/src/admin/events.rs` and `web/admin/src/mock.ts` |
| 1 (3 parallel) | 2 Data layer · 3 Guest web · 4 Admin web | T1 | 2: `crates/pf-store/**`, `crates/pf-search/**` · 3: `web/guest/**` · 4: `web/admin/**` |
| 2 (2 parallel) | 5 Guest API · 6 Admin API | T2 | 5: `crates/pf-server/src/guest/**` · 6: `crates/pf-server/src/admin/**` |
| 3 (2 parallel) | 7 E2E + smoke checklist · 8 README | 7: all · 8: T4 copy | 7: `web/e2e/tests/smoke.spec.ts`, `docs/smoke-test.md` · 8: `README.md` |

Tasks 3 and 4 need only Task 1 and may keep running through Wave 2.

**Wave gate** (on `feat/photofinder` after each merge):

```powershell
cargo fmt --all --check; cargo clippy --workspace --all-targets -- -D warnings; cargo test --workspace
npm --prefix web run build; npm --prefix web test
```

---

## Shared contract (final names; Task 1 writes the DTOs, Task 2 the store and search API)

### DTOs (`pf_core::api`, same derives and `#[ts(export)]` as the existing ones)

```rust
pub struct EventAdmin { /* existing fields */ pub excluded_count: u32 }
pub struct AdminPhoto { /* existing fields */ pub excluded: bool }
#[serde(rename_all = "snake_case")]
pub enum PhotoFilter { All, Shared, Excluded }                 // Copy, Eq, Hash like DownloadMode
pub struct PhotoFolder { pub path: String, pub photo_count: u32, pub excluded_count: u32 }
pub struct ExclusionRequest { pub excluded: bool,
    #[serde(default)] #[ts(type = "Array<number>")] pub photo_ids: Vec<i64>,
    #[serde(default)] pub folder: Option<String> }
pub struct ExclusionResult { pub changed: u32, pub excluded_count: u32, pub cover_cleared: bool }
```

### HTTP (additions to the Admin table; all need an admin session)

| Method + path | Request | Response |
|---|---|---|
| `GET /events/{id}/photos?offset&limit&filter&folder` | `filter` = `all` (default) / `shared` / `excluded`; `folder` optional | `AdminPhotoPage`; `total` counts the filtered set |
| `GET /events/{id}/photo-folders` | — | `PhotoFolder[]`, ascending by `path` |
| `POST /events/{id}/photos/exclusion` | `ExclusionRequest`: exactly one of non-empty `photo_ids` (at most 1000) or `folder` | `ExclusionResult`; 422 `invalid` otherwise |
| `PATCH /events/{id}` | `cover_photo_id` of an excluded photo | 422 `invalid` |

`folder` is a forward-slash path relative to the photo folder, no leading or trailing `/`, no `\`, no empty, `.` or `..` segment; it matches every photo whose `rel_path` starts with `folder/`.

Guest: `POST /heartbeat` → 204 with header `X-Exclusion-Rev: <i64>`. No other guest route changes shape.

### Store (`pf_store`)

```sql
-- crates/pf-store/migrations/003_photo_exclusions.sql
CREATE TABLE photo_exclusions (
  event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  rel_path TEXT NOT NULL, excluded_at INTEGER NOT NULL,
  PRIMARY KEY (event_id, rel_path)) WITHOUT ROWID;
ALTER TABLE events ADD COLUMN exclusion_rev INTEGER NOT NULL DEFAULT 0;
```

```rust
pub struct PhotoRow    { /* existing */ pub excluded: bool }        // true when a photo_exclusions row matches (event_id, rel_path)
pub struct EventCounts { /* existing */ pub excluded: u32 }         // `photos` still counts every indexed photo
pub struct ExclusionChange { pub changed: u32, pub cover_cleared: bool }
pub struct FolderCount { pub path: String, pub photos: u32, pub excluded: u32 }

impl Store {
    // Guest-facing: never return an excluded photo.
    pub fn get_shared_photo(&self, event: EventId, id: PhotoId) -> Result<Option<PhotoRow>>;
    pub fn get_shared_photos_by_ids(&self, event: EventId, ids: &[PhotoId]) -> Result<Vec<PhotoRow>>; // order of `ids`
    pub fn list_shared_photos(&self, event: EventId, offset: u32, limit: u32) -> Result<Vec<PhotoRow>>; // by rel_path
    pub fn list_shared_photo_ids(&self, event: EventId) -> Result<Vec<PhotoId>>;                        // by rel_path
    pub fn count_shared_photos(&self, event: EventId) -> Result<u32>;
    pub fn list_excluded_photo_ids(&self, event: EventId) -> Result<HashSet<PhotoId>>;
    pub fn exclusion_rev(&self, event: EventId) -> Result<i64>;                                         // 0 for an unknown event
    // Owner-facing.
    pub fn list_photos_filtered(&self, event: EventId, filter: PhotoFilter, folder: Option<&str>, offset: u32, limit: u32) -> Result<Vec<PhotoRow>>;
    pub fn count_photos_filtered(&self, event: EventId, filter: PhotoFilter, folder: Option<&str>) -> Result<u32>;
    pub fn list_photo_folders(&self, event: EventId) -> Result<Vec<FolderCount>>;
    pub fn set_photos_excluded(&self, event: EventId, ids: &[PhotoId], excluded: bool, now: i64) -> Result<ExclusionChange>;
    pub fn set_folder_excluded(&self, event: EventId, folder: &str, excluded: bool, now: i64) -> Result<ExclusionChange>;
}
```

Existing methods keep their behaviour (they still return every photo; `PhotoRow.excluded` is now filled in). `update_event` with `cover_photo_id: Some(Some(id))` of an excluded photo returns `Error::Invalid("cover_excluded")` and writes nothing.

### Search (`pf_search::EventIndex`)

```rust
/// `search_expanded` as if no face of a photo in `excluded` were in the index.
pub fn search_expanded_excluding(&self, selfie: &[f32], threshold: f32, excluded: &HashSet<PhotoId>) -> Vec<PhotoMatch>;
```

### Brand

`pf_core::config::APP_NAME = "Keepsake"`, `APP_TAGLINE = "Wedding and engagement photos, shared so every guest gets their own."`; the same two exports from `web/shared/src/brand.ts`.

---

# Wave 0

### Task 1: Contract and brand constants

**Files:**
- Modify: `crates/pf-core/src/api.rs`, `crates/pf-core/src/config.rs`, `crates/pf-core/tests/contract.rs`
- Create: `web/shared/src/brand.ts`; Modify: `web/shared/src/index.ts`; regenerated: `web/shared/src/generated/*`
- Modify (one line each): `crates/pf-server/src/router.rs` (startup banner), `crates/photofinder/src/main.rs` (clap `about`)
- Modify (placeholders so the workspace builds): `crates/pf-server/src/admin/events.rs`, `web/admin/src/mock.ts`

**Interfaces:** Produces the DTOs and Brand blocks of **Shared contract**.

- [ ] **Step 1: Write the failing tests** in `crates/pf-core/tests/contract.rs`:

```rust
#[test]
fn exclusion_contract_json() {
    assert_eq!(json(&PhotoFilter::Excluded), json!("excluded"));
    let r: ExclusionRequest = serde_json::from_str(r#"{"excluded":true,"photo_ids":[3,4]}"#).unwrap();
    assert_eq!((r.excluded, r.photo_ids, r.folder), (true, vec![3, 4], None));
    let r: ExclusionRequest = serde_json::from_str(r#"{"excluded":false,"folder":"family/day 2"}"#).unwrap();
    assert_eq!((r.photo_ids.len(), r.folder.as_deref()), (0, Some("family/day 2")));
    assert_eq!(
        json(&ExclusionResult { changed: 2, excluded_count: 5, cover_cleared: true }),
        json!({"changed":2,"excluded_count":5,"cover_cleared":true})
    );
}

#[test]
fn brand_is_the_same_in_rust_and_web() {
    assert_eq!(APP_NAME, "Keepsake");
    assert_eq!(APP_TAGLINE, "Wedding and engagement photos, shared so every guest gets their own.");
    let web = include_str!("../../../web/shared/src/brand.ts");
    assert!(web.contains(&format!("APP_NAME = '{APP_NAME}'")), "{web}");
    assert!(web.contains(&format!("APP_TAGLINE = '{APP_TAGLINE}'")), "{web}");
}
```

- [ ] **Step 2:** `cargo test -p pf-core --test contract`. Expected: does not compile (`PhotoFilter` not found).
- [ ] **Step 3: Add the DTOs** to `api.rs` exactly as in **Shared contract** (admin section; `ExclusionRequest::photo_ids` uses the same `#[ts(type = "Array<number>")]` as `PhotoIds::ids`). Add `APP_NAME` and `APP_TAGLINE` to `config.rs`.
- [ ] **Step 4: Web brand.** `web/shared/src/brand.ts` exports `APP_NAME` and `APP_TAGLINE` (single-quoted, same values). In `index.ts` add `export * from './brand';` and `export type *` lines for `PhotoFilter`, `PhotoFolder`, `ExclusionRequest`, `ExclusionResult`.
- [ ] **Step 5: Use the constant in Rust.** `router.rs` banner: `println!("{} {}", pf_core::config::APP_NAME, env!("CARGO_PKG_VERSION"));`. `main.rs`: `about = pf_core::config::APP_TAGLINE` (keep `name = "photofinder"`).
- [ ] **Step 6: Placeholders.** In `admin/events.rs` set `excluded_count: 0` in `to_admin` and `excluded: false` in `photos` (Task 6 replaces both). In `web/admin/src/mock.ts` add `excluded_count: 0` to every `EventAdmin` literal and `excluded: false` to `photo()`.
- [ ] **Step 7: Verify.** `cargo test -p pf-core` (passes and rewrites `web/shared/src/generated`), `cargo check --workspace --all-targets`, `npm --prefix web run build`, `npm --prefix web test`. Expected: all pass; `git status` shows new `PhotoFilter.ts`, `PhotoFolder.ts`, `ExclusionRequest.ts`, `ExclusionResult.ts` and changed `EventAdmin.ts`, `AdminPhoto.ts`.
- [ ] **Step 8: Commit.** `git add crates/pf-core crates/pf-server/src/router.rs crates/pf-server/src/admin/events.rs crates/photofinder/src/main.rs web/shared web/admin/src/mock.ts; git commit -m "feat(core): exclusion DTOs and the Keepsake brand constant"`

---

# Wave 1 (parallel)

### Task 2: Data layer — exclusion table, shared queries, search filter

**Files:**
- Create: `crates/pf-store/migrations/003_photo_exclusions.sql`
- Modify: `crates/pf-store/src/lib.rs` (register the migration, one upgrade test), `src/rows.rs`, `src/photos.rs`, `src/events.rs`
- Modify: `crates/pf-search/src/index.rs`
- Test: `crates/pf-store/tests/store.rs`, `crates/pf-search/tests/search.rs`

**Interfaces:**
- Consumes: `pf_core::api::PhotoFilter` (Task 1).
- Produces: the Store and Search blocks of **Shared contract**.

- [ ] **Step 1: Write the failing store tests** (append to `tests/store.rs`; `store()`, `new_event`, `add_photo(&s, event, rel_path, faces)` already exist). `ex(&s, ev, &[ids])` below means `s.set_photos_excluded(ev, ids, true, 1).unwrap()`.

```rust
#[test]
fn excluded_photo_leaves_every_shared_query() {
    let s = store();
    let ev = s.create_event(new_event("a", 1)).unwrap().id;
    let ids: Vec<_> = ["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg"].iter().map(|p| add_photo(&s, ev, p, 1)).collect();
    assert_eq!(ex(&s, ev, &[ids[1]]), ExclusionChange { changed: 1, cover_cleared: false });
    assert_eq!(s.get_shared_photo(ev, ids[1]).unwrap(), None);
    assert!(s.get_photo(ev, ids[1]).unwrap().unwrap().excluded);            // the owner still sees it
    let (p1, p2) = (s.list_shared_photos(ev, 0, 2).unwrap(), s.list_shared_photos(ev, 2, 2).unwrap());
    let paged: Vec<_> = p1.iter().chain(&p2).map(|p| p.id).collect();
    assert_eq!(paged, [ids[0], ids[2], ids[3], ids[4]]);                    // no gap, no repeat
    assert_eq!(s.list_shared_photo_ids(ev).unwrap(), paged);
    assert_eq!(s.count_shared_photos(ev).unwrap(), 4);
    assert_eq!(s.get_shared_photos_by_ids(ev, &[ids[4], ids[1], ids[0]]).unwrap().iter().map(|p| p.id).collect::<Vec<_>>(), [ids[4], ids[0]]);
    assert_eq!(s.list_excluded_photo_ids(ev).unwrap(), HashSet::from([ids[1]]));
    let c = s.event_counts(ev).unwrap();
    assert_eq!((c.photos, c.excluded), (5, 1));
    // Re-sharing restores it; repeating a change is a no-op.
    assert_eq!(s.set_photos_excluded(ev, &[ids[1]], false, 2).unwrap().changed, 1);
    assert_eq!(s.set_photos_excluded(ev, &[ids[1]], false, 2).unwrap().changed, 0);
    assert_eq!(s.count_shared_photos(ev).unwrap(), 5);
}

#[test]
fn exclusion_survives_replace_and_delete_readd() {
    let s = store();
    let ev = s.create_event(new_event("a", 1)).unwrap().id;
    let old = add_photo(&s, ev, "sub/a.jpg", 1);
    ex(&s, ev, &[old]);
    let replaced = add_photo(&s, ev, "sub/a.jpg", 2);                       // changed file: same path, new id
    assert_ne!(replaced, old);
    assert_eq!(s.get_shared_photo(ev, replaced).unwrap(), None);
    s.delete_photos(&[replaced]).unwrap();                                  // file removed ...
    let back = add_photo(&s, ev, "sub/a.jpg", 1);                           // ... and put back
    assert_eq!(s.get_shared_photo(ev, back).unwrap(), None);
    assert_eq!(s.event_counts(ev).unwrap().excluded, 1);
}

#[test]
fn cover_and_exclusion_never_overlap() {
    let s = store();
    let ev = s.create_event(new_event("a", 1)).unwrap().id;
    let (a, b) = (add_photo(&s, ev, "a.jpg", 0), add_photo(&s, ev, "b.jpg", 0));
    s.update_event(ev, EventUpdate { cover_photo_id: Some(Some(a)), ..Default::default() }).unwrap();
    assert_eq!(ex(&s, ev, &[a, b]), ExclusionChange { changed: 2, cover_cleared: true });
    assert_eq!(s.get_event(ev).unwrap().unwrap().cover_photo_id, None);
    let err = s.update_event(ev, EventUpdate { cover_photo_id: Some(Some(b)), ..Default::default() }).unwrap_err();
    assert!(matches!(err, pf_core::Error::Invalid(ref c) if c == "cover_excluded"));
    assert_eq!(s.get_event(ev).unwrap().unwrap().cover_photo_id, None);
}

#[test]
fn folder_exclusion_matches_only_that_folder() {
    let s = store();
    let ev = s.create_event(new_event("a", 1)).unwrap().id;
    for p in ["fam/a.jpg", "fam/day 2/b.jpg", "family/c.jpg", "fam%/d.jpg", "fa_/e.jpg", "fam", "x.jpg"] { add_photo(&s, ev, p, 0); }
    assert_eq!(s.set_folder_excluded(ev, "fa_", true, 1).unwrap().changed, 1);        // `_` is not a wildcard
    assert_eq!(s.set_folder_excluded(ev, "fam%", true, 1).unwrap().changed, 1);       // nor is `%`
    assert_eq!(s.set_folder_excluded(ev, "fam", true, 1).unwrap().changed, 2);        // not `family/`, not the file `fam`
    let shared: Vec<_> = s.list_shared_photos(ev, 0, 50).unwrap().into_iter().map(|p| p.rel_path).collect();
    assert_eq!(shared, ["fam", "family/c.jpg", "x.jpg"]);
    assert_eq!(s.set_folder_excluded(ev, "fam", false, 2).unwrap().changed, 2);
    assert_eq!(s.count_shared_photos(ev).unwrap(), 5);
}

#[test]
fn folders_filters_and_rev() {
    let s = store();
    let (ev, other) = (s.create_event(new_event("a", 1)).unwrap().id, s.create_event(new_event("b", 2)).unwrap().id);
    let ids: Vec<_> = ["a/1.jpg", "a/b/2.jpg", "a/b/3.jpg", "z.jpg"].iter().map(|p| add_photo(&s, ev, p, 0)).collect();
    let foreign = add_photo(&s, other, "a/1.jpg", 0);
    assert_eq!(s.exclusion_rev(ev).unwrap(), 0);
    assert_eq!(s.set_photos_excluded(ev, &[foreign, 999], true, 1).unwrap().changed, 0);   // not this event's photos
    assert_eq!(s.exclusion_rev(ev).unwrap(), 0);                                         // nothing changed, no bump
    ex(&s, ev, &[ids[1]]);
    assert_eq!(s.exclusion_rev(ev).unwrap(), 1);
    assert_eq!(s.get_shared_photo(other, foreign).unwrap().map(|p| p.id), Some(foreign)); // same path, other event
    assert_eq!(s.list_photo_folders(ev).unwrap(), [
        FolderCount { path: "a".into(), photos: 3, excluded: 1 },
        FolderCount { path: "a/b".into(), photos: 2, excluded: 1 },
    ]);
    let paths = |f, folder| s.list_photos_filtered(ev, f, folder, 0, 50).unwrap().into_iter().map(|p| p.rel_path).collect::<Vec<_>>();
    assert_eq!(paths(PhotoFilter::Excluded, None), ["a/b/2.jpg"]);
    assert_eq!(paths(PhotoFilter::Shared, Some("a")), ["a/1.jpg", "a/b/3.jpg"]);
    assert_eq!(paths(PhotoFilter::All, Some("a/b")), ["a/b/2.jpg", "a/b/3.jpg"]);
    assert_eq!(s.count_photos_filtered(ev, PhotoFilter::Shared, None).unwrap(), 3);
}

#[test]
fn exclusions_survive_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pf.db");
    let (ev, id) = {
        let s = Store::open(&path).unwrap();
        let ev = s.create_event(new_event("a", 1)).unwrap().id;
        let id = add_photo(&s, ev, "a.jpg", 1);
        ex(&s, ev, &[id]);
        (ev, id)
    };
    let s = Store::open(&path).unwrap();
    assert_eq!(s.get_shared_photo(ev, id).unwrap(), None);
    assert_eq!(s.exclusion_rev(ev).unwrap(), 1);
}
```

Also extend the existing `delete_event_leaves_no_rows`: exclude `a.jpg` before the delete and add `"photo_exclusions"` to the tables it expects to be empty.

In `src/lib.rs` tests add `v2_database_gains_exclusions`: build a connection with `MIGRATIONS[0]` and `MIGRATIONS[1]`, `user_version = 2`, one event and one photo; `Store::init(conn)`; assert `user_version == 3`, the event and photo rows remain, `exclusion_rev == 0`, and the next inserted photo id is `previous + 1` (no sequence reseed on this path).

- [ ] **Step 2:** `cargo test -p pf-store`. Expected: does not compile (`set_photos_excluded` not found).
- [ ] **Step 3: Migration and rows.** Add `003_photo_exclusions.sql` (SQL in **Shared contract**) to `MIGRATIONS`. Add the fields and structs to `rows.rs` (`ExclusionChange`: `Clone, Copy, Debug, PartialEq, Eq`; `FolderCount`: `Clone, Debug, PartialEq, Eq`).
- [ ] **Step 4: Queries.** Implement the Store block. Rules the signatures do not settle:
  - `PHOTO_COLS` gains an `EXISTS(SELECT 1 FROM photo_exclusions x WHERE x.event_id = photos.event_id AND x.rel_path = photos.rel_path)` column, so every existing photo query fills `excluded`.
  - Folder match: `substr(rel_path, 1, length(?f) + 1) = ?f || '/'`. Never `LIKE`.
  - `set_photos_excluded` / `set_folder_excluded`: one transaction. `changed` = exclusion rows actually inserted (`INSERT OR IGNORE`) or deleted. Ids that are not photos of `event` are ignored. Un-excluding a folder deletes exclusion rows by path prefix (also rows whose photo is currently not indexed). After excluding, `UPDATE events SET cover_photo_id = NULL` when the cover is now an excluded photo (`cover_cleared` = that update touched a row). When `changed > 0`, `exclusion_rev = exclusion_rev + 1`.
  - `list_photo_folders`: read `(rel_path, excluded)` for the event and aggregate in Rust over every ancestor folder of each path (counts are recursive); photos in the root add no entry.
  - `event_counts.excluded` counts photos that have an exclusion row (not orphan exclusion rows).
  - `update_event`: the cover check from **Shared contract**, inside its transaction.
- [ ] **Step 5:** `cargo test -p pf-store`. Expected: PASS, including the existing `upgrade_keeps_rows_and_does_not_reuse_freed_ids`.
- [ ] **Step 6: Write the failing search tests** (append to `crates/pf-search/tests/search.rs`, using its `u`, `at_cos`, `ids` helpers):

```rust
#[test]
fn excluded_photos_never_match() {
    let index = EventIndex::from_faces([(1, 10, u(0)), (2, 11, u(0)), (3, 12, u(1))]);
    assert_eq!(ids(&index.search_expanded_excluding(&u(0), 0.5, &HashSet::from([11]))), [10]);
    assert_eq!(index.search_expanded_excluding(&u(0), 0.5, &HashSet::new()), index.search_expanded(&u(0), 0.5));
}

#[test]
fn excluded_faces_do_not_feed_expansion() {
    let s = u(0);
    let a = mix(0.8, &u(0), 0.6, &u(1));     // photo 10: confident match, drives the expansion
    let b = mix(0.3, &u(0), 0.954, &u(1));   // photo 20: reached only through the expanded query
    let idx = EventIndex::from_faces([(1, 10, a), (2, 20, b)]);
    assert_eq!(ids(&idx.search_expanded(&s, 0.40)), [10, 20]);
    assert!(idx.search_expanded_excluding(&s, 0.40, &HashSet::from([10])).is_empty());
    assert_eq!(ids(&idx.search_expanded_excluding(&s, 0.40, &HashSet::from([20]))), [10]);
}
```

- [ ] **Step 7: Implement `search_expanded_excluding`** in `index.rs`: faces whose photo is in `excluded` are skipped both when collecting matches and when choosing expansion faces. `search_expanded` keeps its signature (it may delegate with an empty set). The existing `sixty_thousand_faces_under_50_ms` test must still pass.
- [ ] **Step 8:** `cargo test -p pf-store -p pf-search; cargo clippy -p pf-store -p pf-search --all-targets -- -D warnings`. Expected: PASS, no warnings.
- [ ] **Step 9: Commit.** `git add crates/pf-store crates/pf-search; git commit -m "feat(store,search): photo exclusions keyed on path; shared-only queries"`

### Task 3: Guest web — drop withdrawn photos live; landing copy

**Files:**
- Modify: `web/guest/src/api.ts`, `src/app.tsx`, `src/screens/Gallery.tsx`, `src/screens/Landing.tsx`, `src/lib/selection.ts`, `src/mock.ts`
- Test: `web/guest/src/app.test.tsx`, `src/api.test.ts`, `src/lib/selection.test.ts`

**Interfaces:**
- Consumes: header `X-Exclusion-Rev` on `POST /heartbeat` (Task 5 sends it; until then it is absent and nothing happens). `GET /photo-ids` (existing).
- Produces: `GuestApi.heartbeat(page): Promise<number | null>` (the header as a number, `null` when absent or not a number); `Gallery` prop `photosRev: number | null`; `Selection.keepOnly(ids: Iterable<number>): Selection`.

- [ ] **Step 1: Write the failing tests.**
  - `api.test.ts` — `heartbeat returns X-Exclusion-Rev as a number`: a stubbed `fetch` answering 204 with the header `7` gives `7`; without the header gives `null`.
  - `selection.test.ts` — `keepOnly drops ids that are gone`: `new Selection().selectAll([1,2,3]).keepOnly([3,1,9]).ids` equals `[1,3]`.
  - `app.test.tsx`, new `describe('photos withdrawn by the owner')`, signed-in guest with a selfie, `photos` returning ids 1–5 (`total: 5`, `next_offset: null`), `heartbeat` mock returning `1` on the first call and `2` afterwards, fake timers:
    - `removes a photo the owner stopped sharing, without a reload`: `photoIds` resolves `{ ids: [1,2,4,5] }`. After advancing `HEARTBEAT_MS`: 4 tiles, no `[data-photo-id="3"]`, `photo-count` reads `4 photos`, `photos` was called exactly once.
    - `follows or closes the viewer`: open the tile of photo 4 (viewer shows `4 of 5`); after the same change it shows `3 of 4`. In a second run open photo 3: after the change the viewer is closed.
    - `starts over when photos come back`: `photoIds` resolves `{ ids: [1,9,2,3,4,5] }`; `photos` is called a second time with `offset: 0`.
    - `ignores the first revision it sees`: `heartbeat` always returns `1`; `photoIds` is never called.
  - `app.test.tsx` landing: the tagline reads `See the photos from the celebration. Yours are picked out for you.`
- [ ] **Step 2:** `npm --prefix web run test -w guest`. Expected: the new tests FAIL.
- [ ] **Step 3: `api.ts`** — `heartbeat` reads the header from the response. `mock.ts` heartbeat resolves `null`.
- [ ] **Step 4: `app.tsx`** — keep `photosRev` state; each beat with a non-null value sets it; pass it to `Gallery`.
- [ ] **Step 5: `Gallery.tsx`** — remember the first non-null `photosRev` as the baseline; when a later value differs, sync once the list is loaded:
  1. `ids = (await api.photoIds(scope, adjust)).ids`; drop the answer if scope or adjust changed meanwhile; errors go through `recover` and are otherwise ignored.
  2. `kept` = loaded items whose id is in `ids`.
  3. If `kept` is exactly the first `kept.length` entries of `ids` in order: set `items = kept`, `total = ids.length`, `next = kept.length < ids.length ? kept.length : null`. Otherwise `fetchPage(0)`.
  4. The viewer follows its photo by id to the new index, or closes if that photo is gone. `selection = selection.keepOnly(ids)`.
- [ ] **Step 6: `Landing.tsx`** — tagline `See the photos from the celebration. Yours are picked out for you.` No other guest copy changes.
- [ ] **Step 7:** `npm --prefix web run test -w guest; npm --prefix web run build -w guest`. Expected: PASS.
- [ ] **Step 8: Commit.** `git add web/guest; git commit -m "feat(guest): drop photos the owner stopped sharing; celebration-first landing copy"`

### Task 4: Admin web — Photos tab, shared-only cover picker, Keepsake copy

**Files:**
- Create: `web/admin/src/components/PhotosPanel.tsx`
- Modify: `web/admin/src/api.ts`, `src/mock.ts`, `src/screens/EventDetail.tsx`, `src/components/CoverPicker.tsx`, `src/styles.css`, `src/main.tsx`, `index.html`, `src/lib/invite.ts`, and every file under `web/admin/src` that contains the literal `PhotoFinder` (`app.tsx`, `screens/Auth.tsx`, `screens/Settings.tsx`, `screens/Events.tsx`, `components/IndexPanel.tsx`, `components/SharePanel.tsx`, `components/ModelsBanner.tsx`)
- Test: `web/admin/src/app.test.tsx`, `src/lib/invite.test.ts`

**Interfaces:**
- Consumes: Task 1 types and `APP_NAME` / `APP_TAGLINE` from `@photofinder/shared`; the HTTP additions in **Shared contract** (built against the mock; Task 6 serves them).
- Produces (`AdminApi`):
  - `eventPhotos(id: number, q?: { offset?: number; limit?: number; filter?: PhotoFilter; folder?: string }): Promise<AdminPhotoPage>` (replaces the positional form)
  - `photoFolders(id: number): Promise<PhotoFolder[]>`
  - `setExclusion(id: number, body: ExclusionRequest): Promise<ExclusionResult>`
- Produces (test ids used by Task 7): `tab-photos`, `photos-summary`, `photos-filter` (select: `all` / `shared` / `excluded`), `photos-folder` (select; `''` = every folder), `photos-folder-exclude`, `photos-folder-include`, `admin-photo` (tile, with `data-photo-id` and `data-excluded="true|false"`), `photo-toggle` (button inside a tile), `photos-select-page`, `photos-clear`, `photos-exclude-selected`, `photos-include-selected`, `photos-prev`, `photos-next`, `photos-status`.

- [ ] **Step 1: Mock first.** `mock.ts` implements the three methods with an in-memory excluded set per event: `filter` and `folder` honoured, `total` of the filtered set, `setExclusion` returning real `changed` / `excluded_count` / `cover_cleared` and clearing the mock event's cover. Give the first 20 mock photos of event 1 the path `family/IMG_10xx.jpg` so a folder exists.
- [ ] **Step 2: Write the failing tests** in `app.test.tsx`, new `describe('photos')` (open event 1, click `tab-photos`):
  - `marks photos that are not shared and toggles one`: click `photo-toggle` in the first tile → `setExclusion(1, { excluded: true, photo_ids: [<id>], folder: null })`; the tile has `data-excluded="true"` and shows "Not shared"; `photos-summary` reads `300 photos · 1 not shared`. Click again → `excluded: false`, summary `300 photos`.
  - `excludes a selection made with a shift-click range`: click tile 2, shift-click tile 5 → `photos-exclude-selected` reads `Don't share selected (4)`; clicking it sends those 4 ids in page order and clears the selection.
  - `select all on page, then share again`: with three photos already not shared, choose `excluded` in `photos-filter` (3 tiles), `photos-select-page`, `photos-include-selected` → one call with those three ids and `excluded: false`; the grid then shows "Every photo is shared with guests."
  - `filters by folder and excludes the folder`: choose `family` in `photos-folder` → `eventPhotos` called with `folder: 'family'`; `photos-folder-exclude` → `setExclusion(1, { excluded: true, photo_ids: [], folder: 'family' })`; `photos-status` reads `20 photos are no longer shared.`
  - `says when the cover was withdrawn`: with the mock cover among the excluded photos, `photos-status` ends with `The cover photo was one of them, so this event has no cover now.`
  - `cover picker offers only shared photos`: the Settings tab's picker calls `eventPhotos` with `filter: 'shared'`.
  - `uses the product name from one place`: the top bar brand and the login card show `Keepsake`; `document.title` is `Keepsake dashboard`.
  - `invite.test.ts`: `inviteMessage('Asha & Rohan', 'https://x/e/a/')` is `The photos from Asha & Rohan are ready. Open https://x/e/a/ to see them. A quick selfie picks out the ones you're in.`; with password `rose`: `The photos from Asha & Rohan are ready. Open https://x/e/a/ and enter the password rose to see them. A quick selfie picks out the ones you're in.`
- [ ] **Step 3:** `npm --prefix web run test -w admin`. Expected: the new tests FAIL.
- [ ] **Step 4: `api.ts`** — the three methods (`GET …/photos` with `query({ offset, limit, filter, folder })`, `GET …/photo-folders`, `POST …/photos/exclusion`). Update `CoverPicker` to `api.eventPhotos(event.id, { offset, limit: PAGE, filter: 'shared' })`.
- [ ] **Step 5: `PhotosPanel`** (`{ event: EventAdmin; onChange: () => void }`), wired into `EventDetail` as the tab **Photos** between Indexing and Sharing (`onChange` reloads the event):
  - Header: `photos-summary` = `<n> photos` plus ` · <m> not shared` when `m > 0`; one helper line: `Photos marked "Not shared" are never shown to guests: not in their own photos, not in All photos, not in downloads.`
  - Controls: `photos-filter` (All photos / Shared with guests / Not shared), `photos-folder` (Every folder, then each `PhotoFolder` as `<path> (<photo_count>, <excluded_count> not shared)`), pager (60 per page, same look as the cover picker).
  - With a folder chosen: `photos-folder-exclude` "Don't share this folder" and `photos-folder-include` "Share this folder again", and the note `Photos added to this folder later are shared until you mark them.`
  - Grid: clicking a tile toggles its selection; shift-click selects the range from the last clicked tile on the page; `photo-toggle` on each tile flips that one photo without touching the selection; it sits in a corner of the tile, never over its centre (Task 7 clicks tile centres to select). Not-shared tiles are dimmed with a "Not shared" badge. Each tile's `title` is its `rel_path`.
  - Selection bar (only with a selection): `<n> selected`, `photos-exclude-selected` "Don't share selected (n)", `photos-include-selected` "Share selected again (n)", `photos-clear`. `photos-select-page` "Select all on this page" is always shown. Selection is cleared on page, filter or folder change.
  - After any change: reload the page and the folders, call `onChange`, and set `photos-status` (`role="status"`): `<n> photo(s) are no longer shared.` / `<n> photo(s) are shared again.` / `Nothing changed.`, plus the cover sentence when `cover_cleared`.
  - Empty states: no photos → `Index the photos first.`; filter `excluded` with none → `Every photo is shared with guests.`
  - `EventDetail` subtitle appends ` · <m> not shared` when `excluded_count > 0`.
- [ ] **Step 6: Copy.** Replace every literal `PhotoFinder` in `web/admin/src` with `APP_NAME` (also the fake path in `mock.ts`). `index.html` title becomes `Dashboard`; `main.tsx` sets `document.title = \`${APP_NAME} dashboard\``. Exact new strings:

| Where | New text |
|---|---|
| `Auth.tsx`, under the brand on first-run setup | `{APP_TAGLINE}` |
| `Events.tsx` page sub-heading | `One event per celebration. Each has its own photo folder, guest password and link.` |
| `IndexPanel.tsx` heading | `Get the photos ready for guests` |
| `IndexPanel.tsx` paragraph | `{APP_NAME} reads every photo in <folder> once, so it can show each guest the photos they're in. Photos reach guests as soon as they're done.` |
| `IndexPanel.tsx` `statusLine` default | `Not indexed yet. Start indexing to get the photos ready for guests.` |
| `lib/invite.ts` | the two messages in Step 2 |

  Button labels and test ids elsewhere stay as they are.
- [ ] **Step 7:** `npm --prefix web run test -w admin; npm --prefix web run build -w admin`. Expected: PASS. Then `grep -rn "PhotoFinder\|SelfieSift\|'Keepsake'" web/admin/src web/admin/index.html web/guest/src web/guest/index.html` prints nothing outside test files.
- [ ] **Step 8: Commit.** `git add web/admin; git commit -m "feat(admin): Photos tab to choose what guests see; Keepsake copy"`

---

# Wave 2 (parallel)

### Task 5: Guest API — never serve an excluded photo

**Files:**
- Modify: `crates/pf-server/src/guest/mod.rs`, `photos.rs`, `images.rs`, `event.rs`, `zip.rs`, `heartbeat.rs`
- Create: `crates/pf-server/src/guest/tests/exclusion.rs` (declared with `mod exclusion;` at the end of `guest/tests.rs`; it starts with `use super::*;`)

**Interfaces:**
- Consumes: the Store and Search blocks of **Shared contract** (Task 2).
- Produces: R1.1 and R1.2 on every guest route; `POST /heartbeat` → 204 + `X-Exclusion-Rev`.

- [ ] **Step 1: Write the failing tests** in `guest/tests/exclusion.rs`. Fixture reminder: event `alpha` holds `r1` RED|RED, `r2` RED|RED, `rg` RED|GREEN, `g1`, `k`. Helper: `fn exclude(fx: &Fx, rels: &[&str], on: bool)` calls `set_photos_excluded(fx.a.id, &ids, on, 0)`.

```rust
#[tokio::test]
async fn excluded_photo_answers_like_an_unknown_id_on_every_route() {
    for allow_all in [true, false] {
        let fx = fixture().await;
        fx.update(&fx.a, EventUpdate { allow_all_photos: Some(allow_all), ..Default::default() });
        let cookie = fx.cookie(&fx.a, "Ann").await;
        selfie(&fx.app, &cookie, RED, RED).await;                 // r1, r2, rg enter Ann's allowed set
        let (r1, r2) = (fx.id(&fx.a, "r1.png"), fx.id(&fx.a, "r2.png"));
        exclude(&fx, &["r2.png"], true);
        for route in ["thumb", "preview", "download"] {
            let gone = get(&fx.app.public, &format!("/e/alpha/api/photos/{r2}/{route}"), Some(&cookie)).await;
            let never = get(&fx.app.public, &format!("/e/alpha/api/photos/999999/{route}"), Some(&cookie)).await;
            assert_eq!((gone.status(), never.status()), (StatusCode::NOT_FOUND, StatusCode::NOT_FOUND), "{route}");
            assert_eq!(body_json(gone).await, body_json(never).await, "{route}");
        }
        let zip = post_zip(&fx.app.public, "alpha", Some(&cookie), &format!("{r2},{r1}")).await;
        assert_eq!(names(&unzip(&body_bytes(zip).await)), ["r1.png"]);   // no entry and no MISSING.txt
        assert!(fx.log(&fx.a).iter().all(|l| l.detail["photo_id"] != r2));   // nothing logged as viewed or downloaded
    }
}

#[tokio::test]
async fn excluded_photo_leaves_all_photos() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Ann").await;
    exclude(&fx, &["r2.png"], true);
    let (p1, p2) = (page(&fx.app, &cookie, "scope=all&limit=2").await, page(&fx.app, &cookie, "scope=all&limit=2&offset=2").await);
    assert_eq!((p1.total, p1.next_offset, p2.next_offset), (4, Some(2), None));
    let listed: HashSet<i64> = p1.items.iter().chain(&p2.items).map(|p| p.id).collect();
    assert_eq!(listed, fx.ids(&fx.a, &["g1.png", "k.png", "r1.png", "rg.png"]));
    // GET /photo-ids?scope=all returns the same four ids.
}

#[tokio::test]
async fn excluded_photo_leaves_search_results_and_counts() {
    let fx = fixture().await;
    exclude(&fx, &["r2.png"], true);
    let cookie = fx.cookie(&fx.a, "Ann").await;
    assert_eq!(selfie(&fx.app, &cookie, RED, RED).await, SelfieStatus::Done { match_count: 2 });
    assert_eq!(mine(&fx.app, &cookie, 2).await, fx.ids(&fx.a, &["r1.png", "rg.png"]));   // loosest setting too
    // The `search` log row's detail is {"matches": 2}; GET /photo-ids?scope=mine has the same two ids.
}

#[tokio::test]
async fn exclusion_after_search_revokes_access() {
    let fx = fixture().await;
    fx.update(&fx.a, EventUpdate { allow_all_photos: Some(false), ..Default::default() });
    let cookie = fx.cookie(&fx.a, "Ann").await;
    selfie(&fx.app, &cookie, RED, RED).await;
    let r2 = fx.id(&fx.a, "r2.png");
    let thumb = format!("/e/alpha/api/photos/{r2}/thumb");
    let before = get(&fx.app.public, &thumb, Some(&cookie)).await;
    assert_eq!((before.status(), before.headers()[header::CACHE_CONTROL].to_str().unwrap()), (StatusCode::OK, IMMUTABLE));
    exclude(&fx, &["r2.png"], true);                                  // no new selfie, same allowed set
    assert_eq!(get(&fx.app.public, &thumb, Some(&cookie)).await.status(), StatusCode::NOT_FOUND);
    assert!(!mine(&fx.app, &cookie, 0).await.contains(&r2));
    exclude(&fx, &["r2.png"], false);                                 // re-sharing restores it everywhere
    assert_eq!(get(&fx.app.public, &thumb, Some(&cookie)).await.status(), StatusCode::OK);
    assert!(mine(&fx.app, &cookie, 0).await.contains(&r2));
}

#[tokio::test]
async fn excluding_the_cover_takes_it_off_the_landing_page() {
    let fx = fixture().await;
    let r1 = fx.id(&fx.a, "r1.png");
    fx.update(&fx.a, EventUpdate { cover_photo_id: Some(Some(r1)), ..Default::default() });
    assert_eq!(get(&fx.app.public, "/e/alpha/api/cover", None).await.status(), StatusCode::OK);
    exclude(&fx, &["r1.png"], true);
    assert_eq!(get(&fx.app.public, "/e/alpha/api/cover", None).await.status(), StatusCode::NOT_FOUND);
    let ev = body_json(get(&fx.app.public, "/e/alpha/api/event", None).await).await;
    assert_eq!(ev["has_cover"], false);
}

async fn rev(fx: &Fx, slug: &str, cookie: &str) -> String {
    let resp = post_json(&fx.app.public, &format!("/e/{slug}/api/heartbeat"), Some(cookie), json!({"page": "mine"})).await;
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    resp.headers()["x-exclusion-rev"].to_str().unwrap().to_string()
}

#[tokio::test]
async fn heartbeat_reports_the_exclusion_revision() {
    let fx = fixture().await;
    let (ann, bob) = (fx.cookie(&fx.a, "Ann").await, fx.cookie(&fx.b, "Bob").await);
    assert_eq!(rev(&fx, "alpha", &ann).await, "0");
    exclude(&fx, &["r2.png"], true);
    assert_eq!(rev(&fx, "alpha", &ann).await, "1");
    assert_eq!(rev(&fx, "beta", &bob).await, "0");
}

#[test]
fn guest_code_uses_only_shared_photo_queries() {
    for (file, src) in [("mod.rs", include_str!("../mod.rs")), ("photos.rs", include_str!("../photos.rs")),
        ("images.rs", include_str!("../images.rs")), ("event.rs", include_str!("../event.rs")), ("zip.rs", include_str!("../zip.rs"))] {
        for banned in [".get_photo(", ".get_photos_by_ids(", ".list_photos(", ".list_photo_ids(", ".event_counts(", ".search_expanded(", ".search("] {
            assert!(!src.contains(banned), "{file} calls {banned} which can return photos that are not shared");
        }
    }
}
```

  And in `zip.rs`'s own test module, `zip_skips_photos_excluded_mid_download`: run `produce` over three small files with a share check that answers "no" for the second item; the archive holds entries 1 and 3 and no `MISSING.txt`.

- [ ] **Step 2:** `cargo test -p pf-server guest::`. Expected: the new tests FAIL (`guest_code_uses_only_shared_photo_queries` names `.get_photo(`).
- [ ] **Step 3: Search.** `refresh_matches` loads `state.store.list_excluded_photo_ids(event.id)?` and uses `search_expanded_excluding` for both the loosest and the requested threshold, so the allowed set and the match count never contain an excluded photo.
- [ ] **Step 4: Single photos.** `accessible_photo` uses `get_shared_photo`. `event::cover` uses `get_shared_photo`.
- [ ] **Step 5: Lists.** `photos.rs`: `Scope::All` uses `list_shared_photos` + `count_shared_photos`; `Scope::Mine` rows come from `get_shared_photos_by_ids`; `photo_ids` for `All` uses `list_shared_photo_ids`.
- [ ] **Step 6: Zip.** `start` resolves the request with `get_shared_photos_by_ids` (it already drops unknown and foreign ids, so the `known` set goes). `Item` carries its photo id; `produce` takes a share check (`Fn(PhotoId) -> impl Future<Output = bool>`, in production `get_shared_photo(..).is_some()` through `db`) and asks it before opening each item; a "no" skips the item without a `MISSING.txt` line.
- [ ] **Step 7: Heartbeat.** Return 204 with `x-exclusion-rev` set to `store.exclusion_rev(event)`, read in the same `db` closure as `touch_guest`. Update the `IMMUTABLE` comment in `mod.rs` to state the cache decision from **Decisions**.
- [ ] **Step 8:** `cargo test -p pf-server guest::; cargo clippy -p pf-server --all-targets -- -D warnings`. Expected: PASS (existing guest tests unchanged), no warnings.
- [ ] **Step 9: Commit.** `git add crates/pf-server/src/guest; git commit -m "feat(guest-api): excluded photos are never listed, matched or served"`

### Task 6: Admin API — browse, filter and set exclusions

**Files:**
- Create: `crates/pf-server/src/admin/exclusion.rs`
- Modify: `crates/pf-server/src/admin/mod.rs` (two routes), `admin/events.rs` (`to_admin`, `photos`, `patch`)
- Create: `crates/pf-server/src/admin/tests/exclusion.rs` (declared with `mod exclusion;` at the end of `admin/tests.rs`; starts with `use super::*;`)
- Modify: `crates/pf-server/src/admin/tests.rs` (`every_route_requires_admin_session` table)

**Interfaces:**
- Consumes: Store block (Task 2), DTOs (Task 1).
- Produces: the three admin rows and the `PATCH` rule in **Shared contract**; real `EventAdmin.excluded_count` and `AdminPhoto.excluded`.

- [ ] **Step 1: Write the failing tests** in `admin/tests/exclusion.rs` (helpers `api`, `expect_json`, `expect_error`, `photo`, `items_id`, `create_event`, `wait_index`, `new_folder` exist in `tests.rs`). Seed event Alpha with `a.png`, `b.png`, `sub dir/c.png`, `sub dir/deep/d.png`.
  - `exclude_and_share_again_by_id`: `POST /events/{id}/photos/exclusion {"excluded":true,"photo_ids":[a,b]}` → 200 `{"changed":2,"excluded_count":2,"cover_cleared":false}`. `GET /events/{id}/photos` → 4 items, `excluded` true for a and b, `total` 4. `?filter=excluded` → `total` 2; `?filter=shared` → `total` 2, items c and d. `GET /events/{id}` → `photo_count` 4, `excluded_count` 2. As a guest of Alpha on `app.public`: `GET /e/alpha/api/photos/{a}/thumb` → 404; the admin thumb route for `a` → 200. Posting `"excluded":false` for `[a]` → `changed` 1 and the guest thumb → 200.
  - `exclude_by_folder_and_list_folders`: `GET /events/{id}/photo-folders` → `[{"path":"sub dir","photo_count":2,"excluded_count":0},{"path":"sub dir/deep","photo_count":1,"excluded_count":0}]`. `POST … {"excluded":true,"folder":"sub dir"}` → `changed` 2. `GET …/photos?folder=sub%20dir&filter=excluded` → `total` 2.
  - `exclusion_request_is_validated`: each of these is 422 `invalid`: both `photo_ids` and `folder`; neither; 1001 ids; `folder` of `""`, `"/sub dir"`, `"sub dir/"`, `"a/../b"`, `"a\\b"`, `"."`. Ids of event Beta → 200 with `changed` 0 and Beta's photo still shared. Unknown event → 404 `not_found`. `GET …/photos?filter=nope` → 422 `invalid`.
  - `cover_rules`: `PATCH {"cover_photo_id": a}` then exclude `[a]` → `cover_cleared` true and `GET /events/{id}` has `cover_photo_id` null. `PATCH {"cover_photo_id": a}` while excluded → 422 `invalid`, message `That photo is not shared with guests. Share it again to use it as the cover.`
  - `exclusion_survives_rescan_of_a_changed_file`: create an event over a real folder with `a.png` and `b.png` (`create_event`, index start, `wait_index(.., "done")`); exclude `a.png`; rewrite `a.png` as a 320×200 image (different size); index start again and wait for `done`. Then `a.png` has a different id, `excluded` is true, `excluded_count` is 1, and a guest's `GET /photos?scope=all` lists only `b.png`.
  - In `tests.rs`, add `("GET", format!("/events/{id}/photo-folders"), None)` and `("POST", format!("/events/{id}/photos/exclusion"), Some(json!({"excluded": true, "photo_ids": [pid]})))` to the `every_route_requires_admin_session` table.
- [ ] **Step 2:** `cargo test -p pf-server admin::`. Expected: the new tests FAIL with 404 on the new routes.
- [ ] **Step 3: `exclusion.rs`** — handlers `folders` (`GET /events/{id}/photo-folders`) and `set` (`POST /events/{id}/photos/exclusion`), both taking `AdminSession` first, `load_event` for the 404, and `pub(crate) fn check_folder_param(&str) -> ApiResult<String>` for the folder rule in **Shared contract**. `const MAX_EXCLUSION_IDS: usize = 1000`. `set` returns `excluded_count` from `event_counts`. Register both routes in `mod.rs`.
- [ ] **Step 4: `events.rs`** — `PageQuery` gains `filter: Option<PhotoFilter>` and `folder: Option<String>` (validated with `check_folder_param`); `photos` uses `list_photos_filtered` + `count_photos_filtered` and fills `excluded`; `to_admin` fills `excluded_count`; `patch` refuses an excluded cover with the message above (the store's `cover_excluded` check stays as the atomic backstop).
- [ ] **Step 5:** `cargo test -p pf-server admin::; cargo clippy -p pf-server --all-targets -- -D warnings`. Expected: PASS, no warnings.
- [ ] **Step 6: Commit.** `git add crates/pf-server/src/admin; git commit -m "feat(admin-api): photo exclusions by id and by folder, filters, cover rules"`

---

# Wave 3 (parallel)

### Task 7: Browser end-to-end test and the smoke checklist

**Files:**
- Modify: `web/e2e/tests/smoke.spec.ts`, `docs/smoke-test.md`

**Interfaces:** Consumes the test ids of Task 4, the guest tile's `data-photo-id`, and the routes of Tasks 5 and 6.

- [ ] **Step 1: Add the e2e tests** to `smoke.spec.ts`, after `admin: downloads set to none hides guest download controls` and before `admin: revoke sends the guest back to the password page` (the guest is signed in with a selfie; everything is restored at the end so later tests see 293 shared photos).

```ts
test('admin: a photo marked not shared leaves the guest gallery and comes back', async () => {
  test.setTimeout(120_000);
  await guest.reload();
  await reloadsGrid(guest, { scope: 'all' }, () => guest.getByTestId('tab-all').click());
  const first = Number(await tiles(guest).first().getAttribute('data-photo-id'));
  const second = Number(await tiles(guest).nth(1).getAttribute('data-photo-id'));

  await admin.goto(eventUrl(eventId!));
  await admin.getByTestId('tab-photos').click();
  const photos = admin.getByTestId('admin-photo');
  // Both lists are ordered by path, so the first photo is the same one.
  await expect(photos.first()).toHaveAttribute('data-photo-id', String(first));
  await photos.first().getByTestId('photo-toggle').click();
  await expect(photos.first()).toHaveAttribute('data-excluded', 'true');
  await expect(admin.getByTestId('photos-summary')).toHaveText(`${PHOTO_TOTAL} photos · 1 not shared`);

  // No reload: the open guest page learns of it on its next heartbeat (15 s).
  await expect(guest.locator(`[data-testid="photo-tile"][data-photo-id="${first}"]`)).toHaveCount(0, { timeout: 25_000 });
  await expect(guest.getByTestId('photo-count')).toHaveText(`${PHOTO_TOTAL - 1} photos`);

  // By id, the server answers exactly as for a photo that never existed.
  const api = `/e/${SLUG}/api`;
  for (const route of ['thumb', 'preview', 'download']) {
    const gone = await guest.request.get(`${api}/photos/${first}/${route}`);
    const never = await guest.request.get(`${api}/photos/99999999/${route}`);
    expect(gone.status(), route).toBe(404);
    expect(await gone.text(), route).toBe(await never.text());
  }
  const zip = await guest.request.post(`${api}/zip`, { form: { ids: `${first},${second}` } });
  expect(centralRecords(await zip.body())).toBe(1);

  await guest.reload();
  await reloadsGrid(guest, { scope: 'all' }, () => guest.getByTestId('tab-all').click());
  await expect(guest.getByTestId('photo-count')).toHaveText(`${PHOTO_TOTAL - 1} photos`);

  // Bulk: tiles 2..4 by shift-click range, then the "Not shared" filter and share all again.
  await photos.nth(1).click();
  await photos.nth(3).click({ modifiers: ['Shift'] });
  await admin.getByTestId('photos-exclude-selected').click();
  await expect(admin.getByTestId('photos-summary')).toHaveText(`${PHOTO_TOTAL} photos · 4 not shared`);
  await admin.getByTestId('photos-filter').selectOption('excluded');
  await expect(photos).toHaveCount(4);
  await admin.getByTestId('photos-select-page').click();
  await admin.getByTestId('photos-include-selected').click();
  await expect(admin.getByTestId('photos-summary')).toHaveText(`${PHOTO_TOTAL} photos`);
  await guest.reload();
  await reloadsGrid(guest, { scope: 'all' }, () => guest.getByTestId('tab-all').click());
  await expect(guest.getByTestId('photo-count')).toHaveText(`${PHOTO_TOTAL} photos`);
});

test('admin: a photo marked not shared leaves the guest\'s own photos', async () => {
  await reloadsGrid(guest, { scope: 'mine', adjust: 0 }, () => guest.getByTestId('tab-mine').click());
  const before = await photoCount(guest);
  const mine = Number(await tiles(guest).first().getAttribute('data-photo-id'));
  const set = (excluded: boolean) =>
    admin.request.post(`/admin/api/events/${eventId}/photos/exclusion`, { data: { excluded, photo_ids: [mine], folder: null } });
  expect((await set(true)).ok()).toBe(true);
  await guest.reload();
  await gridSettled(guest);
  expect(await photoCount(guest)).toBe(before - 1);
  await expect(guest.locator(`[data-photo-id="${mine}"]`)).toHaveCount(0);
  expect((await set(false)).ok()).toBe(true);
  await guest.reload();
  await gridSettled(guest);
  expect(await photoCount(guest)).toBe(before);
});
```

- [ ] **Step 2: Run.** `pwsh scripts/build.ps1`, then `npm --prefix web/e2e test` (needs `PF_ASSETS_DIR`). Expected: every test passes, including the two new ones. If a selector or label differs from Task 4's list, fix the mismatch at its source.
- [ ] **Step 3: Extend `docs/smoke-test.md`.** Title becomes `# Keepsake smoke test`. In G1 the expected tagline becomes `"See the photos from the celebration. Yours are picked out for you."`. Insert this section between A8 and A9, and amend A13 as shown:

```markdown
## X. Choosing what guests see (guest window open on "All photos")
X1  Guest window: right-click the first photo in "All photos" and choose "Open image in new tab". Keep that tab (its address ends
    in /api/photos/<n>/thumb). Dashboard: Events → Sample Engagement → Photos tab. Expect: a grid of thumbnails, "293 photos",
    a filter ("All photos"), a folder list with `distractors (100, 0 not shared)` and `group (1, 0 not shared)`.
X2  Click the share toggle in the corner of the first thumbnail. Expect: it dims with a "Not shared" badge, the line reads
    "293 photos · 1 not shared", and "1 photo is no longer shared." Do NOT reload the guest window: within 20 s the first
    photo disappears from "All photos" and the count reads "292 photos".
X3  Reload the image tab from X1 with Ctrl+F5. Expect: `{"error":"not_found","message":"Not found.",...}`. Change the number in
    its address to 99999999: exactly the same text. (A plain F5 may show the copy the browser saved earlier; that is expected.)
X4  Dashboard: click the 2nd thumbnail, then Shift+click the 5th. Expect: "4 selected". Click "Don't share selected (4)".
    Expect: "293 photos · 5 not shared". Set the filter to "Not shared": exactly 5 thumbnails. Click "Select all on this page",
    then "Share selected again (5)". Expect: "Every photo is shared with guests." and "293 photos". Set the filter back to "All photos".
X5  Choose `distractors` in the folder list, click "Don't share this folder". Expect: "100 photos are no longer shared."
    Reload the guest window: "All photos" reads "193 photos". Guest: "Select" → "Select all" → "Download selected": the zip
    holds 193 files and none from `distractors/`.
X6  Guest: "Your photos" still reads 24 photos (Selfie 2's photos are not in `distractors`). Dashboard: set the folder list to
    "Every folder", page forward to a file named Serena_Williams_… (hover a thumbnail to read its name), toggle it to not shared.
    Reload the guest: "Your photos" reads 23. Toggle it back: 24 after a reload.
X7  Settings tab → Cover photo: the picker shows no photo from `distractors`. Pick any photo ("Cover set"). Photos tab: toggle
    that same photo to not shared. Expect: the status line ends "The cover photo was one of them, so this event has no cover now."
    Open the guest link in a second private window: no cover image above the event name. Toggle the photo back to shared.
X8  Leave `distractors` not shared for A13.
```

    A13, after "Start the app again…": add `Expect also: the Photos tab still reads "293 photos · 100 not shared". Click "Rescan folder" on the Indexing tab and wait for it to finish: still "100 not shared", and the guest's "All photos" still reads "193 photos". Then choose `distractors` and click "Share this folder again" ("293 photos").` The event-card line in A13 becomes `"293 photos · 357 faces · 2 guests"` unchanged.
- [ ] **Step 4: Dry-run X1–X8 and the amended A13** against `dist\photofinder-windows-x64` (`pwsh scripts/package.ps1` first) with a fresh `dist\smoke-data`; correct any label in the checklist that differs from the shipped UI.
- [ ] **Step 5: Commit.** `git add web/e2e/tests/smoke.spec.ts docs/smoke-test.md; git commit -m "test(e2e): excluded photos never reach a guest; smoke checklist for exclusions"`

### Task 8: README rewrite

**Files:**
- Modify: `README.md`

**Interfaces:** Consumes the shipped copy of Task 4 (tab and button labels).

- [ ] **Step 1: Rewrite the top of the file (everything above "## Quick start on Windows").** Banner block: `src="docs/images/keepsake-banner.png" alt="Keepsake"` if `git ls-files docs/images/keepsake-banner.png` prints the file, otherwise delete the block. New heading and lead:

```markdown
# Keepsake

Wedding and engagement photos, shared so every guest gets their own.

You point Keepsake at the folder of photos from your wedding or engagement on your own PC. It gives
you a link and a password to send to your guests. Each guest opens the link on their phone and gets
the photos they are in, picked out for them; they find them with one quick selfie. They can also
browse the whole album if you allow it, and download single photos or a zip.

You decide what is shared: mark any photo, or a whole folder, as "Not shared" and no guest can see
or download it.
```

  Keep the "I built it for my own engagement…" paragraph with the name changed. In the feature table, the **Guests** row leads with "Their own photos, picked out by a selfie", the **You** row adds "choose which photos are shared", and the **Faces** row is renamed **Matching**. Keep the note that the program files still use the working name `photofinder`, reworded: `The program file, Docker image and command names are still \`photofinder\`.`
- [ ] **Step 2: Add a section `## Choosing what guests see`** after "Before and on the day of the event": the Photos tab; toggling one photo; selecting several (shift-click for a range); the "Not shared" filter; "Don't share this folder" and the fact that photos added to that folder later are shared until marked; that the mark survives rescans and restarts and follows the file's path (a renamed or moved file is shared again); that a guest who already opened a photo may still have it on their phone.
- [ ] **Step 3: Sweep the rest.** Replace `SelfieSift` and the prose name `PhotoFinder` with `Keepsake`. Leave every literal file name, command, image name and env var (`photofinder.exe`, `photofinder eval`, `PHOTOFINDER_*`) as is. Add one checklist line to "Before and on the day of the event": `Go through the Photos tab and mark anything you don't want shared.`
- [ ] **Step 4: Verify.** `grep -n "SelfieSift\|selfie-sift" README.md` prints nothing; the banner path, if kept, names a tracked file; `grep -c "PhotoFinder" README.md` prints `0`; every heading listed in the old table of contents still exists; relative links resolve.
- [ ] **Step 5: Commit.** `git add README.md; git commit -m "docs: README for Keepsake, with choosing what guests see"`

---

## Requirement coverage

| Requirement | Tasks |
|---|---|
| R1.1 never reaches a guest (search, All photos, counts, pagination, viewer, download, zip, thumbs, direct id) | 2 (shared queries, search filter), 5 (every guest route + guard test), 7 |
| R1.2 stops being served after exclusion; caches | 5 (`exclusion_after_search_revokes_access`, zip re-check, heartbeat rev), 3 (open page), Decisions (browser cache, search index) |
| R1.3 dashboard grid, toggle, bulk, range, filter, folder | 4, 6 |
| R1.4 survives rescan and restart; re-sharing restores | 2 (`exclusion_survives_replace_and_delete_readd`, `exclusions_survive_reopen`), 6 (rescan test), 7 (A13) |
| R1.5 cover is never excluded | 2, 5, 6 |
| R1.6 access log | not built (no admin-action concept) |
| R2 Keepsake name in one constant per codebase; copy; invite; README | 1 (constants, CLI), 3 (guest landing), 4 (dashboard, invite, title), 7 (smoke text), 8 (README) |

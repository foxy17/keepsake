# Tunnel Request Budget Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A guest's phone holds one or two requests open through the Cloudflare quick tunnel instead of six to eight, images are about 30% smaller, and a new guest's first page load is under a third of today's bytes, so a burst of guests stays far below the tunnel's 200 in-flight cap and the home uplink.

**Architecture:** A new guest route `GET /e/{slug}/api/thumbs?ids=…` returns up to 50 thumbnails in one length-prefixed binary response, applying the same access rule as the single-thumbnail route. The guest page asks for exactly the thumbnails near the screen that it does not already hold, shows each one as its bytes arrive, and keeps them per image in the Cache API. The viewer stops prefetching in parallel, retries get jitter, and in "tunnel budget mode" the server turns image requests away early with `Retry-After` and allows one zip per guest. "Live now" shows the load. Thumbnails and previews are written with 4:2:0 chroma and optimised Huffman tables, the landing page gets a phone-sized cover, fonts are narrowed, and the selfie upload shrinks. A "Rebuild thumbnails" action regenerates an event's existing files in the background and bumps a per-event revision that is part of every image URL and cache key, so phones fetch the new files.

**Tech Stack:** Rust workspace (axum 0.8, tower-http, rusqlite), Preact + Vite + TypeScript + Vitest, Playwright. One new Rust dependency: `jpeg-encoder` 0.6 (pure Rust, licence `(MIT OR Apache-2.0) AND IJG`).

**Spec:** this document. Sections 1 to 3 are the analysis and design, section 4 the tasks, section 5 the measurements and risks. Background: `README.md` ("Sharing with the public link"), `docs/superpowers/specs/2026-12-06-selfie-photo-finder-design.md`, and the "HTTP API" table in `docs/superpowers/plans/2026-12-06-selfie-photo-finder.md`. Cloudflare's quick tunnel page states: "Each Quick Tunnel supports up to 200 in-flight requests. Additional requests return a `429` response." and "Quick Tunnels do not support Server-Sent Events (SSE)." It does not say how in-flight requests are counted.

## Decisions from the user (2026-12-07)

| Question | Decision |
|---|---|
| Batches at once per phone | Two. |
| Zip limits on the free link | One zip per guest. No limit on how many guests download at once. |
| Soft limit | 150, one constant (`TUNNEL_INFLIGHT_SOFT`), to be adjusted after the real-phone test. |
| Load in "Live now" | Yes: "37 of 200 requests". |
| Smaller cover for phones | Yes. |
| Lightweight pass | Yes. |
| Chroma subsampling | 4:2:0 for thumbnails, previews and the phone cover. The small quality loss is accepted for about 30% smaller files. |
| Existing events | A "Rebuild thumbnails" action in the dashboard. |
| `album-print.webp` | Left as it is. |
| Single-thumbnail route | Stays as the fallback. |
| Two existing assertions that test the one-request-per-thumbnail address | Accepted to change (Task 6). |

## Global Constraints

- Integration branch `feat/photofinder`. Never touch `docs/images/**`.
- A task edits only the files in its **Files** block. Only Task 10 changes `Cargo.toml`, `Cargo.lock` and a crate manifest. `package.json` and `package-lock.json` do not change.
- Decided, not open: thumbnail batching over plain short HTTP requests. No WebSockets, no Server-Sent Events, no service worker, no long polling.
- The batch carries only thumbnails the page needs now (the tiles within 300 px of the screen, as today). No look-ahead fill, no larger margin.
- Image quality: thumbnails, previews and the phone cover keep today's JPEG quality numbers and quantisation tables and change only to 4:2:0 chroma with optimised Huffman tables. Nothing else about any image changes. **Originals are never re-encoded**: single downloads and zips in "originals" mode, and the full-size JPEG copies of HEIC photos, are byte-for-byte what they are today. Downloads in "smaller copies" mode send the preview files, so those become the new previews.
- A batch never contains anything the single-thumbnail route would refuse. A refused id is reported as "absent", with one marker for every reason (unknown id, other event, not shared, outside the guest's allowed set, file missing).
- Guest code in `crates/pf-server/src/guest/**` reads photos only through the `*_shared_*` store methods (the test `guest_code_uses_only_shared_photo_queries` is extended to the new file).
- The batch route serves thumbnails only. Previews stay one request each, because each one writes a `view` row to the access log.
- Every existing test keeps passing unchanged, except the two places listed in Task 6.
- New request limits apply only in **tunnel budget mode**: the request arrived on the public listener (`Surface::Public`) while the built-in quick tunnel is `TunnelState::Running`. A named tunnel, a reverse proxy, the LAN and the test harness are not limited.
- Image URLs carry the event's derivative revision as `?v=<n>` only when it is above 0, so an event that was never rebuilt has exactly today's URLs.
- Commit messages carry no `Co-Authored-By` or "Generated with" lines. README and guest-facing text use plain sentences and no em dashes.

## Review Focus

Failure modes most likely to bite a guest or the owner, each pinned by a test in the task that owns the code.

1. **The host signs a guest out, or changes the password, while thumbnails are loading.** The batch answers 401 with the same code as every other route, the page goes to the sign-in form with the reason, and the thumbnails kept on the phone are deleted. (Task 1 `batch_requires_a_live_session`, Task 5 `a 401 from a batch signs the guest out and clears the cache`.)
2. **The owner stops sharing a photo whose thumbnail the phone already holds.** The server reports it absent exactly like an unknown id, the tile leaves within one heartbeat, and the stored copy is deleted. (Task 1 `refused_ids_are_absent_and_indistinguishable`, Task 5 `drops the stored thumbnail of a withdrawn photo`.)
3. **The connection drops in the middle of a batch.** Thumbnails already received stay on screen and only the rest are asked for again. (Task 3 `keeps what arrived before a dropped connection`.)
4. **The tunnel answers 429 to thirty phones at the same instant.** Retries are spread out by jitter, wait at least as long as `Retry-After` says, and do not stop while the tile is on screen. (Task 3 `backs off with jitter and honours Retry-After`, Task 4 `spreads retries of API reads`.)
5. **A browser without the Cache API.** The gallery works from memory, and the browser's own HTTP cache can still reuse a whole batch. (Task 3 `works without a persistent cache`.)
6. **A guest taps Download twice.** In tunnel budget mode the second zip is refused with a clear page. (Task 2 `second_zip_by_the_same_guest_is_refused`.)
7. **A photo is listed a moment before its thumbnail file is written.** The batch reports it absent, the page retries it after 1 s, 3 s and 8 s. (Task 1 `missing_file_is_absent`, Task 3 `retries an absent thumbnail a few times`.)
8. **Thirty new guests ask for the phone cover before it has been made.** One file is made, everyone gets the same bytes, and a cover photo the owner stopped sharing is never served in either size. (Task 9 `thirty_first_requests_make_one_file`, `phone_cover_follows_the_cover_rules`.)
9. **Guests are browsing while the owner rebuilds thumbnails.** Every image request is answered throughout with a complete old or new file, never a partial one. (Task 12 `files_are_always_complete_while_rebuilding`.)
10. **The owner clicks Rescan during a rebuild, or Rebuild during indexing.** The second action is refused with a clear message; neither job corrupts the other. (Task 12 `rebuild_and_indexing_exclude_each_other`.)
11. **A photo's file was moved, deleted or edited since it was indexed.** The rebuild leaves that photo's thumbnail and preview as they were and reports how many were skipped. (Task 12 `changed_or_missing_sources_are_skipped`.)
12. **A phone that already holds thumbnails opens the gallery after a rebuild.** It fetches the new files once and deletes the old stored copies. (Task 3 `a new revision opens a new cache and deletes the old one`, Task 5 `a rebuild makes the page fetch again`.)

---

## 1. How the guest app requests images today

Read from `web/guest/src` and `crates/pf-server/src/guest`.

- **Thumbnails** (`PhotoGrid.tsx`, `RetryImg.tsx`, `lib/loadQueue.ts`): one `<img>` per tile, `GET /photos/{id}/thumb`. A tile starts loading when it is within 300 px of the screen, through a queue of 6 at once per page (`THUMB_CONCURRENCY`). A failed load is retried after 1 s, 3 s and 8 s (jittered ±25%) under a new URL (`?retry=n`), then the tile stays blank. Thumbnails are 400 px on the long edge at JPEG quality 80, assumed about 25 KB each (16 KB to 38 KB on the sample photos in section 5).
- **Lists** (`Gallery.tsx`): `GET /photos` returns 60 items per page. The next page is fetched when the end of the grid is within 600 px.
- **Viewer** (`Viewer.tsx`): the blurred thumbnail (normally from the HTTP cache) under `GET /photos/{id}/preview` (1920 px, quality 85, assumed about 450 KB). On every photo it also starts `new Image().src = previewUrl(next)`. That prefetch runs in parallel with the photo being opened and is never cancelled, and the preview of a photo swiped away keeps loading, so swiping quickly through ten photos leaves up to ten or more preview requests open.
- **Downloads**: one navigation per photo (`/photos/{id}/download`), or one form POST to `/zip` that stays open for the whole transfer. In "originals" mode both send the owner's file (or the full-size JPEG copy of a HEIC). In "smaller copies" mode both send the preview file.
- **Small calls**: `GET /event` once per page load, `POST /heartbeat` every 15 s, `GET /selfie/{ticket}` every second while a selfie search runs, `GET /photo-ids` for Select all and after an exclusion change.
- **Caching**: thumbnails and previews are `private, max-age=31536000, immutable`, so a revisit costs no image requests. The cover is `public, max-age=300`. Hashed assets under `/_g/assets/` are `public, immutable`; `index.html` is `no-cache`.
- **Retries**: API reads retry after 0.5 s, 1.5 s and 4 s with no jitter (`withRetry`); `Retry-After` wins, capped at 10 s.
- **Server cost per request**: every guest request runs the session extractor (one database call) and every image runs the access check (a second one). All database calls share one SQLite connection behind a mutex.
- **Derivatives** (`pf-imaging/src/encode.rs`): the `image` crate's JPEG encoder, which writes baseline JPEGs with the standard Huffman tables, 4:4:4 chroma and no metadata. Images are turned upright in pixels before encoding, so nothing relies on an EXIF orientation tag. Files are written once at indexing time and never regenerated while the source is unchanged.
- **Nothing is cached at Cloudflare's edge** on a quick tunnel (measured, section 5): every request for every asset from every phone goes through the tunnel and the home uplink.

Requests per guest, on a phone (3 columns, about 24 tiles inside the load margin when the gallery opens):

| Action | Requests today | Open at once today |
|---|---|---|
| First visit, landing page | `index.html`, JS, CSS, 1 or 2 fonts, 1 to 2 icons, `/event`, cover: 8 to 9 | up to 8 |
| Enter and selfie | `/enter`, `/selfie`, 2 to 15 status polls, first heartbeat | 1 to 2 |
| Open the gallery (returning guest, assets cached) | `index.html`, `/event`, `/heartbeat`, `/photos`, 24 thumbnails: **28** | **7** (6 thumbnails + 1) |
| Scroll through 60 more photos | 60 thumbnails + 1 page: **61** | 6 to 7 |
| Scroll a 1,500-photo album | about 1,525 | 6 to 7 |
| Open a photo | preview + prefetch of the next: 2 | 2 |
| Swipe to the next photo | 1 (the prefetch after it) | 2, more when swiping fast |
| Download one photo | 1 | 1 |
| Download a zip | 1, open for the whole transfer | 1 |
| Page left open | 4 heartbeats a minute | about 0 |

The cap is on requests open at the same moment, so what matters is the second column times the number of guests active in the same seconds. Six thumbnails per phone means 33 phones loading at once fill the tunnel (33 × 6 = 198).

**What a new guest downloads before the gallery**, measured from the current build in `web/guest/dist`. "On the tunnel" is what the server sends through a quick tunnel: Cloudflare asks the server for gzip only (measured, section 5), and the server's compression layer already gzips text.

| File | Size | On the tunnel today |
|---|---|---|
| `index.html` | 963 B | 458 B |
| JavaScript (one file, Preact app) | 49,218 B | 18,353 B |
| CSS (one file, four themes) | 24,799 B | 7,005 B |
| DM Sans (variable, weights 100 to 1000) | 36,932 B | 36,932 B |
| Fraunces (variable, weights 100 to 900; not loaded in the default "ledger" theme) | 67,304 B | 67,304 B |
| `favicon.ico`, web manifest | 4,859 B + 378 B | about 5.1 KB |
| Cover: the 1920 px preview (or `album-print.webp`, 124,890 B, when the event has no cover) | about 450 KB (assumed) | about 450 KB |
| **Total with a cover, Fraunces theme** | | **about 585 KB** |

The cover is three quarters of it. On a phone the cover is shown in a box at most 104 CSS px wide and 112 px tall (`Landing.css`, `max-width: 700px`), so almost all of those bytes are thrown away.

## 2. Design

### 2.1 The batch endpoint

`GET /e/{slug}/api/thumbs?ids=12,15,19` with the guest session cookie. A `v=<n>` parameter may follow; the server ignores it (it only makes the URL change after a rebuild, section 2.8).

- `ids`: 1 to 50 decimal photo ids separated by commas. Duplicates are dropped, keeping the first. A missing or empty `ids`, a token that is not an integer, or more than 50 distinct ids is 422 `invalid`.
- Session: the existing `GuestSession` extractor, so a missing cookie, another event's cookie, a revoked guest, a changed password and a closed event are refused for the whole request with the same status and code as on every other route.
- Per id: the rule of `accessible_photo` (the photo belongs to the session's event, is shared, and, with "All photos" off, is in the guest's allowed set), checked for all ids in one database call, then the thumbnail file is read from the cache folder. Anything that fails, including a missing or unreadable file, is an absent record.
- Not logged (single thumbnails are not logged today either), counted by the bandwidth meter like every guest response, served in view-only mode like single thumbnails.
- GET, because it is idempotent (safe to retry after a dropped connection) and cacheable. Fifty ids fit easily in a URL.

**Wire format**, `Content-Type: application/vnd.keepsake.thumbs`, with `Content-Length`:

```
offset  size  field
0       4     magic "KST1"
4       2     count, u16 big-endian: number of records (the distinct ids asked for)
then `count` records, in the order the ids were asked for:
0       8     photo id, u64 big-endian
8       4     len, u32 big-endian; 0 means "not available"
12      len   the thumbnail's JPEG bytes
```

Why this and not something else:

- **Length-prefixed binary** needs about 30 lines to write and 40 to parse, adds 12 bytes per thumbnail, and can be parsed as the bytes arrive, so the page shows each thumbnail when it lands instead of waiting for the whole response.
- **multipart/mixed** needs boundary scanning and per-part header parsing, costs 60 to 80 bytes per part, and browsers have no parser for it (`Response.formData()` only reads `multipart/form-data`, and not incrementally).
- **JSON with base64** sends a third more bytes. **zip or tar** needs a container parser for no gain.
- Every requested id gets a record, and the header says how many, so the page can tell "absent" from "the response was cut off".
- The id is in each record, so the page never depends on matching positions.

The server builds the whole body in memory (50 thumbnails are about 1 MB; each file is capped at 1 MiB and treated as absent above that), which gives an exact `Content-Length` and keeps the handler simple.

The content type must be excluded from response compression in `router.rs`. The default predicate only skips `image/*`, and through a quick tunnel every request reaches the server with `Accept-Encoding: gzip`, so without the exclusion every batch would be gzipped: CPU spent on JPEG bytes and no `Content-Length`.

### 2.2 Caching

The trade-off: the browser's HTTP cache stores a batch as one object keyed by its URL. Per-image caching, which is what makes revisits free today, is lost unless the batches are the same on every visit, and they are not: the list changes with "Show more", with a retaken selfie, with photos indexed during the event (every later page shifts), and the same photo appears in "Your photos" and "All photos".

| Option | Revisit with the same list | List changed | Over-fetch | Verdict |
|---|---|---|---|---|
| Fixed pages of the ordered list (`?scope&page=3`) | hit only with revalidation or a version in the URL, since the content behind a URL changes | miss from the change onward | a whole page even when 24 tiles are needed | rejected |
| Content-addressed batch URL (`?ids=…`) with aligned chunks, HTTP cache only | hit | miss for every chunk whose members changed; "Show more" from 24 to 32 photos re-downloads the first 24 | up to a chunk | rejected as the only cache |
| **Per-image store in the page (Cache API) + content-addressed batch URL** | hit, no request | hit for every photo already held | none: the batch is exactly the missing ids | **chosen** |

Chosen design:

1. **Per-image store.** The page keeps every thumbnail it receives in the Cache API, one entry per photo, keyed by that photo's single-thumbnail URL, plus an in-memory map of object URLs for the life of the page. Before asking the server, it looks in memory, then in the Cache API. Only ids found in neither go into a batch.
2. **One cache per event and revision.** The cache is named `keepsake-thumbs-v1:<slug>:<revision>`. Opening it deletes the same event's caches of other revisions, so after a rebuild the old copies go and the new ones are fetched once.
3. **The batch is content-addressed and immutable.** The URL lists the ids (and the revision when above 0), and a photo id at a revision always names the same bytes, so a complete batch is sent with `private, max-age=31536000, immutable`. A batch with any absent record is `private, no-store`, so a photo shared again later is never masked by a stored "absent".
4. **No double storage.** When the Cache API works, the page fetches batches with `cache: 'no-store'`. When it does not (private mode, some in-app browsers, plain http on the LAN), the page uses the default cache mode and the browser's HTTP cache keeps whole batches. That is a partial fallback, not relied on.
5. **Better hygiene than today.** Entries in the Cache API are deleted when the guest is signed out, when the password changes, when a new guest enters on the same phone, and per photo when the owner stops sharing it.

Why the Cache API and not IndexedDB: three calls (`match`, `put`, `delete`) with `Response` objects, no schema or transactions, and no history of blob bugs on iOS. It needs a secure context, which the tunnel (https) and `localhost` both are. Storage failures are swallowed and the page carries on from memory.

Why not a service worker that answers `<img src=…/thumb>` from a batch: not available in iOS in-app browsers, not active on the first page load, and it adds an update lifecycle to a page that is opened once from a QR code.

### 2.3 Batch size and concurrency

- **Up to 50 thumbnails per request** (`THUMB_BATCH_MAX`, same number on both sides). A phone's first screen needs about 24, a tablet's about 40. While scrolling, a batch is whatever came near the screen since the last one was sent, usually 3 to 15.
- **Two batches at once per page** (`THUMB_BATCH_CONCURRENCY`, decided). A batch whose remaining thumbnails are all for tiles that have left the screen is aborted, which frees the slot and saves the bytes.
- New wants are collected for 20 ms before a batch is sent, so the tiles of one layout pass travel together.

### 2.4 Client changes

- `lib/thumbWire.ts`: incremental parser for the wire format.
- `lib/thumbFetch.ts`: one batch over `fetch`, parsed as the body streams (falls back to `arrayBuffer()` without `Response.body`).
- `lib/thumbCache.ts`: the Cache API store, every method safe to call when storage fails.
- `lib/thumbStore.ts`: memory map, lookup order, batching, backoff, abort, eviction.
- `components/Thumb.tsx`: an `<img>` fed by the store, subscribing when the tile is within 300 px of the screen and unsubscribing when it leaves before its thumbnail arrived.
- `PhotoGrid.tsx` and `Viewer.tsx` use `Thumb` when the API offers batches and keep today's `RetryImg` + `LoadQueue` path otherwise.
- `app.tsx` owns the store for the life of the page and clears it on sign-out and on entering. `Gallery.tsx` evicts withdrawn photos.
- `api.ts` remembers the event's derivative revision from `/event` and adds `?v=<n>` to thumbnail, preview and batch URLs when it is above 0.

### 2.5 Other optimisations chosen

| # | Change | Effect on requests open at once | Cost |
|---|---|---|---|
| A | **Viewer prefetch discipline.** Prefetch the next preview only after the current one has loaded; cancel the prefetch when the guest moves elsewhere; abort a preview's load when its `<img>` unmounts. | Viewer goes from 2 or more open previews (unbounded when swiping) to 1. Also saves the bytes of every prefetch nobody looks at. | about 30 lines in `Viewer.tsx`, 5 in `RetryImg.tsx` |
| B | **Jitter on API retries.** `withRetry` sleeps a random 50 to 100% of the nominal delay, or 100 to 125% of a `Retry-After`. | Phones refused at the same instant no longer retry at the same instant. | 10 lines in `api.ts` |
| C | **Batch backoff.** A refused batch waits `Retry-After` (up to 30 s), else 1 s doubling to 20 s with jitter, and keeps trying while the tile is wanted. While backing off, the page starts no other batch. | One request per phone per backoff period under overload, instead of six image retries. | part of `thumbStore.ts` |
| D | **Soft limit in tunnel budget mode.** The server counts guest requests in flight on the public listener. At 150 or more it answers thumbnail, batch, preview and cover requests at once with 429 `busy` and `Retry-After: 1..3`. Pages, scripts, `/event`, `/enter`, `/selfie`, `/photos` and heartbeats are never turned away. | The last 50 slots are kept for getting guests in. A refusal holds a slot for one round trip, and unlike Cloudflare's bare 429 it carries a retry time the page honours. | new `inflight.rs` (about 140 lines), one layer in `router.rs` |
| E | **One zip per guest in tunnel budget mode.** A second zip from a guest whose first is still streaming is refused with "Your download is already running". No limit across guests. | A double tap no longer doubles a multi-hundred-megabyte transfer and its slot. | about 30 lines in `zip.rs` |
| F | **Load in "Live now".** A card "Free link load: 37 of 200 requests", with the highest value of the last minute, shown while the free link is running. | None directly. It makes the dress rehearsal readable. | one optional field in `LiveStatus`, a card in `Live.tsx` |
| G | **Fewer database calls** (side effect of batching). | 28 requests × 2 serialized database calls becomes 5 × 2 when a gallery opens. | none |

**Why 150.** The soft limit splits the 200 slots into room for images and a reserve for everything that must never be refused. A page load takes 5 to 8 requests in a burst, so a reserve of 50 lets several new guests in at the same instant even when images fill their share. The server's count can be lower than Cloudflare's (see Risks), so the number may need to come down; it is one constant, `TUNNEL_INFLIGHT_SOFT`, and "Live now" shows it next to the live count so the real-phone test can settle it.

### 2.6 Considered and dropped (request handling)

- **A server-side queue** that holds requests until a slot is free. A queued request is still in flight at Cloudflare, so queueing makes the count worse.
- **A limit on zips across guests.** Decided against by the user. The cost is in Risks.
- **A per-guest in-flight cap** keyed by the session cookie. The page limits itself to about 4, and D bounds the total.
- **Batching previews.** Previews are large, viewed one at a time, and each must write its own `view` log row.
- **Aligned or topped-up batches.** Both send thumbnails the guest may never look at.
- **Pausing the heartbeat in hidden tabs, or a longer interval.** About 2 slots at 200 open pages, and a longer interval would slow down how fast withdrawn photos leave open pages.
- **Polling the selfie status less often by queue position.** About 3 slots at the peak of a burst, and the polling tests are tied to the current timings.
- **Merging the first heartbeat into `/photos`.** One short request per page load.
- **`ETag` on `index.html` and the cover.** Saves bytes on repeat visits, not requests.
- **Throttling zip streams when interactive requests are waiting.** Needs to know the uplink's capacity.
- **A write-stall timeout on response bodies.** The server writes to `cloudflared` on loopback and cannot see a stalled phone.
- **A `.jpg` cover URL so Cloudflare's edge could serve it.** Measured: a quick tunnel caches nothing at the edge (section 5, V1).

### 2.7 Lightweight pass: everything sent to a guest

Measured on this machine on 2026-12-07 unless marked as an estimate. Method and raw numbers are in section 5.

**Included**

| # | Change | Before | After | How sure |
|---|---|---|---|---|
| H | **4:2:0 chroma and optimised Huffman tables** for thumbnails, previews and the phone cover. Same quality numbers and quantisation tables as today, still baseline, still no metadata. | thumbnail about 25 KB, preview about 450 KB | about 18 KB and about 315 KB | Measured on 16 large photos: previews 30.3% smaller, thumbnails 29.2% (one detailed sample photo: 30.2% and 22.9%). New indexing gets it at once; existing events through "Rebuild thumbnails". |
| I | **Phone cover.** A second cover file, 720 px wide at the preview's quality, served to viewports of 700 CSS px or less. | about 450 KB | about 60 KB (landscape cover), about 120 KB (portrait) | Estimate. Measured at 1080 px wide at 4:4:4: 39% of the preview's bytes. 720 px has 14% of the preview's pixels, and 4:2:0 takes off another 27%. |
| J | **Narrower font files.** Same glyphs, weight axis limited to what the CSS uses: DM Sans 400 to 800, Fraunces 600 to 800. | 36,932 B + 67,304 B | about 21,100 B + 58,500 B | Measured with `subset-font`. |
| K | **Smaller selfie upload.** 800 px on the long edge at quality 0.85 instead of 1280 px at 0.9. The server detects faces at 640 px. | roughly 250 to 350 KB for an uploaded photo | roughly a third of that | Estimate. Camera frames are often 640×480 already and do not change. This is phone-to-home traffic: it shortens how long `POST /selfie` holds a slot but does not touch the home uplink. |

A new guest's first load on a phone, with a cover, in a theme that uses Fraunces: about 585 KB today, about 170 KB after. In the default "ledger" theme, which never loads Fraunces: about 518 KB today, about 112 KB after.

**What 4:2:0 changes and what it does not.** Colour is stored at half resolution in each direction; brightness detail is untouched. On photographs at these sizes the difference is rarely visible; it can show as slightly soft edges where two saturated colours meet (red text on blue, for example). It applies to the three kinds of generated file only. Originals, zips and single downloads in "originals" mode, and the full-size JPEG copy made for each HEIC photo are not re-encoded. In "smaller copies" mode a download is the preview file, so it gets the new encoding and is about 30% smaller too.

**How the phone cover works**

- Size: 720 px wide (not long edge), height in proportion, quality 85 like the preview, encoded like every other derivative. On phones the cover box is at most 104 × 112 CSS px, so 312 × 336 device pixels at 3x; 720 px leaves room for the crop. It must also be wider than the 700 px breakpoint, because `Landing.tsx` switches to its "inset" look when an image is narrower than the viewport, and that must not start happening on phones.
- Made from the cached 1920 px preview, not the original, so it needs no access to the photo folder and no HEIC decoding. A preview that is 720 px wide or less is served as it is.
- Made on the first request for it, under a process-wide lock so a burst makes one file, written to a temporary name and renamed. Stored at `<data>/cache/<event>/cover/<photo id>.jpg`. Making a new one deletes any other file in that folder. A rebuild deletes the folder, so the next request makes it again from the new preview. Deleting the event already removes the whole `cache/<event>` folder. If making it fails, the full preview is served.
- Route: `GET /cover?size=phone`. Same checks as `/cover` and the same `public, max-age=300`. `/cover` without the parameter is unchanged.
- The landing page picks one URL in script: `matchMedia('(max-width: 700px)')` chooses `coverUrl('phone')`. Not `srcset`/`sizes`: width descriptors need the real pixel widths of both files, which the page does not know, and `RetryImg` retries by changing `src`, which `srcset` would override. Wider viewports keep the 1920 px preview, so the desktop layout and its inset check are untouched.

**Why `jpeg-encoder` and not mozjpeg, and why not progressive**

| Encoder and settings (same quantisation tables as today) | Previews | Thumbnails |
|---|---|---|
| `jpeg-encoder`, 4:4:4, optimised Huffman, baseline | −4.3% | −3.3% |
| `jpeg-encoder`, 4:4:4, optimised Huffman, progressive | +8.3% (larger) | +6.4% (larger) |
| mozjpeg, 4:4:4, progressive with scan optimisation | −8.0% | −5.9% |
| **`jpeg-encoder`, 4:2:0, optimised Huffman, baseline (chosen)** | **−30.3%** | **−29.2%** |

mozjpeg's scan optimisation would add a few points on top, but it needs a C library built on Windows and in both Docker images, has an unsafe API (a wrong call order crashed the measurement program), and makes indexing slower. `jpeg-encoder` is pure Rust. Its progressive mode makes files larger, so the output stays baseline.

Metadata: derivatives already carry none, and orientation is applied to the pixels before encoding, so there is nothing to strip and nothing to lose.

**Dropped, with the measurement**

- **Pre-compressed brotli and gzip for JS, CSS, HTML and SVG.** Through a quick tunnel the server only ever receives `Accept-Encoding: gzip`, whatever the phone sent, so brotli can never be used on that path. Pre-compressed gzip at level 9 against what the server already sends: JavaScript 18,342 B against 18,353 B, CSS 6,992 B against 7,005 B. The saving is 24 bytes per new guest. (On a named tunnel or direct connection brotli at level 11 would save about 3.4 KB per new guest. That path has no request cap.)
- **Code-splitting the selfie and camera code.** The whole script is 18.4 KB on the wire, and a new guest goes from the landing page to the selfie to the gallery in one visit. Splitting adds two requests through the tunnel and saves no bytes.
- **`preload` hints.** They save no bytes and no requests, and they bunch a new phone's requests closer together. `preconnect` does not apply: everything is same-origin.
- **Splitting the CSS per theme.** About 1 to 1.5 KB of 7 KB, for an extra request.
- **Inlining JS and CSS into `index.html`.** Two fewer requests for a new guest, but `index.html` is `no-cache`, so every later visit would download 26 KB instead of 0.5 KB.
- **System fonts instead of the two typefaces.** Changes the look of the four themes. Narrowing (J) keeps it.
- **Removing the web manifest and icons from the guest page.** One or two requests of a few hundred bytes on some browsers.
- **Lossless PNG and ICO optimisation of the icons.** About 1 KB on files most phones never fetch.
- **`album-print.webp`** (124,890 B). Left as it is (decided). It is only shown when an event has no cover, or on the selfie screen when there is no camera.
- **The face models and `cloudflared`.** The owner's PC downloads them from the internet. Guests never receive them.
- **Re-encoding the full-size JPEG copies of HEIC photos.** They are what guests download as originals, and they carry EXIF and ICC data. Not touched.

### 2.8 Rebuild thumbnails

Thumbnails and previews are written once, when a photo is indexed. An event indexed before this change keeps its larger files, and its guests' phones keep them for a year. The rebuild action regenerates them and makes phones fetch the new ones.

**What it does.** For every photo of the event (shared or not), it decodes the source file again, makes the thumbnail and preview with the current encoder, and replaces the two cache files. No face detection runs, no database row about the photo changes, and photo ids stay the same. At the end it deletes the event's phone-cover folder and raises the event's **derivative revision** by one.

**Background with progress.** The job lives in the index manager (`pf-indexer`), next to the indexing job, with the same number of worker threads, and like indexing it waits while selfie searches are queued. The dashboard polls `GET /admin/api/events/{id}/rebuild`, which answers `{state, total, done, skipped, message}`. The owner can cancel. Nothing survives a restart of the app: a rebuild interrupted by a restart is simply `idle` again and can be started over.

**Guests keep being served.** Each new file is written to `<name>.jpg.tmp` in the same folder, flushed, and renamed over the old one. A request reads either the complete old file or the complete new one. A response already streaming the old file finishes with it (Rust opens files on Windows with delete sharing, so the rename succeeds under an open reader). If a rename fails anyway, it is retried three times 50 ms apart, then the photo is left as it was and counted as skipped.

**Skipped photos.** A source that is missing, is no longer the file that was indexed (size or modified time differ), or cannot be decoded keeps its current thumbnail and preview and adds one to `skipped`. A changed file is the indexer's business: "Rescan folder" picks it up.

**Not at the same time as indexing.** Both directions are refused, decided under the index manager's own lock so two clicks cannot race:

- Rebuild while the event's indexing job is running: 409 `indexing_running`, "Wait for indexing to finish, or pause it, before rebuilding thumbnails."
- Start or rescan while a rebuild is running: 409 `rebuild_running`, "Thumbnails are being rebuilt. Wait for that to finish, or cancel it."
- Deleting the event cancels and waits for the rebuild, as it does for indexing.

**Refreshing phones: the derivative revision.**

- Stored per event (`events.derivative_rev`, starting at 0). It goes up by one when a rebuild run ends (finished, cancelled or failed) having replaced at least one file. It does not move during the run, so no phone can pick up the new number while old files are still being replaced.
- Sent to guests in `GET /event` as `derivative_rev`.
- The guest page puts it in every image address when it is above 0: `/photos/{id}/thumb?v=3`, `/photos/{id}/preview?v=3`, `/thumbs?ids=…&v=3`. The server ignores the parameter; it exists so the browser's `immutable` copies under the old address are no longer used.
- The page's own thumbnail cache is named per event and revision. Opening the cache for revision 3 deletes that event's caches for other revisions.
- A page that was already open when the rebuild ended keeps what it shows and uses the new revision from its next load. Nothing it shows is wrong, only larger.
- The cover needs no revision: it is cached for five minutes.

**The cost.** After a rebuild every phone that had already loaded photos downloads them again on its next visit (at the new, smaller size). So the dashboard says so before starting, and the README says to rebuild before sharing the link, not during the event.

**Why per event and not per photo.** A per-photo revision would save phones from re-downloading photos fetched during the run, but it would have to travel in every list item, in `/photo-ids`, and in every id of a batch request. One number per event travels in one field.

**Dashboard.** In the event's Indexing tab, under the index panel: a "Rebuild thumbnails" button with one line of explanation, a confirmation dialog, then a progress line with Cancel, then a result line. While a rebuild runs, the Start/Rescan button is disabled with the reason.

## 3. Request budget

Assumptions: thumbnail 25 KB today and 18 KB after, preview 450 KB today and 315 KB after (events indexed or rebuilt after this change), phones with 24 tiles in the first load, home uplink 10 Mbit/s (1.25 MB/s), a small request through the tunnel takes about 0.2 s.

### Burst: 30 guests open the gallery within a few seconds

| | Today | After |
|---|---|---|
| Requests | 30 × 28 = 840 | 30 × 5 = 150 |
| Thumbnail bytes | 30 × 24 × 25 KB = 18 MB | 30 × 24 × 18 KB ≈ 12.8 MB |
| Time for the uplink to deliver them | about 14 s | about 10 s, with thumbnails appearing top-first as they stream |
| Open at once during those seconds | 30 × 6 thumbnails + 5 to 10 small calls ≈ **185 to 190 of 200** | 30 × 1 batch + 5 to 10 small calls ≈ **35 to 40** |
| Guests in one burst before the cap | about 33 | about 170; with D, image requests are turned away from 150 in flight and retried in 1 to 3 s, and page loads keep working beyond that |
| When it overflows | Cloudflare's 429 on anything, including page loads; images retry three times, then tiles stay blank | the server's `busy` on images only, retried until they load |

Zips do not change the slot estimate: each zip is one slot whether or not there is a limit across guests. Thirty zips running during the burst would add 30, giving about 70 open. What many zips change is the uplink (Risks).

### A mixed moment during the evening: 20 guests active at once

10 scrolling, 6 swiping in the viewer, 4 downloading zips: today 10 × 6 + 6 × 2 to 4 + 4 + about 3 ≈ 80 to 90 open. After: 10 × 2 + 6 × 1 + 4 + 3 ≈ 33.

### QR code on every table: 30 new guests on the landing page

Batching does not change the request count here: each new phone asks for 8 to 9 things at once, about 240 requests if perfectly simultaneous, and none of them is served from Cloudflare's edge. The lightweight pass changes how long they stay open.

| | Today | After |
|---|---|---|
| Requests per new phone | 8 to 9 | 8 to 9 |
| Bytes per new phone (cover set, Fraunces theme) | about 585 KB | about 170 KB |
| Bytes for 30 phones | about 17.6 MB | about 5.1 MB |
| Uplink time for 30 phones | about 14 s | about 4 s |
| Slots held by covers | 30, for most of those 14 s | 30, for a few seconds |
| When slots run short | Cloudflare's 429 on page loads too | D keeps `index.html`, scripts, `/event` and `/enter` flowing; the cover waits and retries |

### 200 guests spread over four hours

One visit, estimated: landing 9, enter and selfie 8, gallery open 4, 240 thumbnails (40 own + 200 of the album), 5 list pages, 16 previews, 1 zip, 40 heartbeats in 10 minutes.

| | Today | After |
|---|---|---|
| Requests per guest | about 323 | about 98 (240 thumbnails become about 15 batches) |
| Requests in total | about 64,600 (4.5 a second) | about 19,600 (1.4 a second) |
| Bytes per guest before any zip | 0.6 MB landing + 6 MB thumbnails + 7.2 MB previews ≈ 13.8 MB | 0.17 + 4.3 + 5.0 ≈ 9.5 MB |
| A zip of 30 photos, "smaller copies" mode | 13.5 MB | about 9.5 MB |
| A zip of 30 photos, "originals" mode | about 180 MB | about 180 MB (unchanged) |
| Open at once, average | about 1.5 | under 1 |
| Open at once, per active guest | 7 | 2 to 3 |

Spread evenly, an evening is nowhere near 200 either way. The cap is only reached in clumps, and batching raises the clump the link can take from about 33 guests to about 170. The evening's real limit is the uplink: 200 zips of 30 originals at 6 MB are 36 GB, twice what a 10 Mbit/s uplink can send in four hours, so the README's advice to serve smaller copies stands, and those are now 30% smaller.

---

## 4. Implementation

### Execution model

Each parallel task runs in its own git worktree and branch (`task/NN-name`) cut from `feat/photofinder` at the start of its wave. The orchestrator merges at the end of the wave and runs the gate. A fresh worktree needs `npm --prefix web ci` once. Set `PF_ASSETS_DIR=C:\Users\arnav\orca\projects\PhotoAI\assets` for every worker.

**Handing a task to an implementer:** give it the task's own section plus "Global Constraints" and "Shared contract". Each task section repeats the background it needs.

| Wave | Task | Needs | Files owned |
|---|---|---|---|
| 0 (sequential, on `feat/photofinder`) | 0 Contract and plumbing | none | listed in Task 0 |
| 1 (9 parallel) | 1 Batch route | T0 | `crates/pf-server/src/guest/{thumbs.rs,mod.rs,tests.rs,tests/thumbs.rs,tests/exclusion.rs}` |
| | 2 Tunnel budget | T0 | `crates/pf-server/src/{inflight.rs,lib.rs,state.rs,router.rs,error.rs,guest/zip.rs,admin/live.rs}` |
| | 3 Thumbnail library | T0 | new files `web/guest/src/lib/thumb{Wire,Fetch,Cache,Store}.ts` and their tests |
| | 4 Request discipline | T0 | `web/guest/src/{api.ts,api.test.ts,components/RetryImg.tsx,components/RetryImg.test.tsx,components/Viewer.tsx,components/Viewer.test.tsx}` |
| | 8 Live load card | T0 | `web/admin/src/{screens/Live.tsx,screens/Live.test.tsx,mock.ts}` |
| | 9 Phone cover | T0 | `crates/pf-server/src/guest/event.rs`, `web/guest/src/screens/{Landing.tsx,Landing.test.tsx}` |
| | 10 Smaller JPEGs | T0 | `Cargo.toml`, `Cargo.lock`, `crates/pf-imaging/{Cargo.toml,src/encode.rs,tests/imaging.rs}` |
| | 11 Fonts and selfie size | none | `web/shared/src/fonts/*.woff2`, `web/shared/src/tokens.css`, `web/guest/src/lib/{selfie.ts,selfie.test.ts,fonts.test.ts}` |
| | 12 Rebuild job and admin route | T0 | `crates/pf-indexer/src/{rebuild.rs,manager.rs,worker.rs,lib.rs}`, `crates/pf-indexer/tests/rebuild.rs`, `crates/pf-server/src/admin/{rebuild.rs,mod.rs,indexing.rs}` |
| 2 (2 parallel) | 5 Guest page integration | T3, T4 | `web/guest/src/{api.ts,app.tsx,screens/Gallery.tsx,components/PhotoGrid.tsx,components/Viewer.tsx,components/Thumb.tsx,thumbs.test.tsx}` |
| | 13 Rebuild in the dashboard | T8 | `web/admin/src/{api.ts,mock.ts,components/IndexPanel.tsx,components/RebuildThumbs.tsx,components/RebuildThumbs.test.tsx}` |
| 3 (2 parallel) | 6 E2E and smoke checklist | all | `web/e2e/tests/smoke.spec.ts`, `docs/smoke-test.md` |
| | 7 README and notices | all | `README.md`, `THIRD-PARTY-NOTICES.md` |

No two tasks in a wave share a file. Files touched in more than one wave: `web/guest/src/api.ts` (0, 4, 5), `Viewer.tsx` (4, 5), `web/admin/src/mock.ts` (8, 13), `guest/event.rs` (0, 9), `admin/live.rs` (0, 2), `pf-imaging/src/encode.rs` (0, 10), `pf-indexer/src/lib.rs` (0, 12).

**Merge order inside Wave 1:** 10 first (it changes `Cargo.lock`), then 12, 1, 2, 9, then the web tasks 3, 4, 8, 11. Any order works; this one keeps Rust rebuilds to a minimum. Tasks 8 to 13 can each be left out without breaking the others, with one tie: without Task 10 a rebuild (12, 13) only rewrites the same bytes.

**Wave gate** (on `feat/photofinder` after each merge):

```powershell
cargo fmt --all --check; cargo clippy --workspace --all-targets -- -D warnings; cargo test --workspace
npm --prefix web run build; npm --prefix web test
```

### Shared contract (final names)

Rust, `pf_core::config` (Task 0):

```rust
/// Most thumbnails one `GET /thumbs` request may ask for.
pub const THUMB_BATCH_MAX: usize = 50;
/// Content type of a thumbnail batch. Kept out of response compression.
pub const THUMB_BATCH_CONTENT_TYPE: &str = "application/vnd.keepsake.thumbs";
/// First four bytes of a thumbnail batch.
pub const THUMB_BATCH_MAGIC: [u8; 4] = *b"KST1";
/// Cloudflare refuses requests through a quick tunnel past this many in flight.
pub const TUNNEL_INFLIGHT_CAP: usize = 200;
/// Tunnel budget mode: image requests are turned away once this many guest requests are in
/// flight on the public listener. The one number to adjust after a test with real phones.
pub const TUNNEL_INFLIGHT_SOFT: usize = 150;
/// Width of the cover served to phones. Must stay above the landing page's 700 px breakpoint.
pub const COVER_PHONE_WIDTH: u32 = 720;
```

Rust, `pf_core::api` (Task 0), same derives and `#[ts(export)]` as the neighbours; enums `snake_case`, `Copy, Eq, Hash` like `DownloadMode`:

```rust
/// Guest requests in flight through the free link, shown in "Live now".
pub struct TunnelLoad { pub in_flight: u32, /** Highest in the last minute. */ pub peak: u32, pub soft_limit: u32, pub cap: u32 }

pub struct LiveStatus {
    // ...existing fields...
    /// Present only while the built-in quick tunnel is running.
    #[serde(default, skip_serializing_if = "Option::is_none")] #[ts(optional)]
    pub tunnel_load: Option<TunnelLoad>,
}

pub struct EventPublic {
    // ...existing fields...
    /// Goes up when the event's thumbnails and previews are rebuilt. The server always sends it.
    #[serde(default, skip_serializing_if = "Option::is_none")] #[ts(optional)]
    pub derivative_rev: Option<u32>,
}

pub enum RebuildState { Idle, Running, Done, Cancelled, Error }
pub struct RebuildStatus {
    pub state: RebuildState,
    /// Photos to go through, photos gone through so far (rebuilt or skipped), and how many of those were skipped.
    pub total: u32, pub done: u32, pub skipped: u32,
    pub message: Option<String>,
}
pub enum RebuildAction { Start, Cancel }
pub struct RebuildCommand { pub action: RebuildAction }
```

The two new fields on existing DTOs are optional in TypeScript so existing tests that build those objects without them still type-check.

Rust, plumbing added by Task 0 and used by later tasks:

```rust
// pf-store: migration 006 adds `events.derivative_rev INTEGER NOT NULL DEFAULT 0`
pub struct EventRow { /* existing fields */ pub derivative_rev: u32 }
impl Store {
    /// Adds one to the event's derivative revision and returns the new value.
    pub fn bump_derivative_rev(&self, id: EventId) -> Result<u32>;
}

// pf-imaging
/// JPEG for a thumbnail, preview or phone cover. No metadata is written.
pub fn encode_derivative(img: &RgbImage, quality: u8) -> Result<Vec<u8>>;   // Task 0: same output as `encode_jpeg`; Task 10 changes the body

// pf-indexer
/// `<cache>/<event>/cover`: the phone-sized cover lives here.
pub fn cover_dir(cache_dir: &Path, event: EventId) -> PathBuf;
/// `<cache>/<event>/cover/<photo>.jpg`.
pub fn cover_path(cache_dir: &Path, event: EventId, photo: PhotoId) -> PathBuf;
```

Rust, `pf_indexer::IndexManager` (Task 12):

```rust
/// Starts rebuilding the event's thumbnails and previews in the background; a no-op if one is
/// already running. `Err(Invalid("indexing_running"))` while the event's indexing job is
/// running, `Err(NotFound)` for an unknown event.
pub fn rebuild(self: &Arc<Self>, event: EventId) -> Result<()>;
/// Asks a running rebuild to stop after the photos it is working on.
pub fn cancel_rebuild(&self, event: EventId);
pub fn rebuild_status(&self, event: EventId) -> RebuildStatus;
// `start` additionally returns `Err(Invalid("rebuild_running"))` while a rebuild is running.
```

Web, `web/shared/src/wire.ts` (Task 0), exported from `index.ts` with `export * from './wire';`:

```ts
// The thumbnail batch format. Must match pf_core::config (a Rust contract test checks it).
export const THUMB_BATCH_MAX = 50;
export const THUMB_BATCH_CONTENT_TYPE = 'application/vnd.keepsake.thumbs';
export const THUMB_BATCH_MAGIC = 'KST1';
```

Web, `web/guest/src/api.ts` (Task 0 adds the types, the optional member, the `coverUrl` parameter, and exports the existing `toError`):

```ts
/** Called once per requested id as its record arrives; `null` means the server would not serve it. */
export type ThumbSink = (id: number, jpeg: Blob | null) => void;
export interface ThumbBatchOptions {
  signal?: AbortSignal;
  /** Keep the browser's HTTP cache out of it (the page stores thumbnails itself). */
  noStore?: boolean;
}
export type ThumbBatchFetch = (ids: number[], onThumb: ThumbSink, opts?: ThumbBatchOptions) => Promise<void>;

export interface GuestApi {
  // ...existing members...
  /** One request for many thumbnails. Absent on the mock: tiles then load `thumbUrl` one by one. */
  thumbs?: ThumbBatchFetch;
  /** The cover; `'phone'` asks for the 720 px wide copy. */
  coverUrl(size?: 'phone'): string;
}
// httpGuestApi: coverUrl: (size) => `${base}/cover${size === 'phone' ? '?size=phone' : ''}`
```

HTTP, guest (`/e/{slug}/api`):

| Route | Auth | Response |
|---|---|---|
| `GET /thumbs?ids=1,2,3[&v=n]` | session | the wire format of section 2.1; `Cache-Control: private, max-age=31536000, immutable` when no record is absent, else `private, no-store`; 422 `invalid` for a bad `ids`; `v` is ignored |
| `GET /photos/{id}/thumb[?v=n]`, `GET /photos/{id}/preview[?v=n]` | session | as today; `v` is ignored |
| `GET /cover?size=phone` | none | JPEG, 720 px wide (or the preview when it is no wider), `public, max-age=300`; 404 exactly when `/cover` is 404 |
| `GET /event` | none | `EventPublic` now with `derivative_rev` |
| any of `GET …/thumb`, `…/preview`, `/thumbs`, `/cover` in tunnel budget mode at 150 or more in flight | n/a | 429 `{"error":"busy","message":"Lots of guests are here right now. Please try again in a moment.","retry_after_secs":n}` with `Retry-After: n`, n in 1..=3 |
| `POST /zip` in tunnel budget mode, guest already has a zip streaming | session | 429 `busy`, `Retry-After: 30`, message `Your download is already running. Wait for it to finish, then try again.` (HTML page for browsers) |

HTTP, admin (`/admin/api`, admin session):

| Route | Body | Response |
|---|---|---|
| `GET /live` | none | `LiveStatus` now with `tunnel_load` |
| `GET /events/{id}/rebuild` | none | `RebuildStatus` |
| `POST /events/{id}/rebuild` | `RebuildCommand` | `RebuildStatus`; `start` while indexing runs: 409 `indexing_running`, message `Wait for indexing to finish, or pause it, before rebuilding thumbnails.` |
| `POST /events/{id}/index` with `start` while a rebuild runs | `IndexCommand` | 409 `rebuild_running`, message `Thumbnails are being rebuilt. Wait for that to finish, or cancel it.` |

---

# Wave 0

### Task 0: Contract and plumbing

**Context.** Later tasks run in parallel and must not edit the same files, so everything they share is added here first: constants, DTOs, one database column, and three small functions whose bodies later tasks fill or use. Nothing a guest or owner can see changes in this task.

**Files:**
- Modify: `crates/pf-core/src/config.rs`, `crates/pf-core/src/api.rs`, `crates/pf-core/tests/contract.rs`
- Create: `web/shared/src/wire.ts`; regenerate `web/shared/src/generated/` (`cargo test -p pf-core` writes `LiveStatus.ts`, `EventPublic.ts`, `TunnelLoad.ts`, `RebuildState.ts`, `RebuildStatus.ts`, `RebuildAction.ts`, `RebuildCommand.ts`)
- Modify: `web/shared/src/index.ts` (`export * from './wire';` and one `export type *` line per new generated file)
- Modify: `web/guest/src/api.ts` (types, optional `thumbs`, `coverUrl(size?)`, `export` on `toError`)
- Create: `crates/pf-store/migrations/006_derivative_rev.sql`; modify `crates/pf-store/src/{lib.rs,rows.rs,events.rs}`, `crates/pf-store/tests/store.rs`
- Modify: `crates/pf-imaging/src/{encode.rs,lib.rs}` (`encode_derivative`)
- Modify: `crates/pf-indexer/src/lib.rs` (`cover_dir`, `cover_path`)
- Modify: `crates/pf-server/src/admin/live.rs` (`tunnel_load: None`), `crates/pf-server/src/guest/event.rs` (`derivative_rev: Some(ev.derivative_rev)` in `event_info`)

**Interfaces:** Produces everything under "Shared contract" except the `IndexManager` methods and the route behaviour.

- [ ] **Step 1 (tests first).** In `crates/pf-core/tests/contract.rs`:
  - `thumb_batch_contract_is_the_same_in_rust_and_web`: `include_str!("../../../web/shared/src/wire.ts")` contains `THUMB_BATCH_MAX = 50;`, `THUMB_BATCH_CONTENT_TYPE = 'application/vnd.keepsake.thumbs'` and `THUMB_BATCH_MAGIC = 'KST1'`, each built with `format!` from the Rust constants; `assert!(TUNNEL_INFLIGHT_SOFT < TUNNEL_INFLIGHT_CAP && COVER_PHONE_WIDTH > 700)`.
  - `optional_fields_are_omitted_when_absent`: a `LiveStatus` with `tunnel_load: None` and an `EventPublic` with `derivative_rev: None` serialise without those keys; `Some(TunnelLoad { in_flight: 37, peak: 112, soft_limit: 150, cap: 200 })` serialises to `{"in_flight":37,"peak":112,"soft_limit":150,"cap":200}`.
  - `rebuild_contract_json`: `RebuildState::Cancelled` is `"cancelled"`; `RebuildCommand` parses from `{"action":"start"}`; a `RebuildStatus` round-trips.
- [ ] **Step 2.** In `crates/pf-store/tests/store.rs`: `derivative_rev_starts_at_zero_and_counts_up`: a new event has `derivative_rev == 0`; `bump_derivative_rev` returns 1 then 2; `get_event` shows 2; another event stays 0.
- [ ] **Step 3.** In `crates/pf-indexer/src/lib.rs` tests: `cover_path_layout`: `cover_path(cache, 7, 42)` is `cache/7/cover/42.jpg` and `cover_dir(cache, 7)` is `cache/7/cover`.
- [ ] **Step 4.** Run the three test targets: they fail. Implement: the constants; the DTOs; migration 006 (`ALTER TABLE events ADD COLUMN derivative_rev INTEGER NOT NULL DEFAULT 0;`, added to the migration list in `lib.rs`); the `EventRow` field read in the row mapper; `bump_derivative_rev`; `encode_derivative` as a function that calls today's encoder exactly as `encode_jpeg` does, with `make_derivatives` switched to call it; `cover_dir` and `cover_path`; the two one-line server changes; `wire.ts`, the exports and the `api.ts` changes. The guest mock's `coverUrl` needs no change (it ignores the argument).
- [ ] **Step 5.** Run the wave gate: passes, with no existing test changed.
- [ ] **Step 6.** Commit `feat: contract and plumbing for batches, the tunnel budget, the phone cover and rebuilds`.

---

# Wave 1 (parallel)

### Task 1: Batch route

**Context.** Guests load the photo grid through a Cloudflare quick tunnel that allows 200 requests in flight. Today every thumbnail is its own request (`GET /e/{slug}/api/photos/{id}/thumb`). This task adds one route that returns many thumbnails in one response. It must apply exactly the access rule of the single route: the photo belongs to the session's event, is shared (not excluded by the owner), and, when the event's "All photos" is off, is in the guest's allowed set. The existing code for that rule is `accessible_photo` and `may_open` in `crates/pf-server/src/guest/mod.rs`; the single route is `thumb` in `guest/images.rs`.

**Files:**
- Create: `crates/pf-server/src/guest/thumbs.rs`
- Modify: `crates/pf-server/src/guest/mod.rs` (`mod thumbs;`, the route `.route("/thumbs", get(thumbs::batch))`, new helper `accessible_photos`)
- Modify: `crates/pf-server/src/guest/tests.rs` (one line: `mod thumbs;` next to `mod exclusion;`)
- Create: `crates/pf-server/src/guest/tests/thumbs.rs`
- Modify: `crates/pf-server/src/guest/tests/exclusion.rs` (add `("thumbs.rs", include_str!("../thumbs.rs"))` to the list in `guest_code_uses_only_shared_photo_queries`)

**Interfaces:**
- Consumes: `pf_core::config::{THUMB_BATCH_MAX, THUMB_BATCH_CONTENT_TYPE, THUMB_BATCH_MAGIC}`; `pf_indexer::cache_paths(cache_dir, event, photo).0` (the thumbnail file); `Store::get_shared_photos_by_ids`.
- Produces: `GET /thumbs` as in the HTTP table, with this body:

```
"KST1" | count: u16 BE | count × ( photo id: u64 BE | len: u32 BE (0 = not available) | len bytes of JPEG )
```

In `mod.rs`, next to `accessible_photo`:

```rust
/// [`accessible_photo`] for many ids in one database call: the photos the guest may open, in
/// the order of `ids`. An id that fails the rule is left out, with nothing to say why.
async fn accessible_photos(state: &AppState, session: &GuestSession, ids: &[PhotoId]) -> ApiResult<Vec<PhotoRow>>
```

It keeps the ids that pass `may_open`, then calls `get_shared_photos_by_ids(session.event.id, …)` through `db`. `accessible_photo` itself is not changed.

In `thumbs.rs`:

```rust
pub(super) async fn batch(
    State(state): State<AppState>,
    session: GuestSession,
    query: Result<Query<BatchQuery>, QueryRejection>,   // BatchQuery { ids: String }, #[serde(default)]; other parameters (v) are ignored
) -> ApiResult<Response>
```

Behaviour: `ids` is 1 to 50 decimal ids separated by commas; duplicates are dropped keeping the first; a missing or empty `ids`, a non-integer token or more than 50 distinct ids is 422 `invalid` with message `Unrecognised query.` (as `photos.rs` does). Call `accessible_photos`. On the blocking pool read each thumbnail file with `std::fs`, taking only regular files of at most `1 << 20` bytes. Write the header and one record per requested id, in request order, len 0 for every id without bytes. Respond with `Body::from(Vec<u8>)`, `Content-Type` from the constant, and `Cache-Control` `private, max-age=31536000, immutable` (the `IMMUTABLE` constant in `mod.rs`) when every record has bytes, else `private, no-store`. No access-log row.

**Tests** (`tests/thumbs.rs`, `use super::*;`; the fixture in `tests.rs` has event alpha with photos `r1`, `r2`, `rg`, `g1`, `k` and event beta with `b1`; add a local `fn parse_batch(bytes: &[u8]) -> Vec<(i64, Vec<u8>)>` that checks the magic and count):

- [ ] `batch_returns_thumbnails_in_request_order`: ids `[rg, r1]` with "All photos" on give two records in that order whose bytes equal the files at `cache_paths(..).0`; status 200; `Content-Type` is `application/vnd.keepsake.thumbs`; `Content-Length` equals the body length; `r1,r1,rg` gives two records; `ids=…&v=3` gives the same body.
- [ ] `batch_requires_a_live_session`: no cookie is 401 `unauthorized`; event beta's cookie on `/e/alpha/api/thumbs` is 401 `unauthorized`; a revoked guest is 401 `signed_out`; after a password change 401 `password_changed`; a closed event 403 `event_closed`. In each case the status and JSON body equal those of `GET /photos/{id}/thumb` for the same cookie.
- [ ] `refused_ids_are_absent_and_indistinguishable`: with "All photos" on and `r2` excluded, asking for `r1, r2, 999999, <b1 of event beta>` gives `r1` with bytes and three records with len 0; the response is `private, no-store`; no log row names `r2`.
- [ ] `batch_follows_the_allowed_set`: "All photos" off; before a selfie every record is absent; after a RED selfie `r1, r2, rg` have bytes and `g1, k` are absent; after excluding `r2` it is absent on the next request although the allowed set still holds it.
- [ ] `batch_agrees_with_the_single_route_for_every_id`: for `allow_all` in `[true, false]`, guests with no selfie, a RED selfie and a GREEN selfie, and every id of both events plus `999999` and one excluded id: the record has bytes exactly when `GET /photos/{id}/thumb` answers 200, and then the bytes are equal.
- [ ] `batch_rejects_bad_requests`: no `ids`, `ids=`, `ids=1,x`, `ids=1,,2` and 51 distinct ids are 422 `invalid`; 50 distinct ids are 200.
- [ ] `complete_batch_is_immutable`: all records present gives `private, max-age=31536000, immutable`.
- [ ] `missing_file_is_absent`: delete `r1`'s thumbnail file; the record has len 0 and the status is 200.
- [ ] `batch_is_served_in_view_only_mode_and_counted`: with `download_mode` none the batch is 200; `state.meter.total()` grows by the body length; the access log is unchanged.
- [ ] The extended `guest_code_uses_only_shared_photo_queries` passes.
- [ ] Run `cargo test -p pf-server guest::` and commit `feat: serve thumbnails in batches`.

### Task 2: Tunnel budget on the server

**Context.** The public link is a Cloudflare quick tunnel that refuses everything past 200 requests in flight, including page loads. This task makes the server count guest requests in flight on the public listener and, only while the built-in quick tunnel is running ("tunnel budget mode"), turn image requests away early with a retry time once 150 are in flight, so the remaining slots stay free for pages and API calls. It also allows one zip download per guest at a time in that mode (no limit across guests), and reports the count to the dashboard. The byte-counting middleware in `crates/pf-server/src/counting.rs` is the model for wrapping response bodies. `state.tunnel.state()` gives `TunnelState`; `Surface::Public` is the listener the tunnel points at.

**Files:**
- Create: `crates/pf-server/src/inflight.rs`
- Modify: `crates/pf-server/src/lib.rs` (`pub mod inflight;` following the file's existing visibility style)
- Modify: `crates/pf-server/src/state.rs` (field `pub inflight: Arc<InFlight>`, built in `AppState::new`)
- Modify: `crates/pf-server/src/error.rs` (`ApiError::busy`)
- Modify: `crates/pf-server/src/router.rs` (the layer, the compression predicate, tests)
- Modify: `crates/pf-server/src/guest/zip.rs` (one zip per guest, tests in the file)
- Modify: `crates/pf-server/src/admin/live.rs` (fill `tunnel_load`, test in the file)

**Interfaces:**
- Consumes: `pf_core::config::{THUMB_BATCH_CONTENT_TYPE, TUNNEL_INFLIGHT_SOFT, TUNNEL_INFLIGHT_CAP}`, `pf_core::api::TunnelLoad`.
- Produces: the two `busy` rows of the guest HTTP table and `LiveStatus.tunnel_load`.

```rust
// error.rs
/// 429 `busy`: turned away to keep the tunnel under its request cap; `retry_after_secs` says when to try again.
pub fn busy(message: impl Into<String>, retry_after_secs: u32) -> Self

// inflight.rs
pub struct InFlight { /* count, peak buckets, guests with a zip streaming */ }
impl InFlight {
    pub fn new() -> Arc<Self>;
    /// Guest requests in flight on the public listener right now.
    pub fn current(&self) -> usize;
    /// The highest count in the last minute.
    pub fn peak(&self, now: Instant) -> usize;
    /// Counts one request until the guard is dropped.
    pub fn enter(self: &Arc<Self>) -> InFlightGuard;
    /// Marks `guest` as downloading a zip until the permit is dropped. `None` when that guest
    /// already has one streaming. There is no limit across guests.
    pub fn try_zip(self: &Arc<Self>, guest: GuestId) -> Option<ZipPermit>;
}
/// True on the public listener while the built-in quick tunnel is running.
pub fn budget_applies(state: &AppState, surface: Surface) -> bool;
/// GET of a thumbnail, a thumbnail batch, a preview or the cover.
pub fn is_deferrable(method: &Method, path: &str) -> bool;
/// Middleware for the public listener.
pub async fn admit(State(state): State<AppState>, req: Request, next: Next) -> Response;
```

Behaviour:

- `admit` ignores paths that are not guest paths (`/e/…`, `/_g/…`). In tunnel budget mode, when `current() >= TUNNEL_INFLIGHT_SOFT` and `is_deferrable`, it returns `ApiError::busy("Lots of guests are here right now. Please try again in a moment.", n)` with `n = rand::random_range(1..=3)` without calling the handler. Otherwise it takes a guard, runs the request, and moves the guard into the response body, so the request counts until the body has been sent or dropped.
- The body wrapper is a small struct implementing `axum::body::HttpBody` that delegates `poll_frame`, `is_end_stream` and `size_hint` to the inner `Body`, so known-size responses keep their `Content-Length` (do not wrap with `Body::from_stream`, which loses it).
- `is_deferrable`: `GET`, path starts with `/e/`, and ends with `/api/thumbs`, `/api/cover`, or is `/api/photos/{id}/thumb` or `/api/photos/{id}/preview`. The query string is not part of the path. Downloads and zips are navigations and are not turned away.
- Peak: six 10-second buckets holding the highest count seen in each; `peak` is the maximum over the buckets still inside the last 60 s.
- Logging: a `tracing::warn!` line when the first request is turned away and then at most once a minute, with the number turned away since the last line and the peak.
- `router.rs`: in `apply_layers`, for `Surface::Public`, add `middleware::from_fn_with_state(state.clone(), inflight::admit)` outside the byte-counting layer. Extend the compression predicate with `.and(NotForContentType::const_new(THUMB_BATCH_CONTENT_TYPE))`.
- `zip.rs`: the handler also takes `Extension(surface): Extension<Surface>`. In `start`, after the `download_mode` check, when `budget_applies` call `try_zip(session.guest.id)`; `None` is `ApiError::busy("Your download is already running. Wait for it to finish, then try again.", 30)`. Move the permit into the producer task so it is released when the stream ends or the client goes away. Outside tunnel budget mode nothing changes, which is why the existing zip tests (the test harness never starts the tunnel) are unaffected.
- `live.rs`: `tunnel_load` is `Some(TunnelLoad { in_flight, peak, soft_limit: TUNNEL_INFLIGHT_SOFT, cap: TUNNEL_INFLIGHT_CAP })` while `state.tunnel.state()` is `Running`, else `None`.

**Tests:**

`inflight.rs` (`#[cfg(test)]`, using `crate::testing::{test_app, call, body_bytes, body_json}`; the harness has a fake tunnel, started with `app.state.tunnel.start(app.state.cfg.public_port).await`, which turns the mode on):

- [ ] `counts_until_the_body_is_dropped`: a response with a streamed body keeps `current()` at 1 until the body is read to the end or dropped; a known-size body keeps `size_hint().exact()`.
- [ ] `turns_images_away_at_the_soft_limit`: hold `TUNNEL_INFLIGHT_SOFT` guards; on the public router a thumbnail, a preview, the cover, `/cover?size=phone` and `/e/alpha/api/thumbs?ids=1` are 429 with JSON `error: "busy"`, `retry_after_secs` in 1..=3 and a matching `Retry-After` header; `/e/x/`, `/_g/assets/app.js`, `/e/alpha/api/event` and a heartbeat still get their normal answers; with one guard fewer the thumbnail is 200.
- [ ] `no_limit_without_the_quick_tunnel_or_on_the_local_listener`: with the tunnel stopped, and on `app.local` with it running, the thumbnail is 200 at the same count.
- [ ] `deferrable_paths`: table test for `is_deferrable`, including `/e/x/api/photos/5/download` and `POST /e/x/api/zip` as false.
- [ ] `peak_is_the_highest_of_the_last_minute`: with explicit `Instant`s, a count of 40 seen 30 s ago is the peak now and is gone 70 s later.

`router.rs`:

- [ ] Extend `compresses_text_but_not_zips` with a synthetic route answering `Content-Type: application/vnd.keepsake.thumbs`: no `Content-Encoding` under `Accept-Encoding: gzip`.

`zip.rs` (`#[cfg(test)] mod limit_tests`, using `crate::testing` only):

- [ ] `second_zip_by_the_same_guest_is_refused`: tunnel running, public router; the first zip (an original of a few hundred KB, so the 64 KB pipe fills and the producer waits while the body is not read; `zip_stops_when_client_disconnects` in `guest/tests.rs` shows how to add such a photo) is 200; a second POST with the same cookie and `Accept: text/html` is 429 with an HTML page containing "Your download is already running"; after the first body is dropped, the first guest's next zip is 200 (poll for up to 2 s).
- [ ] `many_guests_can_download_at_once`: twenty guests each hold an unread zip open; every one is 200.
- [ ] `zip_limit_is_off_without_the_tunnel`: tunnel stopped, two unread zips from one cookie are both 200.

`live.rs`:

- [ ] `live_reports_tunnel_load_only_while_the_free_link_runs`: `tunnel_load` is absent with the tunnel stopped; after starting the fake tunnel and holding 3 guards it is `{in_flight: 3, peak: ≥3, soft_limit: 150, cap: 200}`.
- [ ] Run `cargo test -p pf-server` and commit `feat: tunnel budget mode on the public listener`.

### Task 3: Thumbnail library (web, new files only)

**Context.** The guest page (Preact, `web/guest`) will load grid thumbnails in batches from `GET {base}/thumbs?ids=…` instead of one `<img>` request each. This task builds the library for that with injected dependencies and no changes to existing files; Task 5 wires it into the page. Thumbnails are kept per photo in the Cache API so a revisit downloads nothing, in one cache per event and "derivative revision" (a number that goes up when the owner rebuilds the event's thumbnails). The server's batch body is: `"KST1"`, then `count` as u16 big-endian, then `count` records of photo id (u64 big-endian), length (u32 big-endian, 0 meaning "not available") and that many JPEG bytes.

**Files:**
- Create: `web/guest/src/lib/thumbWire.ts`, `thumbWire.test.ts`
- Create: `web/guest/src/lib/thumbFetch.ts`, `thumbFetch.test.ts`
- Create: `web/guest/src/lib/thumbCache.ts`, `thumbCache.test.ts`
- Create: `web/guest/src/lib/thumbStore.ts`, `thumbStore.test.ts`

**Interfaces:**
- Consumes: `THUMB_BATCH_MAX`, `THUMB_BATCH_MAGIC` from `@photofinder/shared`; `ApiError`, `toError`, `isTransient`, `ThumbSink`, `ThumbBatchFetch`, `ThumbBatchOptions` from `../api` (all exist after Task 0).
- Produces:

```ts
// thumbWire.ts
export class ThumbParser {
  constructor(onThumb: (id: number, jpeg: Uint8Array | null) => void);
  /** Feed the next piece of the body. Throws on a wrong magic. */
  push(chunk: Uint8Array): void;
  /** True once the header and all `count` records have been delivered. */
  readonly done: boolean;
}

// thumbFetch.ts
/** `GET {base}/thumbs?ids=…` (plus `&v=<rev()>` when it is above 0), reporting each thumbnail as its bytes arrive. */
export function httpThumbBatch(base: string, rev: () => number): ThumbBatchFetch;

// thumbCache.ts
export const THUMB_CACHE_PREFIX = 'keepsake-thumbs-v1';
export interface ThumbCache {
  get(key: string): Promise<Blob | null>;
  put(key: string, jpeg: Blob): void;
  delete(keys: string[]): void;
}
/**
 * The Cache API store for one event at one derivative revision, named
 * `keepsake-thumbs-v1:<event>:<rev>`. Deletes that event's caches of other revisions.
 * Null when the browser has no Cache API or refuses to open it.
 */
export function openThumbCache(event: string, rev: number): Promise<ThumbCache | null>;
/** Deletes every stored thumbnail on this origin (every cache whose name starts with the prefix). Never rejects. */
export function clearThumbCache(): Promise<void>;

// thumbStore.ts
export const THUMB_BATCH_CONCURRENCY = 2;
export const FLUSH_DELAY_MS = 20;
export const ABSENT_RETRY_MS = [1000, 3000, 8000];
export const BACKOFF_BASE_MS = 1000;
export const BACKOFF_MAX_MS = 20_000;
export const RETRY_AFTER_MAX_MS = 30_000;

export interface ThumbStore {
  /** The object URL of a thumbnail already in memory, else null. */
  peek(id: number): string | null;
  /** Asks for a thumbnail; `cb` gets its object URL once. Call the returned function when the tile stops wanting it. */
  want(id: number, cb: (url: string) => void): () => void;
  /** Forgets these thumbnails, in memory and in the persistent cache. */
  evict(ids: Iterable<number>): void;
  /** Forgets everything, in memory and in the persistent cache, and drops pending work. */
  clear(): void;
  /** Revokes object URLs and stops timers; the persistent cache is kept. */
  dispose(): void;
}
export function createThumbStore(deps: {
  fetchBatch: ThumbBatchFetch;
  cache: Promise<ThumbCache | null>;
  /** Persistent-cache key for a photo: its single-thumbnail URL. */
  key(id: number): string;
  /** A failure that retrying will not fix (401, 403, another 4xx). */
  onFatal?(e: unknown): void;
}): ThumbStore;
```

Behaviour:

- **Parser:** buffers across chunk boundaries anywhere (inside the header, a record header or the bytes). Ids are read as two `getUint32` (`hi * 2 ** 32 + lo`). `len` 0 reports `null`.
- **Fetch:** `fetch(url, { credentials: 'same-origin', signal, cache: noStore ? 'no-store' : 'default' })`. A thrown `fetch` is `ApiError(0, 'network', …)` unless the signal aborted (rethrow the abort). A non-2xx is `await toError(res)`. Reads `res.body.getReader()` when present, else `arrayBuffer()`. Each record becomes `new Blob([bytes], { type: 'image/jpeg' })`. A body that ends before `parser.done`, or a read that rejects, is `ApiError(0, 'network', …)`. No retries here.
- **Cache:** `openThumbCache` resolves null when `globalThis.caches` is undefined or `caches.open` rejects. After opening, it lists `caches.keys()` and deletes every name that starts with `keepsake-thumbs-v1:<event>:` and is not the one just opened. `get` is `match` then `blob()`, null on any error. `put` stores `new Response(jpeg, { headers: { 'Content-Type': 'image/jpeg' } })`; errors are swallowed, and after the first failed `put` no more are attempted. `delete` and `clearThumbCache` swallow errors.
- **Store:**
  1. `want`: in memory, call `cb` and return a no-op. Otherwise add the subscriber. A new id is looked up in the persistent cache first (a hit goes to memory and notifies), and on a miss joins the queue.
  2. A flush is scheduled `FLUSH_DELAY_MS` after an id joins the queue and whenever a batch ends. A flush starts batches while fewer than `THUMB_BATCH_CONCURRENCY` are in flight, the queue has ids with subscribers, and no backoff is running. Each batch takes up to `THUMB_BATCH_MAX` such ids in the order they were asked for. Queued ids without subscribers are dropped.
  3. Batches are fetched with `noStore: true` when the persistent cache opened, else without it.
  4. A delivered thumbnail gets an object URL, goes to memory, notifies its subscribers and is `put` in the cache. An absent one is retried after `ABSENT_RETRY_MS[n]` while it still has subscribers, then left alone.
  5. A batch that rejects puts its undelivered ids back at the front of the queue. If `isTransient(e)` or `e.code === 'busy'`: wait `min(retryAfterSecs × 1000, RETRY_AFTER_MAX_MS) × (1 + 0.25 × random)` when the error carries a retry time, else `min(BACKOFF_MAX_MS, BACKOFF_BASE_MS × 2^(failures − 1)) × (0.5 + 0.5 × random)`; no batch starts until then; a success resets the failure count. It never gives up while an id has subscribers. Any other error calls `onFatal(e)` and stops until the next `want`.
  6. When no undelivered id of an in-flight batch has a subscriber, the batch is aborted through its `AbortController`. An abort is not a failure and starts no backoff.
  7. `evict` revokes the URLs, deletes the cache entries and forgets retry state. `clear` does that for everything, aborts in-flight batches and calls `clearThumbCache()`.

**Tests** (fake timers as in `components/RetryImg.test.tsx`; `Math.random` mocked to 0.5 or 1 where delays are asserted; `URL.createObjectURL` and `revokeObjectURL` stubbed, since jsdom has neither; a `fakeCache()` backed by a `Map`; a `fakeFetch()` that records calls and lets the test deliver records, resolve or reject):

- [ ] `thumbWire`: parses a two-record body fed whole; fed one byte at a time; an absent record; an id above 2^32; `done` false after a truncated body; throws on a wrong magic.
- [ ] `thumbFetch`: builds `…/thumbs?ids=1,2` at revision 0 and `…/thumbs?ids=1,2&v=3` at revision 3; passes `cache: 'no-store'` only with `noStore`; delivers records from a stubbed `Response`; maps a 429 HTML answer to `code: 'http_429'` and a JSON `busy` answer to `code: 'busy'` with `retryAfterSecs`; a short body rejects with `code: 'network'`.
- [ ] `thumbCache`: `openThumbCache` is null without `caches` and when `open` rejects; `put` then `get` round-trips a blob through a stubbed `caches`; a rejecting `put` does not throw and stops further puts; `a new revision opens a new cache and deletes the old one`: after `openThumbCache('asha', 0)` and `openThumbCache('asha', 1)` only `keepsake-thumbs-v1:asha:1` exists, and another event's cache is untouched; `clearThumbCache` removes them all.
- [ ] `collects wants into one batch`: 24 `want` calls in one tick cause one fetch with those 24 ids in order after 20 ms.
- [ ] `splits at 50 and runs two at once`: 120 wants cause two fetches (50 and 50); the third (20) starts when one ends.
- [ ] `serves memory and the persistent cache without a request`: a second `want` for a delivered id calls back with the same URL and no fetch; a new store over the same `fakeCache` serves it with no fetch.
- [ ] `works without a persistent cache`: with `cache` resolving null, thumbnails load and fetches are made without `noStore`.
- [ ] `drops a want cancelled before its batch is sent` and `aborts a batch nobody wants any more`: the id is not in the next fetch; the in-flight signal is aborted and the next batch starts without a backoff.
- [ ] `keeps what arrived before a dropped connection`: deliver 3 of 5, then reject with `network`; the 3 callbacks ran, and the retry asks only for the other 2.
- [ ] `backs off with jitter and honours Retry-After`: with `random` = 1, a `busy` error with `retryAfterSecs: 3` retries no earlier than 3000 ms; two `http_429` errors in a row wait 1000 then 2000 ms; with `random` = 0 the waits are halved; a tenth failure waits at most 20,000 ms and still retries.
- [ ] `starts no other batch while backing off`.
- [ ] `retries an absent thumbnail a few times`: retried after 1000, 3000 and 8000 ms, then not again.
- [ ] `reports a 401 as fatal and stops`: `onFatal` gets the error once and no retry is scheduled.
- [ ] `evict and clear`: URLs revoked, cache entries deleted, a later `want` fetches again.
- [ ] Run `npm --prefix web test -w guest` and commit `feat: thumbnail batch library for the guest page`.

### Task 4: Request discipline in existing code (web)

**Context.** The guest page reaches the server through a tunnel that allows 200 requests in flight. Three things in today's page waste slots: API retries from many phones fire at the same instant (no jitter); the photo viewer prefetches the next preview in parallel with the one being opened and never cancels it; and a preview keeps loading after the guest has swiped away. The server will also start answering 429 with the JSON code `busy` and a retry time when it is under load, which the page must treat like the tunnel's own 429. Finally, the owner can rebuild an event's thumbnails; `GET /event` then reports a higher `derivative_rev`, and image addresses must carry it so cached copies under the old address are not used.

**Files:**
- Modify: `web/guest/src/api.ts`, `api.test.ts`
- Modify: `web/guest/src/components/RetryImg.tsx`, `RetryImg.test.tsx`
- Modify: `web/guest/src/components/Viewer.tsx`
- Create: `web/guest/src/components/Viewer.test.tsx`

**Interfaces:**
- Consumes: `EventPublic.derivative_rev?: number` from `@photofinder/shared` (after Task 0).
- Produces: `retryWait(e: unknown, attempt: number): number` exported from `api.ts`; `thumbUrl` and `previewUrl` of `httpGuestApi` carrying `?v=<n>` when the revision is above 0.

Behaviour:

- `isOverloaded` is also true for `code === 'busy'` (so `isTransient` and the `BUSY` message cover it).
- `retryWait`: when the error carries `retryAfterSecs`, `retryDelay(e, attempt) × (1 + 0.25 × Math.random())`; otherwise `retryDelay(e, attempt) × (0.5 + 0.5 × Math.random())`. `withRetry` sleeps `retryWait`. `retryDelay` and `RETRY_DELAYS_MS` are unchanged, so the existing tests, which advance timers by the nominal delays, still pass.
- `httpGuestApi` keeps `let rev = 0`. Its `event()` sets `rev = ev.derivative_rev ?? 0` before returning. `thumbUrl(id)` and `previewUrl(id)` append `?v=${rev}` only when `rev > 0`. `downloadUrl`, `zipUrl` and `coverUrl` do not change. (Task 5 will pass `() => rev` to the batch fetch; leave `rev` reachable inside `httpGuestApi` for that.)
- `RetryImg`: an effect with empty dependencies captures the element and, on unmount only, removes its `src` attribute, which makes the browser drop a load still in progress. Not on a `src` change, where the new `src` is already in place.
- `Viewer`: replace the unconditional `new Image().src = previewUrl(next.id)`. The next photo's preview is prefetched only once `loadedId === photo.id`. The `Image` and its photo id are kept in a ref. When the viewer shows a photo other than the prefetched one, and when the viewer closes, the prefetch is cancelled with `img.src = ''`. Moving to the prefetched photo keeps it. The `onNeedMore` call near the end of the loaded list stays where it is.

**Tests:**

- [ ] `api.test.ts`: `isOverloaded` and `isTransient` are true for `new ApiError(429, 'busy', '', 2)`; `errorMessage` gives the `BUSY` text for it; `spreads retries of API reads`: with `Math.random` mocked to 0 and to 1, `retryWait(new ApiError(429, 'http_429', ''), 0)` is 250 and 500, and `retryWait(new ApiError(429, 'busy', '', 3), 0)` is 3000 and 3750; `image addresses carry the revision after a rebuild`: with `fetch` stubbed to answer `/event` with `derivative_rev: 4`, after `await api.event()` `thumbUrl(7)` is `/e/e/api/photos/7/thumb?v=4` and `previewUrl(7)` is `/e/e/api/photos/7/preview?v=4`; with `derivative_rev: 0` or absent they have no query.
- [ ] `RetryImg.test.tsx`: `drops a load in progress when unmounted`: after unmount the captured element has no `src`; re-rendering with a new `src` keeps the new `src`.
- [ ] `Viewer.test.tsx` (stub `Image` with a class that records `src` assignments): `prefetches the next preview only after the current one loads`; `cancels the prefetch when the guest goes back instead`; `keeps the prefetch when the guest moves to that photo`; `cancels the prefetch on close`.
- [ ] Run `npm --prefix web test -w guest` (all existing tests pass unchanged) and commit `feat: one preview at a time, jittered retries, revision in image addresses`.

### Task 8: Load card in "Live now" (admin web)

**Context.** The owner's dashboard (`web/admin`, Preact) has a "Live now" screen that polls `GET /admin/api/live` every 5 s and shows three stat cards. The free public link allows 200 requests in flight; the server now reports how many guest requests are in flight in an optional field `tunnel_load`, present only while the free link is running. This task shows it.

**Files:**
- Modify: `web/admin/src/screens/Live.tsx`
- Modify: `web/admin/src/mock.ts` (the mock `live()` returns a `tunnel_load` that moves, for example `in_flight` 20 to 60, `peak` above it, `soft_limit: 150`, `cap: 200`)
- Create: `web/admin/src/screens/Live.test.tsx`

**Interfaces:** Consumes `LiveStatus.tunnel_load?: TunnelLoad` with `TunnelLoad { in_flight: number; peak: number; soft_limit: number; cap: number }` from `@photofinder/shared`.

Behaviour: when `d.tunnel_load` is present, a fourth card in the `stats` row, in the style of the three existing cards:

- label `Free link load`
- value `37 of 200 requests`, `data-testid="tunnel-load"`
- small line `Highest in the last minute: 112.`
- when `in_flight >= soft_limit`, the small line reads `Busy: photos are waiting a moment before they load.` instead

No card when the field is absent.

**Tests** (`Live.test.tsx`, rendering the screen the way `app.test.tsx` does for `#/live`):

- [ ] `shows the free link load while the link runs`: `tunnel_load: { in_flight: 37, peak: 112, soft_limit: 150, cap: 200 }` renders `37 of 200 requests` and `Highest in the last minute: 112.`
- [ ] `says when photos are waiting`: `in_flight: 150` renders the `Busy` line.
- [ ] `hides the card when the free link is off`: no `tunnel-load` element without the field.
- [ ] Run `npm --prefix web run build; npm --prefix web test -w admin` (the existing live test passes unchanged) and commit `feat: show free link load in Live now`.

### Task 9: Phone cover

**Context.** The guest landing page shows the event's cover photo, served without a session by `GET /e/{slug}/api/cover` (`crates/pf-server/src/guest/event.rs`). It is the 1920 px preview, about 450 KB, but on a phone the page shows it in a box about 104 × 112 CSS px. Every new guest downloads it through the owner's home uplink. This task adds a 720 px wide copy and makes phones ask for it. The copy must be wider than 700 px because `Landing.tsx` changes layout when an image is narrower than the viewport, and phones are the viewports up to 700 px (`Landing.css`).

**Files:**
- Modify: `crates/pf-server/src/guest/event.rs` (tests in the file)
- Modify: `web/guest/src/screens/Landing.tsx`
- Create: `web/guest/src/screens/Landing.test.tsx`

**Interfaces:**
- Consumes: `pf_core::config::{COVER_PHONE_WIDTH, PREVIEW_QUALITY, MAX_DECODE_PIXELS}`; `pf_imaging::{decode_oriented, resize_long_edge, encode_derivative}`; `pf_indexer::{cache_paths, cover_path, cover_dir}`; `GuestApi.coverUrl(size?: 'phone')` (all exist after Task 0).
- Produces: `GET /cover?size=phone`.

Server behaviour (`event.rs`):

- `cover` also takes `Query<CoverQuery>` with `size: Option<String>`. Any value other than `phone` behaves like no value. The existing checks (event found, cover set, not closed, `get_shared_photo`) run first for both sizes and are not changed.
- For `phone`: the file is `cover_path(&state.cache_dir(), event_id, photo_id)`. If it exists, serve it with `serve_file` and `public, max-age=300`. Otherwise take a process-wide `tokio::sync::Mutex<()>` (a `static`), check again, and on the blocking pool: read the preview file (`cache_paths(..).1`), `decode_oriented(&bytes, MAX_DECODE_PIXELS)`; if its width is at most `COVER_PHONE_WIDTH`, make nothing and serve the preview; else `resize_long_edge` to the long edge that gives a width of 720 (720 for landscape, `round(720 × height / width)` for portrait), `encode_derivative(&small, PREVIEW_QUALITY)`, remove every other file in `cover_dir`, write to `<photo id>.jpg.tmp` and rename.
- Any failure while making the file is logged and the full preview is served.

Web behaviour (`Landing.tsx`): once per mount, `const phone = typeof window.matchMedia === 'function' && window.matchMedia('(max-width: 700px)').matches`, and the cover `RetryImg` uses `api.coverUrl(phone ? 'phone' : undefined)`. Nothing else changes; the inset check keeps reading `naturalWidth`.

**Tests:**

`event.rs` (`#[cfg(test)]`, using `crate::testing`; seeded photos are 300 × 200, so for the large case overwrite the cached preview at `cache_paths(..).1` with `pf_imaging::encode_jpeg` of a 1500 × 1000 image, and of a 1000 × 1500 image for portrait; set the cover with `update_event`):

- [ ] `phone_cover_is_720_wide`: `GET /cover?size=phone` is 200 `image/jpeg` with `public, max-age=300`; it decodes to 720 × 480; the file exists at `cover_path(..)`; a second request returns the same bytes. The portrait case decodes to 720 × 1080.
- [ ] `small_preview_is_served_as_is`: with the seeded 300 px preview the body equals the preview file and no `cover` folder is created.
- [ ] `phone_cover_follows_the_cover_rules`: 404 when no cover is set, when the event is closed, and when the cover photo is excluded after the file was made; each 404 body equals the one `/cover` gives.
- [ ] `changing_the_cover_replaces_the_stored_file`: after setting another photo as cover and one request, the folder holds only the new id's file.
- [ ] `a_deleted_cover_folder_is_made_again`: remove `cover_dir`, request again: 200 and the file is back (this is what a rebuild relies on).
- [ ] `plain_cover_is_unchanged`: `/cover` and `/cover?size=other` both equal the preview file.
- [ ] `thirty_first_requests_make_one_file`: thirty concurrent requests all answer 200 with identical bytes.
- [ ] The existing `cover_is_public_only_when_set` (in `guest/tests.rs`) passes unchanged.

`Landing.test.tsx` (mock with `coverUrl: (size) => (size === 'phone' ? 'data:,phone' : 'data:,full')` and `has_cover: true`):

- [ ] `asks for the phone cover on a narrow screen`: with `matchMedia` stubbed to match, the cover `<img>` has `src="data:,phone"`.
- [ ] `asks for the full cover on a wide screen and without matchMedia`.
- [ ] Run `cargo test -p pf-server guest::event` and `npm --prefix web test -w guest`; commit `feat: phone-sized cover on the landing page`.

### Task 10: Smaller JPEGs (4:2:0 and optimised Huffman tables)

**Context.** Keepsake writes a 400 px thumbnail (quality 80) and a 1920 px preview (quality 85) for every photo when it is indexed. Both go to guests' phones over a home uplink, so their size is the main cost of the gallery. Today they are encoded by the `image` crate: baseline, standard Huffman tables, full-resolution colour (4:4:4). The owner has accepted 4:2:0 colour subsampling for these files. Measured on 16 large photos, 4:2:0 with optimised Huffman tables at the same quality tables is 30% smaller for previews and 29% for thumbnails. The function to change is `encode_derivative` in `crates/pf-imaging/src/encode.rs`, which Task 0 added as a copy of `encode_jpeg` and which `make_derivatives` and the phone cover call. Originals and the full-size JPEG copies of HEIC photos must not change, so `encode_jpeg` and `encode_full_jpeg` stay exactly as they are.

**Files:**
- Modify: `Cargo.toml` (workspace dependency `jpeg-encoder = "0.6.1"`), `Cargo.lock`
- Modify: `crates/pf-imaging/Cargo.toml` (`jpeg-encoder.workspace = true`)
- Modify: `crates/pf-imaging/src/encode.rs` (the body of `encode_derivative` and the doc comments)
- Modify: `crates/pf-imaging/tests/imaging.rs`

**Interfaces:** `pf_imaging::encode_derivative(img: &RgbImage, quality: u8) -> Result<Vec<u8>>` keeps its signature. `make_derivatives`, `encode_jpeg` and `encode_full_jpeg` keep theirs; the last two keep their bodies.

Behaviour of `encode_derivative`: `jpeg_encoder::Encoder::new(&mut out, quality.clamp(1, 100))`, `set_sampling_factor(SamplingFactor::F_2_2)` (4:2:0), `set_optimized_huffman_tables(true)`, progressive left off (it makes files larger with this encoder), then `encode(img.as_raw(), width as u16, height as u16, ColorType::Rgb)`. An image wider or taller than 65,535 px is `Error::Image`. Errors map to `Error::Image("cannot encode JPEG: …")` as today. No EXIF, no ICC profile. `jpeg-encoder` scales the standard quantisation tables by quality the same way the `image` crate does, which the first test checks.

**Tests** (`tests/imaging.rs`; build a deterministic 640 × 480 test image with smooth gradients plus pseudo-random brightness noise, so it behaves like a photograph):

- [ ] `derivatives_use_420_and_todays_quality_tables`: for qualities 80 and 85, the DQT segments of `encode_derivative`'s output equal those of `encode_jpeg`'s; the frame header is SOF0 (baseline); the sampling factors are 2×2 for the first component and 1×1 for the other two; there is no APP1 or APP2 segment; it decodes to 640 × 480.
- [ ] `odd_sizes_keep_their_dimensions`: a 401 × 267 image decodes to 401 × 267.
- [ ] `derivatives_are_smaller`: for the test image at both qualities, `encode_derivative`'s output is at least 15% smaller than `encode_jpeg`'s.
- [ ] `oversized_image_is_an_error_not_a_panic`: a 70,000 × 1 image gives `Error::Image`.
- [ ] `originals_encoder_is_untouched`: `encode_jpeg`'s output for the test image still has sampling factors 1×1 for all components (guards against changing the wrong function).
- [ ] Every existing test in the workspace passes unchanged (`cargo test --workspace`).
- [ ] Measure and record in the commit message: total bytes of thumbnails and previews for the sample event (`PF_ASSETS_DIR`) indexed before and after, and the indexing time before and after using the timing method in `docs/eval-baseline.md`. Expected: about 30% smaller. If the total is less than 20% smaller or indexing is more than 10% slower, stop and report instead of merging.
- [ ] Commit `perf: 4:2:0 and optimised Huffman tables for thumbnails and previews`.

### Task 11: Narrower fonts and a smaller selfie upload

**Context.** Every new guest downloads the web fonts through the owner's home uplink: DM Sans (36,932 bytes) always, and Fraunces (67,304 bytes) in three of the four themes. Both are variable fonts covering every weight from 100 up, while the CSS only uses weights 400 to 790. Limiting the weight range, with the same glyphs, was measured at about 21,100 and 58,500 bytes. Separately, the guest page scales a selfie to 1280 px before uploading it, though the server looks for the face at 640 px; 800 px is enough.

**Files:**
- Replace: `web/shared/src/fonts/dm-sans-latin-wght-normal.woff2`, `web/shared/src/fonts/fraunces-latin-standard-normal.woff2`
- Modify: `web/shared/src/tokens.css` (the two `@font-face` weight ranges)
- Modify: `web/guest/src/lib/selfie.ts`, `web/guest/src/lib/selfie.test.ts`
- Create: `web/guest/src/lib/fonts.test.ts`

Fonts:

- [ ] Search `web/guest/src`, `web/admin/src` and `web/shared/src` for every `font-weight` and `font:` shorthand, and note the lowest and highest weight used with `var(--sans)` and with `var(--serif)`/`var(--display)`. In the default theme `--display` is DM Sans, so serif weights count for DM Sans too. Expected from the guest CSS today: 400 to 790. If either app uses a weight outside 400 to 800 (DM Sans) or 600 to 800 (Fraunces), widen that range to cover it.
- [ ] In a scratch folder outside the repository, run `subset-font` 2.x once per file with `targetFormat: 'woff2'`, `variationAxes: { wght: { min, max } }`, and a text containing every code point of the Fontsource "latin" range (U+0000-00FF, U+0131, U+0152-0153, U+02BB-02BC, U+02C6, U+02DA, U+02DC, U+0304, U+0308, U+0329, U+2000-206F, U+20AC, U+2122, U+2191, U+2193, U+2212, U+2215, U+FEFF, U+FFFD), so no glyph is lost. This is a one-off, like the committed test fixtures; nothing is added to `package.json`.
- [ ] Replace the two files and set the `@font-face` descriptors to the new ranges (`font-weight: 400 800;` and `font-weight: 600 800;`).
- [ ] `fonts.test.ts` (reads the files with `node:fs`): DM Sans is under 24,000 bytes and Fraunces under 61,000 bytes; `tokens.css` declares the two ranges.
- [ ] Build both apps and compare the landing page, gallery and dashboard headings with the previous build in each of the four themes: no heading may look bolder or lighter (a browser fakes a weight that is outside the file's range).

Selfie:

- [ ] `selfie.ts`: `SELFIE_LONG_EDGE = 800`, `SELFIE_QUALITY = 0.85`.
- [ ] `selfie.test.ts`: add `uploads at most 800 px`: `fitWithin(4000, 3000, SELFIE_LONG_EDGE)` is `{ w: 800, h: 600 }`. The existing cases pass explicit sizes and stay as they are.
- [ ] Check on the sample event: the same five selfies find the same photos before and after at the default setting.
- [ ] Run `npm --prefix web run build; npm --prefix web test` and commit `perf: narrower font files and a smaller selfie upload`.

### Task 12: Rebuild job and admin route

**Context.** Keepsake writes each photo's thumbnail and preview once, at indexing time, to `<data>/cache/<event>/thumb/<id>.jpg` and `.../preview/<id>.jpg` (`pf_indexer::cache_paths`). The encoder is changing to produce files about 30% smaller, and events that are already indexed need their files made again without re-running face detection and without changing photo ids. Guests may be browsing while this runs, and their phones cache images for a year, so each event has a `derivative_rev` number (already in the database and sent to guests in `GET /event`; guests put it in image addresses) that this job raises when it has replaced files. The indexing job for an event lives in `crates/pf-indexer/src/manager.rs` (`IndexManager`, one background job per event, `Job`, `Cancel`, `Progress`), with its per-photo work in `worker.rs`; read both first and follow their patterns for worker threads, cancellation and waiting on the inference gate (`ctx.gate.wait_idle()`), so selfie searches go first. The admin routes for indexing are in `crates/pf-server/src/admin/indexing.rs`.

**Files:**
- Create: `crates/pf-indexer/src/rebuild.rs`; modify `crates/pf-indexer/src/{manager.rs,worker.rs,lib.rs}`
- Create: `crates/pf-indexer/tests/rebuild.rs`
- Create: `crates/pf-server/src/admin/rebuild.rs` (tests in the file); modify `crates/pf-server/src/admin/mod.rs` (`mod rebuild;` and the route) and `crates/pf-server/src/admin/indexing.rs` (map `rebuild_running`)

**Interfaces:**
- Consumes: `pf_core::api::{RebuildState, RebuildStatus, RebuildAction, RebuildCommand}`; `Store::{list_photo_files, get_event, bump_derivative_rev}`; `pf_imaging::{load_photo, make_derivatives}`; `pf_indexer::{cache_paths, cover_dir}` (all exist after Task 0).
- Produces: the three `IndexManager` methods in "Shared contract" and the admin routes `GET` and `POST /events/{id}/rebuild`.

Behaviour of the job:

1. `rebuild(event)`: `Err(NotFound)` for an unknown event; `Err(Invalid("indexing_running"))` if the event's indexing job is running or winding down; a no-op if a rebuild is already running; otherwise spawn the job. `start(event)` returns `Err(Invalid("rebuild_running"))` while a rebuild is running. Both checks are made while holding the manager's `jobs` lock, so a rebuild and an indexing start arriving together cannot both pass. A paused or finished indexing job does not block a rebuild.
2. The job first deletes leftover `*.jpg.tmp` files in the event's `thumb` and `preview` folders, then lists the event's photos with `list_photo_files` (shared or not) and sets `total`.
3. For each photo, on `threads` blocking workers, waiting on the gate before each one:
   - The source is `<event photo_dir>/<rel_path>`. If it is not a regular file whose size and modified time (in ms) equal the row's `file_size` and `mtime_ms`, count it as skipped.
   - `pf_imaging::load_photo(&path)`, then `make_derivatives(&photo.image)`. A decode or encode error counts as skipped.
   - Write the thumbnail and the preview each to `<final name>.tmp` in the same folder, `sync_all`, and rename over the final name. If a rename fails, retry three times 50 ms apart; if it still fails, remove the `.tmp`, leave the old file, and count the photo as skipped. A photo counts as rebuilt when both files were replaced.
   - Add one to `done` either way.
4. `cancel_rebuild` makes workers stop after their current photo; the state ends `Cancelled`.
5. When the run ends for any reason (done, cancelled, error) and at least one file was replaced: remove `cover_dir(cache, event)` (ignore "not found") and call `bump_derivative_rev(event)`. If nothing was replaced, change nothing.
6. `rebuild_status`: `Idle` with zeros when no run exists for the event; otherwise the live or final counts. `message` is set only for `Error`.
7. `forget(event)` (called before an event is deleted) also cancels a rebuild and waits for it.
8. The HEIC full-size copies (`full/<id>.jpg`), the database rows and the search index are never touched.

Behaviour of the routes (`admin/rebuild.rs`, admin session required, 404 for an unknown event as the indexing routes do with `load_event`):

- `GET /events/{id}/rebuild`: `RebuildStatus`.
- `POST /events/{id}/rebuild` with `RebuildCommand`: `start` takes `event_op_lock` like the indexing start, calls `state.indexer.rebuild(id)` and maps `Invalid("indexing_running")` to 409 `indexing_running` with the message in the HTTP table; `cancel` calls `cancel_rebuild`. Both answer the new `RebuildStatus`.
- In `indexing.rs`, `IndexAction::Start` maps `Invalid("rebuild_running")` to 409 `rebuild_running` with the message in the HTTP table.

**Tests:**

`crates/pf-indexer/tests/rebuild.rs` (build an event the way `tests/indexer.rs` does, with a fake analyzer; index it; then):

- [ ] `rebuild_replaces_every_thumbnail_and_preview`: overwrite the cached thumbnail and preview of each photo with marker bytes; run a rebuild and wait for `Done`; every file is a decodable JPEG again with the expected dimensions; `total == done`, `skipped == 0`; the event's `derivative_rev` went from 0 to 1; photo ids and face counts are unchanged.
- [ ] `changed_or_missing_sources_are_skipped`: delete one source and rewrite another with different content; after the rebuild those two photos still hold the marker bytes, `skipped == 2`, the others are rebuilt, and the revision went up by one.
- [ ] `nothing_replaced_leaves_the_revision_alone`: with every source deleted, the run ends `Done` with `skipped == total` and the revision unchanged.
- [ ] `rebuild_and_indexing_exclude_each_other`: with an analyzer that blocks (as the queue tests in `tests/indexer.rs` do), `rebuild` during indexing is `Err(Invalid("indexing_running"))`; with a rebuild held mid-run, `start` is `Err(Invalid("rebuild_running"))`; after each finishes the other starts normally.
- [ ] `cancel_stops_and_still_bumps_the_revision`: cancel after the first photo; the state ends `Cancelled`, `done < total`, and the revision went up by one.
- [ ] `files_are_always_complete_while_rebuilding`: a reader thread loops over the thumbnail paths during a rebuild, reading each file whole; every read is either the marker bytes or a complete JPEG (starts with `FF D8`, ends with `FF D9`), never anything else and never a missing file.
- [ ] `rebuild_clears_the_phone_cover`: create a file in `cover_dir`; after a rebuild that replaced files the folder is gone.
- [ ] `forget_cancels_a_rebuild`.

`admin/rebuild.rs` (using `crate::testing`; the harness seeds PNG sources, so a rebuild can decode them; a photo seeded as "converted" has a fake source and is skipped):

- [ ] `rebuild_route_runs_and_reports`: `POST {"action":"start"}` answers `running` or `done`; polling `GET` reaches `done` with `total` equal to the event's photo count; `GET /e/alpha/api/event` then reports `derivative_rev: 1`.
- [ ] `rebuild_requires_admin_and_a_known_event`: 401 without the admin cookie, 404 for an unknown id.
- [ ] `start_is_refused_while_the_other_job_runs`: 409 `indexing_running` and 409 `rebuild_running` with the two messages.
- [ ] Run `cargo test -p pf-indexer` and `cargo test -p pf-server admin::`; commit `feat: rebuild an event's thumbnails and previews in the background`.

---

# Wave 2 (parallel)

### Task 5: Guest page integration (web)

**Context.** Task 3 built a thumbnail library (`lib/thumbStore.ts`, `thumbCache.ts`, `thumbFetch.ts`) that loads many thumbnails in one request and keeps them per photo in the Cache API. Task 4 made `httpGuestApi` remember the event's `derivative_rev` (a number that goes up when the owner rebuilds thumbnails) in a local `rev`. This task makes the gallery use the library: tiles get object URLs from the store instead of loading `…/photos/{id}/thumb` themselves. The mock API (`mock.ts`) has no batch method, and tiles must keep working with it through today's `RetryImg` + `thumbQueue` path, which is also the fallback for old browsers.

**Files:**
- Modify: `web/guest/src/api.ts` (one line in `httpGuestApi`: `thumbs: httpThumbBatch(base, () => rev)`)
- Create: `web/guest/src/components/Thumb.tsx`
- Modify: `web/guest/src/components/PhotoGrid.tsx`, `Viewer.tsx`
- Modify: `web/guest/src/screens/Gallery.tsx`
- Modify: `web/guest/src/app.tsx`
- Create: `web/guest/src/thumbs.test.tsx`

**Interfaces:**
- Consumes: `createThumbStore`, `ThumbStore` from `lib/thumbStore`; `openThumbCache(event: string, rev: number)`, `clearThumbCache()` from `lib/thumbCache`; `httpThumbBatch(base, rev)` from `lib/thumbFetch`; `GuestApi.thumbs?`, `GuestApi.thumbUrl`, `EventPublic.derivative_rev?`.
- Produces:

```tsx
// Thumb.tsx
interface Props {
  id: number;
  store: ThumbStore;
  alt: string;
  class?: string;
  'aria-hidden'?: 'true';
  /** Skip the near-screen check (the viewer's placeholder is always on screen). */
  eager?: boolean;
  onLoad?: (e: Event) => void;
}
export function Thumb(props: Props): JSX.Element;
```

Behaviour:

- `Thumb` renders one `<img>`, with `src` from `store.peek(id)` at first. Unless `eager`, an `IntersectionObserver` with the same `300px 0px` margin as `RetryImg` calls `store.want` when the image comes near the screen and the returned cancel function when it leaves before its URL arrived. Without `IntersectionObserver` it wants at once. It cancels on unmount. If the `<img>` fires `error`, it evicts the id and wants it once more.
- `app.tsx` creates the store once the event is known, with `useMemo` keyed on the api, the event's slug and its `derivative_rev`, when `api.thumbs` exists: `fetchBatch: api.thumbs`, `cache: openThumbCache(event.slug, event.derivative_rev ?? 0)`, `key: api.thumbUrl`, `onFatal: onSessionError`. Otherwise the store is `null`. It disposes a store when it is replaced and when the app unmounts. It calls `store.clear()` in `onSessionError` when the status is 401 or the code is `event_closed`, and in `onEntered`; with no store it calls `clearThumbCache()` at those points. The store and `onSessionError` refer to each other, so the store reaches the handler through a ref. The store is passed to `Gallery`.
- `Gallery` passes the store to `PhotoGrid` and `Viewer`. In `syncShared`, the loaded items missing from the fresh id list are passed to `store.evict`.
- `PhotoGrid` renders `<Thumb id store alt="" onLoad={markLoaded} />` when it has a store and today's `<RetryImg src={thumbUrl(p.id)} queue={thumbQueue} …>` when it does not. The tile markup, the `is-loaded` class and the test ids are unchanged.
- `Viewer` renders the blurred placeholder as `<Thumb eager class="viewer-thumb" …>` when it has a store, else as today.

**Tests** (`thumbs.test.tsx`, using `mockGuestApi({ …, thumbs })` with a recording fake, the `FakeIO` pattern of `app.test.tsx`, a `Map`-backed `caches` stub, and `URL.createObjectURL` stubbed):

- [ ] `loads the first screen in one batch`: a signed-in guest with 24 photos; firing the observers gives one `thumbs` call with 24 ids, and every tile's `<img>` gets a `blob:` `src`.
- [ ] `a reload asks for nothing it already holds`: unmount, render again over the same `caches` stub: no `thumbs` call, tiles have a `src`.
- [ ] `a rebuild makes the page fetch again`: fill the `caches` stub at revision 0, then render with the event reporting `derivative_rev: 1`: `thumbs` is called, the revision-0 cache is gone and a revision-1 cache exists.
- [ ] `drops the stored thumbnail of a withdrawn photo`: after a heartbeat with a new exclusion revision and a `photoIds` answer without photo 3, the tile is gone and the `caches` stub has no entry for photo 3's key.
- [ ] `a 401 from a batch signs the guest out and clears the cache`: `thumbs` rejects with `ApiError(401, 'signed_out', '')`; the sign-in form shows the host-signed-out notice and the `caches` stub is empty.
- [ ] `entering clears thumbnails kept from an earlier guest`.
- [ ] `the viewer placeholder reuses the tile's thumbnail`: opening a loaded photo causes no further `thumbs` call.
- [ ] `tiles fall back to single requests without a batch API`: with the plain mock, tiles use `api.thumbUrl(id)` as before.
- [ ] Run `npm --prefix web run build; npm --prefix web test` (every existing test passes unchanged) and commit `feat: guest gallery loads thumbnails in batches`.

### Task 13: Rebuild thumbnails in the dashboard (admin web)

**Context.** The server can make an event's thumbnails and previews again in the background (smaller files after an encoder change). The owner starts it from the dashboard (`web/admin`, Preact). The event's Indexing tab is `components/IndexPanel.tsx`, which polls the index status with `usePoll` and has Start/Pause buttons; follow its patterns and styles. A rebuild cannot run while indexing runs and the reverse; the server answers 409 with code `indexing_running` or `rebuild_running` and a message. After a rebuild, guests' phones download every photo again at the new size on their next visit, so the owner must be told before starting.

**Files:**
- Modify: `web/admin/src/api.ts` (two methods on the admin API)
- Modify: `web/admin/src/mock.ts` (mock rebuild that counts up to `done`)
- Create: `web/admin/src/components/RebuildThumbs.tsx`, `RebuildThumbs.test.tsx`
- Modify: `web/admin/src/components/IndexPanel.tsx` (render the component; disable Start while a rebuild runs)

**Interfaces:**
- Consumes from `@photofinder/shared`: `RebuildStatus { state: 'idle' | 'running' | 'done' | 'cancelled' | 'error'; total: number; done: number; skipped: number; message: string | null }`, `RebuildAction = 'start' | 'cancel'`.
- Produces on the admin API: `rebuildStatus(id: number): Promise<RebuildStatus>` (`GET /events/{id}/rebuild`) and `rebuildCommand(id: number, action: RebuildAction): Promise<RebuildStatus>` (`POST /events/{id}/rebuild` with `{ action }`).

Behaviour of `RebuildThumbs` (props: the event and whether indexing is busy), shown under the index panel when the event has at least one indexed photo:

- Idle: a secondary button `Rebuild thumbnails` and the line `Makes the thumbnails and previews again with the current settings. Original photos are not changed.` The button is disabled while indexing is scanning or running, with the reason `Wait for indexing to finish first.`
- Clicking opens the app's existing confirmation dialog (`components/Dialog.tsx`) with the text `Guests keep seeing photos while this runs. Afterwards their phones download the photos again in the new, smaller size, so do this before you share the link if you can.` and the actions `Rebuild` and `Cancel`.
- Running: `Rebuilding thumbnails… 120 of 3,000` with a `Cancel` button, polled every second.
- Done: `Thumbnails rebuilt · 3,000 photos` and, when `skipped > 0`, `· 12 skipped because the file changed or is missing. Rescan the folder to pick those up.`
- Cancelled: `Rebuild cancelled · 120 of 3,000 done`. Error: `Rebuild stopped: <message>`.
- A 409 from `start` shows the server's message.
- `IndexPanel`: while the rebuild status is `running`, the Start/Rescan button is disabled with the reason `Thumbnails are being rebuilt.`

**Tests** (`RebuildThumbs.test.tsx`, with the mock admin API and fake timers as `IndexPanel.test.tsx` does):

- [ ] `asks before starting and shows progress`: clicking the button shows the dialog text; confirming calls `rebuildCommand(id, 'start')`; the progress line follows the polled status; `done` renders the result line.
- [ ] `reports skipped photos`.
- [ ] `can be cancelled`: `Cancel` calls `rebuildCommand(id, 'cancel')` and the cancelled line shows.
- [ ] `is disabled while indexing runs` and `disables Start while rebuilding`.
- [ ] `shows the server's refusal`: a 409 `indexing_running` shows its message.
- [ ] Run `npm --prefix web run build; npm --prefix web test -w admin` (existing tests pass unchanged) and commit `feat: rebuild thumbnails from the dashboard`.

---

# Wave 3 (parallel)

### Task 6: End-to-end test and smoke checklist

**Context.** `web/e2e/tests/smoke.spec.ts` is one Playwright file whose tests run in order and share an admin page and a guest page. Grid tiles now show `blob:` URLs loaded in batches from `/api/thumbs?ids=…`; the landing page asks phones for `/api/cover?size=phone`; and the dashboard has a "Rebuild thumbnails" action after which image addresses carry `?v=1`. `docs/smoke-test.md` is the manual checklist.

**Files:**
- Modify: `web/e2e/tests/smoke.spec.ts`
- Modify: `docs/smoke-test.md`

- [ ] In the test that today asserts the first tile's `src` matches `/\/photos\/\d+\/thumb$/` (about line 207), assert `/^blob:/` instead and update the comment. This is one of the two accepted changes to existing assertions.
- [ ] Add `guest: thumbnails travel in batches and are kept on the device`: record page requests with `guest.on('request', …)`; reload and open "All photos"; expect at least 12 tiles with `img.is-loaded`, at most 3 requests whose URL contains `/api/thumbs?ids=`, and none matching `/photos/\d+/thumb`; then reload again and expect loaded tiles with zero `/api/thumbs` requests (the Cache API works on `http://localhost`).
- [ ] In the exclusion test, after the tile disappears, also expect `GET ${api}/thumbs?ids=${first},${second}` to answer 200 with `cache-control: private, no-store` and a body whose first record has length 0 (read the 6-byte header and the first 12-byte record header).
- [ ] Add `guest: a phone asks for the phone cover`: with a cover set and a 390 × 844 viewport, the landing page requests `/api/cover?size=phone` and not `/api/cover` alone; at 1280 × 800 it requests `/api/cover`.
- [ ] Add, as the **last** test in the file (earlier tests assert image addresses without `?v=`): `admin: rebuilding thumbnails keeps the gallery up and refreshes phones`: with the guest gallery open, click "Rebuild thumbnails" and confirm; the progress line appears and ends with "Thumbnails rebuilt"; the guest page still shows loaded tiles throughout; `GET ${api}/event` reports `derivative_rev: 1`; after a guest reload a batch request contains `&v=1`, and opening a photo requests `/preview?v=1`.
- [ ] `docs/smoke-test.md`: steps X1 and X3 take the single-thumbnail address from "Open image in new tab", which is now a `blob:` address. Change them to read the photo's number from the tile (`data-photo-id` in the inspector) and type `…/api/photos/<n>/thumb` by hand. This is the second accepted change. Add a section "Tunnel budget": with DevTools Network open, the gallery's first screen shows one `thumbs?ids=` request, a reload shows none, opening a photo shows one `preview` request followed by a second only after the first finishes, and with the free link running "Live now" shows `n of 200 requests`. Add a section "Rebuild thumbnails": start it with a guest window open, watch progress, confirm the guest window keeps working, reload it and confirm image requests carry `v=1` and the files in `data\cache\<event>\thumb` are smaller than before.
- [ ] Run the Playwright suite as `web/e2e` documents and commit `test: e2e for batches, the phone cover and rebuilds`.

### Task 7: README and notices

**Context.** `README.md` tells the owner what the free public link can take and how to prepare for the event. Several facts changed: phones load a screen of thumbnails in one request; "Live now" shows how busy the free link is; a guest can run one zip at a time; thumbnails and previews are about 30% smaller (4:2:0 colour), which also makes "smaller copies" downloads smaller, while original photos are never changed; and events indexed before this version need "Rebuild thumbnails" once to get the smaller files. Plain sentences, no em dashes.

**Files:**
- Modify: `README.md`
- Modify: `THIRD-PARTY-NOTICES.md`

- [ ] Rewrite the bullet "It carries about 200 requests at the same moment" under "Sharing with the public link" and the bullet "Decide which link to use" under "Before and on the day of the event": each phone loads a screen of thumbnails in one request, so the free link takes on the order of a hundred guests opening the gallery in the same few seconds; beyond that, images wait a moment and load by themselves; **Live now** shows how busy the free link is ("37 of 200 requests"); a guest can run one zip download at a time; many guests downloading zips at once share your upload speed and slow the gallery for everyone, so prefer smaller copies for a big event; the permanent link has none of these limits. Keep the dress-rehearsal advice and add "watch Live now while the phones load". Use measured numbers from the dress rehearsal if they are available and differ.
- [ ] Add a short part on **Rebuild thumbnails** (Indexing tab) to "Before and on the day of the event", under "A few days before": if the event was indexed with an earlier version, run it once so guests get the smaller files; it leaves the original photos alone; guests can keep browsing while it runs; do it before sharing the link, because afterwards every phone downloads the photos again.
- [ ] Where the README describes download modes, add that smaller copies are about 30% smaller than before and originals are sent exactly as they are in the folder.
- [ ] Add one line to Troubleshooting for "Your download is already running".
- [ ] `THIRD-PARTY-NOTICES.md`: under "Bundled web fonts", say the two files are limited to the weights the apps use. Add the notice the IJG licence asks for ("this software is based in part on the work of the Independent JPEG Group") with the `jpeg-encoder` crate named.
- [ ] Commit `docs: public link capacity, Live now load, rebuild thumbnails, notices`.

---

## 5. Measurements and risks

### Measured for this plan (2026-12-07)

All with throwaway programs in a scratch folder; nothing in the repository was changed.

- **V1. Cloudflare's edge does not cache quick-tunnel responses.** A quick tunnel to a dummy local server, each URL requested three times: `/_g/assets/app-abc123.js` with `public, max-age=31536000, immutable`, `/e/x/api/cover` and `/e/x/api/cover.jpg` with `public, max-age=300`. Every response was `cf-cache-status: DYNAMIC` and every request reached the server.
- **V1b. The server only ever sees `Accept-Encoding: gzip` through a quick tunnel**, whatever the client sent, and its gzip body is passed on unchanged. A brotli-only client received the uncompressed body from the edge.
- **Text assets** (`web/guest/dist`, Node `zlib`): JavaScript 49,218 B raw, 18,353 B gzip-6, 18,342 B gzip-9, 16,577 B brotli-11. CSS 24,799 B raw, 7,005 B, 6,992 B, 6,122 B. `index.html` 963 B raw, 458 B gzip.
- **Fonts** (`subset-font`, Latin-1 plus punctuation kept): DM Sans 36,932 B to 21,096 B at weights 400 to 800. Fraunces 67,304 B to 58,536 B at 600 to 800.
- **JPEG encoders** on 16 large photos resized as the indexer does (previews at most 1920 px, quality 85; thumbnails 400 px, quality 80), against the current encoder: the table in section 2.7. The quantisation tables of `jpeg-encoder` were byte-identical to today's at both qualities. The same photos gave thumbnails of 16 KB on average and previews of 228 KB with today's encoder; a more detailed sample photo gave 38 KB and 216 KB at 1280 px. The 25 KB and 450 KB used in section 3 sit inside that range but are not measured on wedding photos.
- **Cover**: a 1080 px wide copy at 4:4:4 was 39% of the preview's bytes on the same 16 landscape photos. The 720 px, 4:2:0 figure in section 2.7 is extrapolated from that.
- **mozjpeg** built on this Windows machine in about 12 s without NASM (so without its SIMD code).

### Still to verify

- **V2. Real sizes.** On an indexed event: `Get-ChildItem data\cache\<event id>\thumb | Measure-Object Length -Average`, the same for `preview`, before and after a rebuild, and the size of `cover\<id>.jpg` after one phone visit.
- **V3. Dress rehearsal.** 5 to 10 phones scan the QR code at once through the quick tunnel while "Live now" is open on the PC. Note the peak, whether the Keepsake window prints a "turned away" line, and whether any phone showed Cloudflare's own error page. This is the test that settles `TUNNEL_INFLIGHT_SOFT`.
- **V4. In-app browsers.** Open the link from WhatsApp and Instagram on an iPhone and an Android phone. The gallery must load; a reload shows whether the Cache API is available there or the fallback is in use.
- **V5. Selfie size.** On the sample event, five selfies at the old and new upload size find the same photos at the default setting.
- **V6. Look of 4:2:0.** Compare a few previews before and after a rebuild on a phone and a laptop, including one with saturated colour edges (flowers, lettering, stage lighting).
- **V7. Rebuild time.** Time a rebuild of the real event's folder. It decodes every original once, so expect it to take a good part of the time indexing took on the CPU, without the face detection.

### Risks

- **Many zips at once crowd out the gallery.** With no limit across guests, each running zip holds one slot for minutes and takes an equal share of the uplink per stream. Thirty zips are 30 of the 200 slots and, on a 10 Mbit/s uplink, leave every thumbnail batch about a thirtieth of the speed it would have alone. Zips also count toward the soft limit: with 150 zips running, every image request is turned away until some finish, and 200 would fill the tunnel by themselves. The one-per-guest rule bounds it at the number of guests. "Live now" shows it happening, and the lever is the event's download setting (smaller copies make each zip about twenty times shorter than originals).
- **A rebuild makes every phone download again.** Raising the revision is what makes phones drop their cached copies, and it does so for all of them. Run during the event, a rebuild causes one full re-download per returning guest on top of normal traffic. The dashboard warns before starting and the README says to do it before sharing the link.
- **A rebuild competes with guests for the PC.** It decodes every original on the indexing threads. It waits for selfie searches as indexing does, but thumbnails and previews are served from disk meanwhile and stay fast only if the disk and CPU keep up.
- **How Cloudflare counts "in flight" is not documented.** The server's count may be lower than Cloudflare's if the edge is still delivering a response the server has finished. At 150 the margin for that is 50 requests. V3 and the load card are the check, and the constant is the fix.
- **4:2:0 is a visible change in rare photos.** Colour detail is halved in each direction. It is accepted, and it cannot be undone for a file without rebuilding with a different setting.
- **Memory.** Every loaded thumbnail is held as a blob for the life of the page, about 18 KB each: 27 MB after scrolling 1,500 photos, 90 MB after 5,000. If large albums cause reloads on old phones, the fix is to release thumbnails far from the screen and reload them from the Cache API.
- **Cache API availability and quota.** Missing or failing storage falls back to memory plus the HTTP cache of whole batches, which reuses less than today's per-image HTTP cache. Old iOS versions cap Cache storage near 50 MB; writes stop quietly at the cap.
- **Abort by removing `src`.** Browsers drop an image load when its `src` is removed, but this is behaviour, not a guarantee. If one does not, the result is today's behaviour.
- **Streaming may be buffered.** If the edge or a browser delivers a small response in one piece, thumbnails of a batch appear together instead of one by one.
- **A guest holding many slow requests** can push the count to the soft limit and get everyone's images deferred. The dropped per-guest cap (2.6) is the answer if it happens.
- **A refused second zip replaces the gallery page** with a short error page and a "Back to the photos" link, as zip errors already do.
- **`<img>` loads cannot read `Retry-After`.** Previews and the cover that are turned away retry on `RetryImg`'s fixed delays and then stop, as today.
- **Narrowed fonts.** A weight outside the kept range is faked by the browser. Task 11 checks both apps before choosing the ranges.
- **The phone cover is made from the preview**, so it is a second generation of JPEG compression. At a 2.7× reduction that is not visible.
- **Object URLs in tests and tools.** jsdom has no `URL.createObjectURL`, so new tests stub it, and "Open image in new tab" on a tile now shows a `blob:` address (Task 6).

### Open questions

None are waiting on a decision. Two numbers are deliberately left to measurement: `TUNNEL_INFLIGHT_SOFT` (150 until the dress rehearsal, V3) and the size assumptions in section 3 (V2).

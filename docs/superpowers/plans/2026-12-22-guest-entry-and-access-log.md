# Guest Entry Fields and Grouped Access Log Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this
> plan task-by-task.

**Goal:** Ask every visitor who they are, let the host choose the fields, and show the log by person.

**Architecture:** `EntryFields` on the event drives one server check (`guest/identity.rs`) used by the
album and folder entry routes, and one guest form. The store groups log rows by a normalised identity
through two SQL functions. The dashboard splits the log into filters, groups and entries.

**Tech Stack:** Rust (axum, rusqlite), Preact, ts-rs, Vitest, Playwright.

**Spec:** docs/superpowers/specs/2026-12-22-guest-entry-and-access-log-design.md

## Global Constraints

- Field rules: `hidden`, `optional`, `required`. Error codes: `name_required`, `phone_required`,
  `email_required`, `invalid`.
- Generated TypeScript types come from `cargo test -p pf-core`; never edit them by hand.

## Review Focus

- A page from before the upgrade posts `contact`: entry still works unless a field is required.
- A hidden field sent anyway is not stored.
- Names in other scripts and cases (`JOSÉ`, `José`) land in one group and are found by search.
- Search text containing `%` or `_` matches literally.
- A folder guest whose session ends mid-visit gets the form, not a dead end.

### Task 1: Entry fields in the API and store

- Modify `pf-core/src/api.rs`: `FieldRule`, `EntryFields { phone, email }`; `entry_fields` on
  `EventPublic`, `EventAdmin`, `EventPatch`; `phone`/`email` on `EnterRequest`, `GuestAdmin`, `LogEntry`.
- Create `pf-store/migrations/017_entry_fields.sql`; `Contact { phone, email }` on guest rows.
- [ ] Test the upgrade: event rules, contact split, folder sessions ended. Implement. Run `cargo test -p pf-core -p pf-store`.

### Task 2: One entry check for every link

- Create `pf-server/src/guest/identity.rs`: `Identity::check(&EnterRequest, EntryFields) -> ApiResult<Identity>`
  and `admit(...) -> ApiResult<GuestRow>`. Use both from `enter.rs` and `folder.rs`.
- `POST /s/{token}/api/open` creates no guest; `POST /s/{token}/api/enter` does.
- [ ] Test rules on both routes. Implement. Run `cargo test -p pf-server`.

### Task 3: Log filters and people

- `LogFilter { event_id, guest_id, person, kind, hide_failed, search, offset, limit }`,
  `Store::query_log_people(&LogFilter) -> Vec<LogPersonRow>`, `GET /log/people`; `/log` and `/log.csv`
  take the same filters.
- [ ] Test grouping, search and CSV. Implement. Run both crates' tests.

### Task 4: Guest form

- `Landing.tsx` renders the fields the event asks for, on folder links too.
- [ ] Update tests, implement, run `npm test -w guest`.

### Task 5: Dashboard

- `EntryFieldsSettings.tsx`; `components/log/{LogFilters,LogPeople,LogEntries}.tsx`; `lib/logEntry.ts`;
  `lib/usePages.ts`.
- [ ] Update tests, implement, run `npm test -w admin`.

### Task 6: Guides, end-to-end tests, full gates

- [ ] Update the guides and Playwright specs, then run every check CI runs.

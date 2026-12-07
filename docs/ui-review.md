# Keepsake UI review

## Verdict

Keep the guest experience recognisable. The event name, labelled sign-in fields, large photo tiles and dark viewer already work well together. The owner dashboard also gets important things right. It shows when an event is locked, lets the owner pause indexing, and explains the consequences of deleting an event. The biggest losses of trust happen when two parts of a screen disagree. An owner sees 301 photos beside 299, gets “Saved” without knowing when a setting takes effect, or sees “Start a public link” while it is already starting.

**First fix the counts and skipped-file recovery, make every owner control reachable on a phone, and distinguish saved settings from active settings.** Then unify colours, focus treatment and the Keepsake mark. The gallery and viewer need little visual change.

**Evidence.** I inspected the 144 supplied PNGs, the logo and banner, and the corresponding code. The captures are from `308ad53`; source references below are from `6efcf78` on `feat/photofinder`. The web source matches across those revisions. The mobile captures use 390×844 Chromium at 2× without touch emulation. The camera feed and public connector used stand-ins, the queue position was simulated, and the finding state was delayed. Native open menus, actual camera permissions, model downloads, connector installation and network failures need separate verification. In particular, `139-admin-event-indexing-after.png` actually shows the Guests tab. Use 022 and 023 for the completed index.

## One light palette, two appropriate reading styles

Use a darker shade of the logo's blue front photo frame as the action colour in both apps, with warm paper around white surfaces. Save the original saturated colours for the stacked-photo mark. Green, amber and red communicate results with accompanying text. Retain serif for the celebration name and guest welcome, and sans for controls, owner headings, counts and filenames. The couple's photography should supply most of the colour.

Put these tokens in a shared stylesheet, e.g. `web/shared/src/tokens.css`. Export a CSS subpath in `web/shared/package.json` (currently only `.` is exported) and import it in both apps. Existing role names minimise churn.

```css
:root {
  --bg: #fbf7f2;
  --surface: #ffffff;
  --sunken: #f1eae1;
  --ink: #2b2623;
  --muted: #615952;
  --line: #ddd5ca;        /* decorative dividers */
  --line-strong: #897d72; /* identifiable input edges */
  --accent: #34568b;
  --accent-hover: #28436d;
  --accent-soft: #eaf0fa;
  --focus: #34568b;
  --ok: #276447;
  --ok-soft: #e5f3e9;
  --warn: #73500e;
  --warn-soft: #fff2ce;
  --danger: #9c302a;
  --danger-soft: #fbeae6;
  --viewer: #171513;

  --sans: system-ui, "Segoe UI", sans-serif;
  --serif: "Iowan Old Style", "Palatino Linotype", Georgia, serif;
  --text-small: .875rem;
  --text-body: 1rem;
  --text-section: 1.25rem;
  --text-page: 1.625rem;
  --text-event: clamp(2rem, 5vw, 2.875rem);
  --space-1: .25rem;
  --space-2: .5rem;
  --space-3: .75rem;
  --space-4: 1rem;
  --space-6: 1.5rem;
  --space-8: 2rem;
  --radius-control: .5rem;
  --radius-card: .75rem;
  --radius-pill: 999px;
  --target: 44px;
}
```

Use a 100% root size, 1.5 body line height and 1.2 for headings. At browser defaults this gives 14px help/table text, 16px forms, 20px sections, 26px owner titles and 32–46px event titles. Use 8px between a field and its hint, 16px between fields, and 16px mobile or 24px desktop card padding. Use pills for segmented controls and badges. Keep data tables compact by applying the target size to interactive rows and controls.

Replace the root colours in `web/admin/src/styles.css:1` and `web/guest/src/styles.css:1`. Map admin `--faint` text to `--muted`, `--radius` to `--radius-card`, and guest `--accent-strong` to `--accent-hover`. Replace hard-coded teal/terracotta shadows, focus rings, header overlays and cream gradient stops where they represent those roles. Keep the guest safe-area variables and the neutral dark viewer. Use solid token-backed surfaces behind reading text and a neutral shadow for elevation.

**Measured contrast.** Ratios below use WCAG relative luminance on the specified opaque sRGB hex pairs. The project target is 44×44 CSS px for actions. WCAG 2.2 AA specifies 4.5:1 for ordinary text, 3:1 for identifying control/state cues and a 24px target-size criterion with exceptions. Test photo overlays and focus rings on actual images as well. [Text contrast](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html) · [Non-text contrast](https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast.html) · [Target size](https://www.w3.org/WAI/WCAG22/Understanding/target-size-minimum.html)

| Foreground | Background and contrast | Use |
|---|---|---|
| Ink | White 14.95:1, paper 14.02:1 | Body, headings. White on ink also works for toasts. |
| Muted | White 6.86:1, paper 6.44:1, sunken 5.75:1 | Help, filenames, timestamps |
| Blue | White 7.37:1, paper 6.91:1, blue tint 6.44:1 | Links, focus, active labels |
| White | Blue 7.37:1, hover blue 9.93:1, danger 7.32:1, viewer 18.21:1 | Primary actions, destructive confirmation, viewer chrome |
| Green, amber, red | Each on its own tint, respectively 6.11:1, 6.54:1, 6.28:1 | “Saved”, “2 files skipped”, errors |
| Strong edge | White 4.01:1, paper 3.76:1 | Form boundaries. Reserve the lighter divider for grouping. |

## Findings

**Effort** S means local copy, styles or state, M means coordinated components or regression checks, L means a broader data or interaction change. Paths starting with `admin/` or `guest/` in the findings are relative to `web/`. The priority on each item indicates when to do the work.

### Guest flow

**G1 · Show the action the device supports. S · do now.** In `061-guest-desktop-selfie-camera-off.png` and `092-guest-mobile-selfie-camera-off.png` a large blank frame separates “Take a selfie” from the only action, “Upload a photo instead”. The live feed in `122-guest-mobile-selfie-camera-live.png` genuinely offers both actions. In `guest/src/screens/Selfie.tsx:171`, use the existing camera state. Once unavailable, show “Choose a photo of yourself”, “Choose a clear photo with just your face.” and “Choose photo”. Keep the privacy sentence, move the button directly below it, and keep errors and the chosen-photo progress preview visible. Preserve the two existing actions when live.

**G2 · Remove the one-choice switch. S · do now.** In `087-guest-desktop-all-photos-tab-off.png` and `118-guest-mobile-all-photos-tab-off.png`, “Your photos” occupies the entire segmented control. In `guest/src/screens/Gallery.tsx:334`, render “Your photos” as a section heading above the count when browsing all is disabled. Render the switch only when both views exist. Keep the live fallback and spoken notice when the owner disables browsing while someone is using it (`119-guest-mobile-all-photos-turned-off-toast.png`).

**G3 · Explain a host sign-out accurately. M · do now.** `137-admin-guests-revoked.png` and `138-guest-mobile-signed-out.png` show the same action from both sides. `guest/src/app.tsx:12` guesses that the password changed for every 401. **Server:** `crates/pf-server/src/auth.rs:190` knows revocation and password version, but returns the same code. For a verified cookie belonging to this event, distinguish host sign-out (“The host signed you out. Contact the host if you need access again.”) from a changed password (“The event password changed. Ask the host for the new password.”). Keep “Please sign in again.” for unknown sessions. Show the notice on the next authenticated request, including a heartbeat. Keep generic responses for invalid or cross-event tokens. In `admin/src/components/GuestsTable.tsx:34` use “Sign out guest” and “Signed out”. Someone with the current password can enter again. Retaining personal contact details across sessions would add work with little benefit here.

**G4 · Keep the portrait viewer. S · skip.** `080-guest-desktop-viewer-heic-portrait.png` and `111-guest-mobile-viewer-heic-portrait.png` show the upright photo with the counter and controls visible. The full-height desktop image meets the bottom edge because `guest/src/styles.css:850` uses a contained image below a separate toolbar. Adding a decorative margin would reduce viewing space. Keep the current sizing and verify the actual bottom safe area on a phone.

### Admin configuration/settings

**C1 · Make scope and save timing visible. M · do now.** Compare `011-admin-settings.png`, `013-admin-settings-restart-note.png`, `043-admin-event-settings-details-dirty.png` and `044-admin-event-settings-downloads-previews-saved.png`. The app-level restart banner loses the name of the setting, event details require a button, and adjacent controls save immediately. Use “App settings” and “Event settings” in the corresponding headings/navigation. Keep the existing “Save details” button. Group access, browsing and downloads under “Guest access” with “Changes here apply as soon as they are saved.” Show specific feedback beside the changed setting, e.g. “Download setting saved.” In app settings, mark the four restart-dependent controls with “Applies after restarting Keepsake.” Show “Indexing speed saved. Restart Keepsake to apply it.” after that change. Use “Dashboard address after restart” for a saved port. Leave the live public-dashboard toggle clearly marked as immediate. See `admin/src/screens/Settings.tsx:5`, `:37`, `:58`, `admin/src/components/EventSettings.tsx:23`, `:164` and **server** `crates/pf-server/src/admin/settings.rs:24`, which returns the saved port. Keep an unsuccessful save beside its control and restore its saved value.

**C2 · Put the guest consequence on the control. S · do now.** In `048-admin-event-settings-contact-threshold.png` the checkbox says “Ask guests” even though guests already see the optional field and checking it makes it required (`124-guest-mobile-landing-contact-required.png`). Use “Require a phone number or email to enter”. Change the browsing hint to “Guests can browse every shared photo in this event.” Keep the existing distinct Open, Locked and Closed descriptions. Move the matching slider below these guest permissions; its numeric threshold can be secondary to “More possible matches” and “Fewer, closer matches”. See `admin/src/components/EventSettings.tsx:46`, `:74` and `:109`.

**C3 · Give the cover the same crop guests will see. M · do now.** In `049-admin-event-settings-cover-set.png` the small selection preview looks usable. In `058-guest-desktop-landing-cover.png` a 250px portrait is enlarged across the screen, cropping down to the eyes. The same asset reads better at phone width (`089-guest-mobile-landing-cover.png`). `admin/src/components/CoverPicker.tsx:20` shows a thumbnail, `guest/src/styles.css:229` scales edge to edge, and **server** `crates/pf-server/src/guest/event.rs:41` already serves a preview. Show the crop in a bounded preview and add “Choose a landscape photo at least 1,200 pixels wide for a sharp cover.” Treat that as guidance, allow smaller photos, and show them as a centred inset image at up to their intrinsic width on paper. Use the guest preview image's natural dimensions at load (`guest/src/screens/Landing.tsx:95`). Keep the existing no-cover layout when loading fails. Collapse the 24-option grid behind “Choose cover” or “Change cover” so password and removal stay within reach on `042-admin-event-settings-fullpage.png`.

**C4 · Correct the face-finder rescan advice. S · do now.** In `011-admin-settings.png`, `admin/src/screens/Settings.tsx:98` tells the owner to rescan so *every* photo uses the new finder. **Server:** the diff in `crates/pf-indexer/src/scan.rs:127` and redo predicate in `crates/pf-indexer/src/manager.rs:349` skip unchanged, intact photos. Use “After you restart Keepsake, new and changed photos use this face finder. Existing matches stay as they are.” A full reindex is a separate feature.

### Indexing + HEIC

**I1 · Name the two counts. S · do now.** `020-admin-indexing-running.png`, `022-admin-indexing-done-with-errors.png` and `024-admin-photos-grid.png` document 301 files checked, 299 indexed photos and 368 faces. `admin/src/components/IndexPanel.tsx:17` labels the scan total “photos”; **server** `crates/pf-indexer/src/manager.rs:109` and `:226` separate stored counts from scanned files. Use “83 of 301 files checked” during work, with faces and ETA secondary. On completion use “Done · 299 photos indexed · 368 faces” and a separate “2 files skipped” disclosure. Use the refreshed event's `photo_count`, including photos the owner has hidden. Keep scan progress on `done/total`. Refresh event counts on entry to a completed panel and on transition to done, including fast rescans that finish between polls. Show “Scan complete” while awaiting the final count. Verify all-failed, zero-file, paused, resumed and unchanged-rescan cases.

**I2 · Put recovery ahead of decoder diagnostics. M · do now.** `023-admin-indexing-error-rows.png` splits `IMG_4198.HEIC` mid-name while an `iloc` error owns most of the row. `admin/src/components/IndexPanel.tsx:143` renders the stored reason verbatim; `admin/src/styles.css:80` applies `break-all`. Give the basename its own line, put the relative folder underneath, and allow wrapping at separators before breaking a very long basename. Lead with “Keepsake couldn't read this file. Replace it with a complete copy, then choose Rescan folder.” For known decoder unavailability use “This installation can't read HEIC photos. Use a HEIC-enabled installation, then rescan the folder.” Place the original reason and time in “Technical details”. Treat unknown formats generically even if the file ends in .HEIC. **Server:** `crates/pf-server/src/admin/indexing.rs:78` passes through the stored message; `crates/pf-imaging/src/heic.rs:9` defines the availability marker that `crates/pf-indexer/src/scan.rs:132` uses for retries. Classify that case at the admin response boundary if needed. Preserve stored diagnostics and retry behaviour, including for older rows.

**I3 · Explain iPhone conversion where the owner chooses download quality. S · do now.** `032-admin-photos-folder-iphone-heic.png`, `044-admin-event-settings-downloads-previews-saved.png` and `111-guest-mobile-viewer-heic-portrait.png` show usable HEIC photos. The capture notes also recorded JPEG single and ZIP downloads and a HEIC file with a .jpg extension. “Original photos (full quality)” in `admin/src/components/EventSettings.tsx:120` implies a byte-for-byte original. Use “Full-size photos” and “Smaller copies”. Add “Keepsake makes JPEG copies of supported iPhone HEIC photos for guests. Your original files stay in the photo folder.” Give the same guidance briefly before first indexing. **Server:** `crates/pf-indexer/src/worker.rs:237` creates the full JPEG, and `crates/pf-server/src/guest/images.rs:93` distinguishes conversions, previews and other originals. Keep conversion automatic, including for misnamed files. A per-photo format badge or conversion switch would crowd the gallery.

**I4 · Separate ordinary startup from a first download. S · do now.** `016-admin-events-models-loading.png` and `017-admin-indexing-models-not-ready.png` show “This happens once” during a subsequent launch, and a second loading message next to Start. `admin/src/components/ModelsBanner.tsx:8` already distinguishes phases. For loading, use “Preparing face recognition. You can set up events while you wait.” Reserve “Downloading face recognition files” and byte progress for the download. In `admin/src/components/IndexPanel.tsx:100`, connect the disabled button to a short reason. For model errors, replace the indefinite loading message with “Face recognition is unavailable. See the message above.” The model-download and failure states are code-reviewed only.

### Photos tab

**P1 · Scope actions and receipts to the active selection. S · do now.** In `028-admin-photos-multiselect.png` the previous one-photo result remains below a fresh five-photo selection. `030-admin-photos-filter-not-shared-selected.png` offers to hide six already-hidden photos. `admin/src/components/PhotosPanel.tsx:83`, `:120` and `:233` use one ID list for both actions. Partition selected items by `excluded`. For three shared and two hidden, show “5 selected”, “Hide 3 photos” and “Share 2 photos”. Omit zero-count actions, keep the total selected, clear the prior success on any new selection (including Shift, select-page and clear), and announce the server's actual changed count. Keep the current hidden badge, immediate removal from guest galleries and folder re-share confirmation (`034-admin-photos-share-folder-confirm.png`).

### Sharing

**S1 · Give each link state one message and action. S · do now.** In `037-admin-sharing-starting.png` and `144-admin-sharing-starting-wait.png` the invitation to start sits beside Stop. `143-admin-sharing-error.png` exposes connector stderr. `admin/src/components/SharePanel.tsx:88` branches its intro on `running` alone. Use these state pairs, with the status in a polite live region and a failure announced once. Keep raw failure text in a collapsed “Technical details”. The connector is shared across events (**server** `crates/pf-server/src/admin/tunnel.rs:15`), so show its scope before stopping.

| State | Owner sees | Action |
|---|---|---|
| Stopped | “Start a public link so guests can open their invitations.” | “Start public link” |
| Downloading | “Downloading the connector for the first time.” | “Cancel” |
| Starting | “Starting the public link. This can take up to 30 seconds.” | “Cancel” |
| Running | “Keep this computer awake and Keepsake open. Stopping the public link disconnects all events from this link.” | “Stop public link” |
| Error | “The public link is unavailable. Check your internet connection and try again.” | “Try again” |

**S2 · Explain what the invite includes. S · do now.** In `038-admin-sharing-running.png`, `039-admin-sharing-invite-with-password.png` and `040-admin-sharing-copied.png`, the page has three shareable outputs. `admin/src/components/SharePanel.tsx:78` and `admin/src/lib/invite.ts:1` show that Copy link always copies a bare link, the QR can prefill the password and the invite includes it in plain text. Replace “safely scrambled” and “one tap” with “Optional guest password” and “The QR code fills in this password. The invite message includes it as text. Copy link shares only the link.” Keep passwords out by default. Also guard `tunnelAck()` at `SharePanel.tsx:58` on successful copy so a failed clipboard write cannot dismiss a changed-link warning. That failure path is source evidence, outside the captures.

### Mobile/responsive

**M1 · Recover the owner navigation and photo filters. M · do now.** `141-admin-mobile-events.png` shows the header ending before Log out and `142-admin-mobile-event-photos.png` cuts off navigation and compresses Show and Folder to little more than arrows. Cards already stack at 900px. The remaining causes are the fixed-height header, unbroken flex rows and the filters competing with the pager (`admin/src/styles.css:110`, `:533`, `:713`, `:988`). Below about 640px put brand and Log out on the first row, four intact nav labels on the second, and allow a taller header. Give the five event tabs their own horizontally scrollable strip with focus scrolling into view. Put the two labelled filters in full-width rows and the pager beneath. Separate event counts from the full folder path in `admin/src/screens/EventDetail.tsx:52`; show the folder name first and let the owner expand its full path. Verify Settings, Guests, Sharing, Live and Log as well; on a narrow phone confine wide tables to a labelled local scroll region. The page itself should fit 320px, 390px and 200% zoom.

### Accessibility

**A1 · Give controls a visible target and focus ring. M · do now.** In `026-admin-photos-hover.png`, `136-admin-guests.png` and `142-admin-mobile-event-photos.png`, repeated eye, sign-out and pager controls are easy to miss. The eye has a 28px box (`admin/src/styles.css:841`), small buttons use 5px vertical padding (`:357`), and admin faint text is only 3.09:1 on white. Use 44×44px minimum hit areas with a smaller visible glyph; keep the tile selection and visibility buttons independently targetable. Use the muted token for readable secondary text and a solid 3px focus ring with a white inner edge on photography. Include `label:focus-within` for the guest's visually hidden upload input (`guest/src/screens/Selfie.tsx:235`). Preserve the guest's 48px viewer controls and 16px form inputs.

**A2 · Keep keyboard focus inside open dialogs. M · do now.** `050-admin-event-change-password-dialog.png`, `052-admin-event-delete-dialog.png` and `102-guest-mobile-viewer.png` look modal. In code, `admin/src/components/Dialog.tsx:5` handles Escape but leaves the background focusable. `guest/src/components/Viewer.tsx:48` moves focus and restores it on close but does not contain Tab. Use native modal dialog behaviour or equivalent focus containment and background inertness. Focus the password field in its dialog, Cancel for deletion, and Close in the viewer. Restore the opener if still present. Check Tab, Shift+Tab, Escape, arrow navigation and a keyboard-opened file picker.

**A3 · Announce phases and respect reduced motion. S · do now.** `019-admin-indexing-scanning.png`, `020-admin-indexing-running.png` and `095-guest-mobile-selfie-finding.png` show work in progress. `admin/src/components/IndexPanel.tsx:104` announces changing numbers every poll and gives an indeterminate scan a numeric value. Name the progress bar “Indexing photos”, omit `aria-valuenow` while scanning, and announce phase changes and completion once. Expose current counts for on-demand reading. Add `aria-expanded` and `aria-controls` to the skipped-files disclosure. Under reduced motion, stop indefinite shimmer/rotation/sliding, keep static status text and remove smooth paging (`admin/src/components/PhotosPanel.tsx:69`). Admin has no reduced-motion rule. The guest rule at `guest/src/styles.css:930` shortens infinite animations without limiting their iteration count. Explicitly stop those loops.

### Copy/wording

**W1 · Use one Keepsake mark and tagline. S · later.** Compare `001-admin-setup-empty.png`, `057-admin-events-list.png` and `131-guest-mobile-landing-no-cover.png` with `docs/images/logo.png` and `docs/images/keepsake-banner.png`. The admin draws a teal ring at `admin/src/styles.css:137`; the supplied mark is stacked photos with a red heart. Use the existing mark beside the admin wordmark. On the guest landing, a small mark can occupy the existing ornament space; keep the event name foremost. Use the banner's exact “Wedding photos, shared with every guest.” in first-run branding. The current string differs in `web/shared/src/brand.ts:3`, `crates/pf-core/src/config.rs:6`, its contract test and the README. Keep guest instructions task-specific.

**W2 · Identify photos in the access log. M · later.** `133-admin-log.png` and `134-admin-log-fullpage.png` report IDs that the owner cannot look up in the Photos tab. **Server:** `crates/pf-server/src/guest/images.rs:67` and `:162` already have the photo when writing view/download detail. Record its source basename alongside the ID for new entries, and render e.g. “Viewed IMG_4103.HEIC” in `admin/src/screens/Log.tsx:27`. For converted downloads show the delivered filename, e.g. “Downloaded IMG_4103.jpg”. Preserve the existing ID fallback for historical rows, and verify export with the existing CSV escaping in `crates/pf-server/src/admin/log.rs:107`. No need to resolve an entire page of IDs on each render.

## Implementation order and verification

The only deliverable of this review is this report. The commands below are for the implementation. **Web checks** means both `npm --prefix web run build` and `npm --prefix web test`. **Browser smoke** means `pwsh scripts/build.ps1` then `npm --prefix web/e2e test`. The release binary embeds both bundles. Use the HEIC-enabled build, installed Chromium and the sample assets/models. The shared Playwright story uses ports 8480/8481 and depends on earlier tests, so run it once serially on the integrated branch. Existing smoke coverage is named below; additional scenarios are acceptance checks.

1. **Shared appearance and responsive CSS (M1, A1, A3 styling, W1).** Own both `styles.css` files, `web/shared/package.json`, new shared tokens/mark asset, `web/shared/src/brand.ts`, `web/admin/src/app.tsx`, `web/admin/src/screens/Auth.tsx`, `crates/pf-core/src/config.rs`, `crates/pf-core/tests/contract.rs` and `README.md`. Publish token names and the mark import path up front. Other chunks own their markup. Run web checks and `cargo test -p pf-core --test contract`; browser smoke covers setup and navigation. Check contrast, measured hit boxes, 320/390/1440px, zoom and reduced motion.
2. **Indexing and HEIC (I1, I2, I4 and I3 first-run guidance).** Own admin `components/IndexPanel.tsx`, `components/ModelsBanner.tsx` and, if adding a friendly error field, **server** `crates/pf-server/src/admin/indexing.rs`, `crates/pf-core/src/api.rs` and its generated index types. Avoid a schema change for a generic skipped-file summary plus existing details. Run web checks, `cargo test -p pf-indexer -p pf-imaging`, and browser smoke for create/index. Add the mixed 301-file check, repair/rescan, decoder-unavailable and all-failed cases; ensure hidden photos count as indexed. Inspect HEIC orientation and download names in single and ZIP paths.
3. **Owner settings and dialogs (C1–C4, I3 download wording, admin side of A2 and M1).** Own admin `screens/Settings.tsx`, `screens/EventDetail.tsx`, `components/EventSettings.tsx`, `components/CoverPicker.tsx`, `components/Dialog.tsx` and local table wrappers in `screens/Live.tsx`. Run web checks and browser smoke for browsing/download permissions. Exercise failed save, switching away and back, keyboard-only deletion/cancel, a low-resolution cover, folder paths and restart-dependent changes. Keep stable test IDs when renaming labels.
4. **Guest journey and sign-out (G1–G3, guest side of C3, W1, A1, A2).** Own guest `app.tsx`, `screens/Landing.tsx`, `screens/Selfie.tsx`, `screens/Gallery.tsx`, `components/Viewer.tsx`, guest mocks/tests, admin `components/GuestsTable.tsx` including its mobile table wrapper, and **server** `crates/pf-server/src/auth.rs` including its extractor tests. Run web checks, `cargo test -p pf-server guest_session`, and browser smoke for upload, viewer, permissions and revocation. Check genuine and unavailable cameras on iOS, host sign-out versus rotated password, tabbing and the single-view heading.
5. **Photo selection (P1, A3 paging).** Own admin `components/PhotosPanel.tsx`. Run web checks and browser smoke for exclusion, restoration and propagation to guest results. Check all-shared, all-hidden and mixed selections, Shift selection, select-page, stale receipts, folder confirmation and switching filters on a phone.
6. **Public link and invitation (S1–S2).** Own admin `components/SharePanel.tsx` and any copy-test changes in `lib/invite.test.ts`. Run web checks. Exercise stopped, downloading, starting, failed, cancelled, running and changed-link states with a mock or the repo's fake connector. Verify a failed copy preserves the changed-link notice, and scan the QR with and without a password. The ordinary browser smoke excludes the real public-link test. Where a real public link is explicitly intended, run `npm --prefix web/e2e run test:tunnel` against the rebuilt binary.
7. **Access log (W2, M1 log wrapper).** Own admin `screens/Log.tsx`, **server** `crates/pf-server/src/guest/images.rs` and focused log tests. Run web checks, `cargo test -p pf-server`, and browser smoke for log entries, viewing and download. Check old and new rows, HEIC names, CSV fields, and a narrow-screen log.
8. **Integrated regression checks.** One owner handles the shared admin fixtures and assertions in `web/admin/src/mock.ts`, `web/admin/src/app.test.tsx` and the serial `web/e2e/tests/smoke.spec.ts`. Chunks 1–7 have disjoint edit ownership and can proceed in parallel against the agreed copy/tokens. This owner can prepare fixture and assertion changes alongside them, then run web checks and browser smoke together. Update exact-copy and single-tab assertions, inspect screenshots at the original viewport sizes, check keyboard focus never escapes a modal, and verify `document.documentElement.scrollWidth <= document.documentElement.clientWidth` on each owner page. Finish on a touch phone with enlarged text and a screen reader. Those checks cannot be concluded from still images.

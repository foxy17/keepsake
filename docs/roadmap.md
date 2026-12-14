# Keepsake product roadmap

[Project board](https://github.com/users/foxy17/projects/1/views/2) · [Vote on a checkpoint](https://github.com/foxy17/keepsake/issues/25) · [Research](research.md) · [All guides](index.md)

## v0.4.0

| Completed | How to use it |
| --- | --- |
| [Share folders](https://github.com/foxy17/keepsake/issues/28) | [Send just the photos you pick](guide/sharing-links.md#share-a-folder). Anyone with the link can open the folder without the event password. |
| [Highlights](https://github.com/foxy17/keepsake/issues/27) | [Choose highlights](guide/hosting-an-event.md#choose-highlights) in Event settings. Best shots still ranks photos automatically. |
| Compact mobile selection | [Select several photos](guide/guest.md#save-a-copy) without the album header taking up space. The count and download button share one row. |
| [VPS hosting](https://github.com/foxy17/keepsake/pull/3) | [Index on a PC](guide/docker-and-vps.md) and serve the gallery on Linux AMD64 or ARM64. [Check connectivity](guide/vps-diagnostics.md) before inviting guests. |
| [Live settings](https://github.com/foxy17/keepsake/pull/26) | Change processing settings and ports without restarting. A directly connected dashboard follows the new port. |

## v0.4.x · Event essentials

[PR #30](https://github.com/foxy17/keepsake/pull/30) covers checkpoints 1–5. The phone and contributor trials below are still open. The reminder and dashboard diagnostics remain planned in the [milestone](https://github.com/foxy17/keepsake/milestone/1).

### 1. Reproduce an event safely [#11](https://github.com/foxy17/keepsake/issues/11)

Start with a local gallery that needs no personal photos, face models or tunnel. Generate numbered JPEGs and PNGs in a temporary directory. Include an empty album, a 50-file batch, two different photos with the same filename, and a restricted folder. Use the real guest and admin routes for the tests.

Provide one setup command, one focused test command and cleanup instructions. Ask a first-time contributor to follow them. Give them a redacted bug report example. Verify a private reporting channel before linking to it. Never ask for live invitation URLs, photos or database files in a public issue.

### 2. Check the invitation before printing [#5](https://github.com/foxy17/keepsake/issues/5)

Put **Try as a guest** beside the QR code. Show the invitation type, password requirement, visible collections, upload and download permissions, expiry and whether the address survives a restart. Warn before printing a temporary address or a QR containing a password.

Use the actual guest URL. A browser may already have a guest session, so explain how to test signed out. Check ordinary, personal, family and share-folder links against the permissions the server grants. Check locked, expired and revoked links too. A local preview cannot confirm public access.

### 3. Make retries safe [#7](https://github.com/foxy17/keepsake/issues/7)

The queue already retries a busy server. Give each queued file a stable upload ID that survives retries in the open tab. Scope it to the event and guest. If the server saved the file but the reply was lost, return the original receipt before checking the remaining allowance. Reject reuse of an ID for different content.

Interrupt a batch of 50. Drop the reply for the final allowed upload and send two retries together. Check stored files, receipts and allowance. Each successful upload must count once. Two different files named the same must both survive. Retry only missing files and explain permanent failures.

### 4. Show guests what happened to their uploads [#6](https://github.com/foxy17/keepsake/issues/6)

Show **Add photos** in an empty album while uploads are open. Show JPEG and PNG support, the file size limit and remaining allowance before guests pick files. Hide the action when uploads close.

Use the receipts from #7 to show what arrived, what awaits approval and what the guest can see. Approval alone does not guarantee visibility. Verify that another guest cannot read the sender’s receipts and a share-folder link cannot upload. Keep the separate upload password as a design proposal until its access rules are agreed.

### 5. Help guests find their downloads [#8](https://github.com/foxy17/keepsake/issues/8)

Up to five picks download as individual images. Six or more use one ZIP. **Where did my photos go?** covers both cases on iPhone and Android. Show an estimate only when the size of the permitted files is known. Avoid claiming the browser saved anything to Photos.

Check originals, preview-only and view-only albums. A preview estimate must use preview sizes. Verify file names and contents for one, five and six photos. Check that a guest can retry any individual file the browser skipped.

### 6. Prepare a next-day reminder [#9](https://github.com/foxy17/keepsake/issues/9)

Under **Sharing**, offer editable text and a copy button. Reuse the invitation checks from #5. Include the current link and, when uploads are open, the deadline with its time zone. Omit passwords by default. Warn about temporary or expired links. If the link changes while someone edits, flag the stale draft before copying.

Check what reaches the clipboard after a domain change, a closed upload window and an expired invitation. The host sends the message. Keepsake does not import contacts or send reminders.

### 7. Diagnose hosting failures [#10](https://github.com/foxy17/keepsake/issues/10)

Show the processing mode, dashboard address, photo directory and data write status to admins. Use the [VPS diagnostic guide](guide/vps-diagnostics.md) for host-side checks. A container can report its internal path. Show how to check the host mount when the mapping is unknown.

Give separate remedies for a wrong mount, missing originals, read-only data, a full disk, failed DNS and an unreachable service. Test each fault in isolation. Keep paths and credentials out of guest responses and copied reports. Show public reachability as unverified until checked from another network.

### Field checks before closing issues

| Who | What to verify |
| --- | --- |
| Host on mobile data | Scan the printed QR while signed out, restart the host and scan again. Check the warning for a temporary address. |
| Guests using Safari on iPhone and Chrome on Android | Interrupt 50 uploads, retry the missing files, and check the receipts. Download three picks, close the browser and find all three files without help. |
| Hosts at two events | Try the next-day reminder, including once where reception is poor. Record whether recipients can still open the intended invitation. |
| New contributor | Start the sample event, reproduce one failure and find the private reporting instructions. |

Record the build, device, expected result and observed result on the relevant issue. Keep an issue open if its field check is outstanding.

## v0.5 · Collect privately and recover safely

1. **Upload-only invitation.** Give a contributor a separate link that permits sending photos and viewing their own receipts. It must grant no album listing, thumbnail, preview, original or ZIP access. Check direct URLs, expired links and the case where a guest already has a more privileged session. Keep moderation. Consider withdrawal of a guest's own pending files only after ownership is verifiable.
2. **Verified restore and a second-export rehearsal.** Write a manifest of originals, derived files, analysis versions and identities. Verify hashes and free space on a fresh target. Compare previews, person links, hidden photos and revoked links. Simulate a failed transfer with the live server still serving. Keep [the current export](guide/docker-and-vps.md) separate from backup because it intentionally omits operational data.
3. **Location-safe delivery.** Offer originals or copies stripped of location data. Test dates, orientation and GPS independently in single downloads and ZIPs. Fail closed if conversion fails. Explain that downloaded copies cannot be recalled. Add a simple way to request removal.
4. **Phone formats and languages.** Prioritize native HEIC uploads after checking decoder availability and peak memory on a small host. Start translation with invitation, sign-in, upload, receipt and error strings. Pilot a language chosen by an event host and a volunteer reviewer. Test 320 px screens and language fallback.

## v0.6 · Expand only after trials

| Candidate | Evidence required before committing |
| --- | --- |
| Incremental PC-to-VPS updates | A second batch is common in pilot events, and a dry run can explain every change. Preserve guest uploads, visibility changes, album URLs and revocations. Never overwrite a live database blindly. |
| Private favorites and a host shortlist | A guest can return to their picks. A photographer can match an exported CSV to originals despite duplicated filenames across folders. Validate shared team voting separately. |
| [Multi-day highlights trial](https://github.com/foxy17/keepsake/issues/21) | Try Highlights at a multi-day event with late uploads and conflicting timestamps. Check whether hosts need separate sections for each day or ceremony. |
| Approved slideshow | A host actually needs a venue display. Test on an unattended browser with reconnect, expiry and withdrawal. Pending, private and hidden images must never enter the display feed. |
| Platform-specific installs | Start with a real Unraid walkthrough and an Ampere trial. Record image count, concurrency, memory, restore time and operator intervention before maintaining more installers. |

## What to defer

- **Always-online remote workers, object storage and video transcoding.** First establish whether measured failures come from transfer time, memory, storage or connectivity. The operational costs differ.
- **Public comments, mandatory accounts and automatic guest messaging.** First test private picks and host-controlled reminders. Preserve the low-friction browser experience.
- **Paid photography positioning.** Review [model licensing](guide/model-licence.md) and compare alternatives using the [matching evaluation](eval-baseline.md) before making commercial-use claims.

## How to validate the next release

| Trial | Observe | Decision |
| --- | --- | --- |
| Two events, one with weak reception | Completed contributions on the day and after a voluntary reminder, duplicate files, and questions about who can see a submission | If delayed sharing works, improve the reminder before attempting offline background uploads. |
| First-time Android and iPhone guests | Time to first accepted photo, failed retries, and whether each guest can locate saved photos without coaching | Fix the first failure in the journey before adding gallery features. |
| Small x86 host and native ARM host | Read-only source integrity, memory under simultaneous downloads, and recovery after an interrupted second transfer | Block rollout on any hidden-photo exposure, lost upload or revived link. Publish measured limits with the fixture size. |
| A new contributor and a translation reviewer | Can each run a safe fixture, reproduce the problem and submit a useful patch without private assets? | Improve setup or string boundaries before recruiting more volunteers. |

Use opt-in notes and synthetic photos. Record failed attempts alongside successes. A repeated failure across independent pilots should change priority. A privacy or data-loss regression takes precedence immediately.

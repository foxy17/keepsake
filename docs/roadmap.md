# Keepsake product roadmap

[Project board](https://github.com/users/foxy17/projects/1/views/2) · [Vote on a checkpoint](https://github.com/foxy17/keepsake/issues/25) · [Research](research.md) · [All guides](index.md)

## v0.4.0

| Completed | How to use it |
| --- | --- |
| [Share folders](https://github.com/foxy17/keepsake/issues/28) | [Share selected photos](guide/sharing-links.md#share-a-folder) without the event password. Since v0.4.5 these links also include published highlights and event-wide selfie matches. |
| [Highlights](https://github.com/foxy17/keepsake/issues/27) | [Choose highlights](guide/hosting-an-event.md#choose-highlights) in Event settings. Best shots still ranks photos automatically. |
| Compact mobile selection | [Select several photos](guide/guest.md#save-a-copy) without the album header taking up space. The count and download button share one row. |
| [VPS hosting](https://github.com/foxy17/keepsake/pull/3) | [Index on a PC](guide/docker-and-vps.md) and serve the gallery on Linux AMD64 or ARM64. [Check connectivity](guide/vps-diagnostics.md) before inviting guests. |
| Server setup | [Set up a server with one line](guide/docker-and-vps.md#quick-setup), send a gallery from a PC, and update, back up or restore it with the `keepsake` command. |
| [Live settings](https://github.com/foxy17/keepsake/pull/26) | Change processing settings and ports without restarting. A directly connected dashboard follows the new port. |

## v0.4.x · Event essentials

The features in the [v0.4 milestone](https://github.com/foxy17/keepsake/milestone/1) are available through v0.4.8. The open checks below need real devices, accounts or event feedback.

| Checkpoint | What you can do |
| --- | --- |
| [#11 Sample event](https://github.com/foxy17/keepsake/issues/11) | [Run the sample](https://github.com/foxy17/keepsake/blob/main/CONTRIBUTING.md) without personal photos, face models or a tunnel. |
| [#5 Invitation preview](https://github.com/foxy17/keepsake/issues/5) | [Check guest access](guide/sharing-links.md#check-an-invitation-before-printing) before printing a QR code. |
| [#6 Upload status](https://github.com/foxy17/keepsake/issues/6) and [#7 Retries](https://github.com/foxy17/keepsake/issues/7) | [Check file limits, retry interrupted transfers and refresh receipts](guide/guest.md#send-your-own-photos). Folder guests can upload while the event allows it. |
| [#8 Downloads](https://github.com/foxy17/keepsake/issues/8) | [Save a copy](guide/guest.md#save-a-copy). Up to five pictures download individually. Larger selections arrive in a ZIP. |
| [#9 Reminders](https://github.com/foxy17/keepsake/issues/9) | [Edit and copy a reminder](guide/sharing-links.md#send-a-reminder) with the current link and upload deadline. |
| [#10 Diagnostics](https://github.com/foxy17/keepsake/issues/10) | [Check gallery and upload failures](guide/vps-diagnostics.md#check-from-the-dashboard) from the dashboard. |
| [#33 Google Drive](https://github.com/foxy17/keepsake/issues/33) | [Connect a Drive folder](guide/google-drive.md) through a local mount, Google sign-in or a service account. |
| Family albums | [Create a family](guide/people-and-families.md#create-a-family-from-people) and choose whether a matching selfie grants access. |

### Field checks before closing issues

| Who | What to verify |
| --- | --- |
| Host on mobile data | Scan the printed QR while signed out, restart the host and scan again. Check the warning for a temporary address. |
| Guests using Safari on iPhone and Chrome on Android | Interrupt 50 uploads, retry the missing files, and check the receipts. Download three picks, close the browser and find all three files without help. |
| Hosts at two events | Try the next-day reminder, including once where reception is poor. Record whether recipients can still open the intended invitation. |
| Drive host | Try Google sign-in, service account, Drive for desktop and rclone with a real folder. Verify refresh and loss of access. |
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

## Planned, with no date

- **macOS version.** Keepsake runs on Windows and Linux today.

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

# Keepsake product roadmap

**Draft for review · 13 December 2026 · Based on v0.4.0**

[Research and source notes](research.md) · [All guides](index.md)

**Make the guest journey work from invitation to camera roll.** A host should be able to test exactly what a guest can do before printing a QR code. A guest should be able to contribute privately, return after the event and find the photos they saved. A second delivery from the photographer should preserve the first invitation.

The release labels below describe an order of work. They are proposals, without delivery dates. The evidence comes from other communities. Keepsake had no public issues to rank at review time.

## What changed after the second research pass

| Move | Reason |
| --- | --- |
| Move phone downloads and a next-day reminder into the first milestone | [Hosts still needed to prompt guests](https://news.ycombinator.com/item?id=38434948). [Photographers report](https://www.reddit.com/r/WeddingPhotography/comments/1v5d0nl/losing_my_mind_over_cant_download_on_my_phone/) that a delivered ZIP can be hard to use on a phone. |
| Separate private collection from the slideshow | [Hosts explicitly want upload-only access](https://github.com/Cirx08/WeddingShare/issues/181). [Others prefer to delay viewing](https://www.reddit.com/r/AskPhotography/comments/1lo5tyq/saw_ai_photo_sorting_at_wedding_is_this_the/). A private drop should never require publishing the album. |
| Prove a second transfer before building remote processing | [A desktop GPU and low-power NAS](https://news.ycombinator.com/item?id=46835128) work well together. [Existing archives](https://news.ycombinator.com/item?id=39784831) need stable paths. Keepsake already exports to a fresh installation, but operators need to update one safely. |
| Start translation work with invitations | [A host asked for different QR languages by table](https://github.com/Cirx08/WeddingShare/issues/98). [Volunteers asked how to help](https://github.com/Cirx08/WeddingShare/issues/34). A small guest flow gives contributors something concrete to test. |

## v0.4.x · Rehearse an event on a real phone

**Recommended first change:** Put **Try as a guest** beside the QR code. Show the invitation type, what a new visitor can see, when it expires and whether the URL survives restart. Provide a test link with no administrative privileges. Warn before printing a temporary address. A phone on a separate network must confirm public access.

| Work | Acceptance check |
| --- | --- |
| **Collect photos** | An empty album with uploads enabled has a visible **Add photos** action. Show formats and allowance before selection. On Safari and Chrome, interrupt a 50-photo batch. Retry only failures, including a lost confirmation, without storing duplicates. Clearly distinguish received, pending review and visible. |
| **Deliver photos** | A first-time guest can save three picks, close the browser and find them again. Explain where a ZIP goes, its estimated size when known and how to extract it. Honor preview-only and view-only policies. Never claim an image reached the camera roll without confirmation. |
| **Follow up** | The host can copy an editable next-day reminder for WhatsApp or email with the current link and upload deadline. Warn if the invitation is expired or temporary. No contact import or automatic sending. |
| **Diagnose hosting** | Show the active mode, dashboard address, mounted photo path and data write status. Reuse the [VPS checks](guide/vps-diagnostics.md). Reproduce a wrong mount, a full disk and an unreachable guest endpoint. Each result should point to a different remedy. |
| **Welcome contributors** | Publish a short contribution guide and private reporting instructions. Provide a synthetic event with no face weights or family photos. A newcomer can reproduce one guest problem and submit a report with secrets removed. |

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
| Curated highlights and event chapters | Hosts can distinguish their editorial picks from **Best shots**, which ranks image quality. Try a multi-day event with late uploads and conflicting timestamps before adding automatic chapters. |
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

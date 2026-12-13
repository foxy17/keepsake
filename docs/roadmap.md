# Keepsake product roadmap

**Proposal for review · 13 December 2026 · Based on the v0.4.0 branch**

**Start with a rehearsal before the host prints a QR code.** A guest should be able to
scan it on mobile data, add a photo, understand who can see it, and recover if the
upload fails. The host should know whether the same code will work tomorrow.

Keepsake's public issue tracker had no user reports at the time of this review.
The sources below are requests and failure reports from related projects, plus gaps
in the current Keepsake workflow. They help choose what to test. They cannot tell us
how many Keepsake users want each feature. The release numbers are proposed milestones.

## v0.4.x · Make the first event reliable

| Priority | What to ship | How to tell it works |
| --- | --- | --- |
| 1 · Guest experience | Put **Add your photos** on an empty album when uploads are open. Show supported formats and remaining allowance before selection. Offer **Retry failed**. | On Safari and Android Chrome, interrupt a 50-photo batch. The guest can finish without resending successes. The host receives one copy of each accepted file. |
| 2 · Hosting | Add **Test my guest link** beside the QR code. Flag temporary URLs before printing, show gallery-only restrictions, and reuse the [VPS checks](guide/vps-diagnostics.md) for disk, ports and routing. | Demonstrate a bad DNS record, an unreachable guest service and a full disk. Each gives a distinct next step. Only an external device check can confirm public access. |
| 3 · Open source | Publish a contributor quick start, a private reporting route for sensitive bugs, and a small synthetic event anyone can run without face weights or family photos. | A new contributor can reproduce the guest flow and submit a safe bug report without uploading a real photo, invitation token or database. |

**Why these first.** A [wedding organizer](https://www.reddit.com/r/selfhosted/comments/1kxdqtt/looking_for_a_frictionless_photo_upload_tool_for/)
asked for simple phone uploads and easy Docker hosting. Immich users described
[an empty album with no obvious action](https://github.com/immich-app/immich/discussions/26724)
and [a large Safari selection that only worked in smaller batches](https://github.com/immich-app/immich/issues/20636).
Keepsake already accepts moderated guest uploads. On phones the entry point is in a menu,
and the queue retries a busy server but offers no general retry for failed files.
The contributor proposal addresses a gap in our own [test setup](guide/building-from-source.md#tests-and-coverage).

## v0.5 · Protect the host's work and guest privacy

1. **Verify a restore before replacing anything.** Add a dry run to the [PC export workflow](guide/docker-and-vps.md).
   Check free space, schema, file hashes, previews, people, hidden-photo rules and links.
   Restore to a fresh directory and compare an actual guest's visible photos. Keep the old
   installation usable until the host switches over. See the [request for guided restore](https://github.com/immich-app/immich/discussions/5441)
   and [report of missing face previews after restore](https://github.com/immich-app/immich/issues/22370).
2. **Offer location-free downloads.** Start with a clear choice between originals and
   privacy-preserving copies. Verify single downloads and ZIP entries with GPS-tagged
   fixtures, including rotated images. Never fall back to originals on conversion failure.
   [Users explicitly requested this](https://github.com/immich-app/immich/discussions/19968).
   [Keepsake currently preserves original metadata](guide/hosting-an-event.md).
3. **Handle native iPhone photos.** Existing HEIC indexing does not cover guest uploads.
   Test conversion on real devices and constrained hosts. If decoding is unavailable,
   explain how to send a compatible copy before a large transfer. See the
   [WeddingShare HEIC report](https://github.com/Cirx08/WeddingShare/issues/5).
4. **Make guest translations easy to contribute.** Start with invitation, sign-in,
   upload and error text. Choose the first language with a volunteer reviewer and
   check long labels at 320 px. [Immich's translation discussion](https://github.com/immich-app/immich/discussions/1688)
   is a useful example of contributors volunteering for specific languages.

## v0.6 candidates · Validate before building

| Candidate | Decision to make first |
| --- | --- |
| Incremental PC-to-VPS updates | The current export targets a fresh install. Can a second export preserve server uploads, revoked links and visibility edits? Demonstrate conflict handling and rollback on two copies of one event before offering sync. |
| Upload-only QR and an approved slideshow | Ask whether organizers need separate collection and display links. A display must never show pending uploads, private matches or hidden photos. See [event uploads](https://github.com/immich-app/immich/discussions/28529) and [live wedding feeds](https://www.reddit.com/r/immich/comments/1n4r4n2/using_immich_for_live_photo_feed_during_wedding/). |
| Favorites and a host shortlist | Let guests save a selection across visits and export original filenames for the host. Validate with a real selection task before adding editor plugins. See [collaborative picks](https://github.com/immich-app/immich/discussions/5514) and [downloading favorites](https://github.com/immich-app/immich/discussions/11290). |
| More hosting targets | Try a clean Unraid install and a native Ampere run. Publish measured limits for a named gallery size and concurrency before maintaining platform-specific installers. |

Before positioning Keepsake for paid photography, review [the model terms](guide/model-licence.md)
and benchmark an alternative using the [matching evaluation](eval-baseline.md).

## How to change the order

Run three observed trials with a first-time host, a self-hoster and a new contributor.
Ask them to run the phone rehearsal, restore a gallery and reproduce a bug, respectively.
Record where they stop, whether they need help and what they lose. Use synthetic photos
and voluntary feedback. Prioritize any exposure of private photos or loss of data above
convenience features. Revisit the remaining order after the first events.

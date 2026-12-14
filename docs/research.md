# What event hosts, guests and self-hosters asked for

[Product roadmap](roadmap.md) · [All guides](index.md) · Research review, 13 December 2026

**The most useful question is what happens after someone scans the code.** A couple can print a valid QR and still collect almost nothing. A guest can finish a download and still be unable to find their photos. A host can copy a database and still lose access to previews. These are three different design problems.

## Scope and limits

The roadmap and these notes cite 63 distinct external links, excluding repository indexes. They include 28 GitHub issues or discussions, 15 Reddit threads, eight Hacker News links, 11 forum links and one app review page. Several links belong to the same conversation or project.

Three independent research passes covered wedding communities, hosting communities and photography forums. A fourth pass reviewed GitHub issues, discussions, app reviews and Keepsake's current behavior. The [Keepsake issue tracker](https://github.com/foxy17/keepsake/issues?q=is%3Aissue) had no public issues at review time. This is qualitative research about comparable workflows. No one in these discussions was recruited as a Keepsake user.

We favored firsthand accounts, specific workarounds and opposing experiences. A thread counts as one source, even when several comments agree. Historical bug reports illustrate tasks to test. Some were subsequently fixed in those projects. A feature request is weaker evidence than a description of what someone actually did.

**Source gaps.** Searches on X/Twitter and Threads returned no relevant posts we could verify. Quora returned unrelated results or blocked access. Synology forum pages were unreadable. These channels contributed no findings. Lack of accessible posts says nothing about demand. English-language communities, desktop administrators and people motivated to report problems are overrepresented. App reviews are self-selected and receive little weight.

## Guests and event hosts

### 1. A successful scan does not guarantee a contribution

- **First use.** A [couple tested their cards with four people](https://www.reddit.com/r/weddingplanning/comments/12hobzi/help_with_qr_code_photos/) before discovering a guest without the expected app had trouble. An [Immich user](https://github.com/immich-app/immich/discussions/26724) found an empty shared album gave a newcomer little indication of how to contribute.
- **Timing.** One [wedding host](https://www.reddit.com/r/weddingplanning/comments/1r77m8d/photo_qr_code/) received few day-of contributions but collected photos after emailing. A [Hacker News commenter who used GuestPix](https://news.ycombinator.com/item?id=38434948) still had to remind technically capable guests. A [mountain venue discussion](https://www.reddit.com/r/weddingplanning/comments/1m8perw/) describes poor connectivity and a next-day WhatsApp workaround.
- **Counterexample.** [Table cards worked well for another group](https://www.reddit.com/r/weddingplanning/comments/1syzjbv/anybody_have_experience_with_google_photos_qr/), even with a login step, though some older guests did not participate. In a [destination wedding discussion](https://news.ycombinator.com/item?id=38433502), people disagreed about whether a special-purpose tool beat a familiar album or chat.
- **Implication.** Keep the QR, add a short fallback URL, and give the host a reusable reminder. Test from a signed-out phone, with the host's Wi-Fi switched off. Measure successful contributions during and after the event separately.

### 2. A guest needs to know what arrived and who can see it

- An [iPhone guest](https://github.com/immich-app/immich/issues/20636) succeeded with 10–12 files after a 50–60 file selection failed. Other reports cover [interrupted uploads](https://github.com/Cirx08/WeddingShare/issues/47), [duplicate submissions](https://github.com/Cirx08/WeddingShare/issues/44), [HEIC conversion](https://github.com/Cirx08/WeddingShare/issues/5) and [Android's file picker](https://github.com/immich-app/immich/issues/3877).
- [Delayed publication confused wedding guests](https://www.reddit.com/r/Weddingsunder10k/comments/1jdhkrn/). An [Immich event host](https://github.com/immich-app/immich/discussions/28529) wanted guests to undo an accidental submission. A [Lychee user](https://github.com/LycheeOrg/Lychee/issues/2068) wanted upload permission without deletion rights.
- **Implication.** Show received, awaiting approval and published separately. Distinguish a failed file from a lost confirmation. Allow a sender to withdraw their own pending item only if ownership is verifiable. Keep moderation and prevent guests from managing other people's files.

### 3. Collection, publishing and discovery are different permissions

- [One couple](https://www.reddit.com/r/wedding/comments/1jw29qt/appswebsites_like_guestpix_but_album_is_private/) wanted to collect contributions privately. The same request appears in [WeddingShare](https://github.com/Cirx08/WeddingShare/issues/181). [Another couple disagreed about full album access](https://www.reddit.com/r/wedding/comments/1n9erl6/).
- [Nextcloud Memories users](https://github.com/pulsejet/memories/issues/712) want a family to pool photos from several phones. A [PhotoPrism user](https://github.com/photoprism/photoprism/issues/3228) wants control over which public links allow contributions. [A wedding organizer](https://www.reddit.com/r/selfhosted/comments/1kxdqtt/looking_for_a_frictionless_photo_upload_tool_for/) described distinct collections for a photo game and the general album.
- [A host with a large album](https://www.reddit.com/r/weddingplanning/comments/18p6qss/how_do_i_share_my_wedding_pictures_without/) considered personal delivery. Others wanted only highlights. [A photographer using a face-matching service](https://www.reddit.com/r/photography/comments/1b50zn2/) described the consequences when reference selfies appeared in an attendee gallery. [WeddingShare users asked for face search](https://github.com/Cirx08/WeddingShare/issues/96).
- **Implication.** A contributor link should grant no browsing rights. A curated highlights link should show only what the host chose. Personal matches and automatic Best shots solve different tasks. Provide a path for people who decline a selfie. Keep private labels and reference selfies off public displays.

### 4. Downloading a file and finding it on a phone are separate tasks

- A [wedding photographer delivering hundreds of photos](https://www.reddit.com/r/WeddingPhotography/comments/1v5d0nl/losing_my_mind_over_cant_download_on_my_phone/) described clients struggling with phone downloads and ZIPs. [Another](https://www.reddit.com/r/WeddingPhotography/comments/1kq4dz7/clients_hate_mobile_downloads_on_pixieset_i_used/) described extra steps on iPhones. [Adobe users](https://community.adobe.com/questions-680/client-download-all-photos-from-shared-album-923320) struggled to find bulk download even for smaller sets. A [mobile saving report](https://community.adobe.com/bug-reports-679/p-shared-album-problem-saving-photos-on-mobile-662160) distinguished browser storage from the photo library.
- A [Kwikpic India reviewer](https://apps.apple.com/in/app/kwikpic-smart-photo-sharing/id1635944378?platform=iphone&see-all=reviews) described guests asking for a second picture on their own phones because they doubted they would receive the photographer's version. This is an anecdote about trust in delivery.
- **Implication.** Test saving three favorites, finding them after closing the browser, then downloading the full selection. Preserve original, preview and view-only settings. A completed HTTP response cannot prove that a photo is in the camera roll.

### 5. Privacy preferences conflict

- [Immich users requested downloads stripped of GPS](https://github.com/immich-app/immich/discussions/19968). [An Adobe family album user](https://community.adobe.com/feature-requests-681/p-sharing-photos-with-exif-on-shared-album-661443) wanted location and capture dates preserved. [WeddingShare](https://github.com/Cirx08/WeddingShare/issues/144) and [Memtly](https://github.com/Memtly/Memtly.Community/issues/81) users wanted images organized by capture time even after editing or late upload.
- A [wedding organizer on Boards.ie](https://www.boards.ie/discussion/2057129929/asking-guests-not-to-post-wedding-photos-on-social-media-thoughts) welcomed photos but wanted control over social reposts.
- **Implication.** Let hosts select originals or location-free copies. Keep orientation and date handling separate from GPS. Explain what a download contains and how guests can request removal. Do not promise to recall downloaded copies.

### 6. Live display and proofing should be optional

- [A wedding host](https://www.reddit.com/r/immich/comments/1n4r4n2/using_immich_for_live_photo_feed_during_wedding/) explored a live feed while keeping the main app private. [An Adobe TV user](https://community.adobe.com/questions-675/entering-the-digital-age-lightroom-shared-albums-and-smart-tv-displays-974649) wanted unattended playback. [An event discussion](https://www.reddit.com/r/AskPhotography/comments/1lo5tyq/saw_ai_photo_sorting_at_wedding_is_this_the/) includes people who preferred guests to put phones away and receive edited photos later.
- [Photographers on Lightroom Queen](https://www.lightroomqueen.com/community/threads/in-need-of-a-streamlined-method-for-sending-proofs-to-clients.34455/) described matching client picks to originals manually. [Adobe users](https://community.adobe.com/feature-requests-676/p-client-commenting-rating-and-liking-collections-without-adobe-id-664947/index3.html) described client resistance to logins. [A team](https://community.adobe.com/questions-675/clients-team-can-not-see-each-others-selects-in-lightroom-collaborative-proofing-983349) needed shared selections. [Other wedding photographers](https://www.reddit.com/r/WeddingPhotography/comments/dsykyj/) preferred delivering the full edited set.
- **Implication.** Start with private favorites and an optional owner export that distinguishes identical filenames in different folders. Validate collaborative review and a TV display independently.

## Hosting and deployment

### 7. Keep the small server useful when the workstation is off

[One Hacker News commenter](https://news.ycombinator.com/item?id=46835128) paired a desktop GPU with a less powerful NAS. [Another](https://news.ycombinator.com/item?id=48771175) described friction with read-only folders. [A 25-year archive owner](https://news.ycombinator.com/item?id=48773889) reported losing capture dates. [Folder layout mattered to owners of existing libraries](https://news.ycombinator.com/item?id=39784831). An [Immich incident report](https://github.com/immich-app/immich/issues/27617) describes memory pressure when a remote processing endpoint disappeared.

**Decision.** Test repeatable offline updates before adding a continuously connected worker. Keep originals read-only. Verify that losing the PC during transfer leaves the previous gallery online.

### 8. Diagnose the mount before diagnosing the application

[An Unraid user](https://forums.unraid.net/topic/195783-help-needed-with-configuring-immich/) needed to understand the host and container paths. [A TrueNAS migration](https://forums.truenas.com/t/immich-crashing-after-migration/63917) hit a data write problem. Separate requests cover [an Unraid template](https://github.com/Cirx08/WeddingShare/issues/9), [deployment examples](https://github.com/Cirx08/WeddingShare/issues/99) and [finding the admin URL again](https://github.com/Memtly/Memtly.Community/issues/71).

**Decision.** Show the dashboard path and an example mount mapping alongside the existing doctor. Check read access to an actual original, data write access and one externally reachable guest event. A container health check alone cannot validate these.

### 9. Prove recovery before accepting a second import

[Users requested guided backup and restore](https://github.com/immich-app/immich/discussions/5441). [An operator recovered the database but lost face previews](https://github.com/immich-app/immich/issues/22370). [TrueNAS users described recovering onto a fresh target](https://forums.truenas.com/t/immich-app-fails-postgres-18-update/64637). Hacker News commenters asked for [Debian packaging](https://news.ycombinator.com/item?id=46174712) and [longer periods of stability](https://news.ycombinator.com/item?id=45173113). A [WeddingShare issue](https://github.com/Cirx08/WeddingShare/issues/183) reports a printed QR breaking after a restart.

**Decision.** Restore and compare a working guest journey. Check a previously issued link, an intentionally revoked link, a preview and a downloaded original. Publish a rollback procedure for each schema change.

## Open-source participation

### 10. Give contributors a task they can verify

[A volunteer asked how to contribute Dutch](https://github.com/Cirx08/WeddingShare/issues/34), [another supplied Turkish corrections before a wedding](https://github.com/Cirx08/WeddingShare/issues/73), and [a host wanted table-specific QR languages](https://github.com/Cirx08/WeddingShare/issues/98). [An Immich translation thread](https://github.com/immich-app/immich/discussions/1688) attracted volunteers. [A local build question](https://github.com/Cirx08/WeddingShare/issues/169) shows the cost of unclear setup. [An operator objected to unexpected outbound requests](https://github.com/Cirx08/WeddingShare/issues/122).

**Decision.** Start with a synthetic event, an explicit list of outbound connections per mode, and a translation example with screenshots and reviewer instructions. Keep feedback opt-in. A native installation should not require private photos to reproduce a UI issue.

## A check against cherry-picking

We screened all **165 non-PR issue titles** returned by the [WeddingShare tracker](https://github.com/Cirx08/WeddingShare/issues?q=is%3Aissue) across open and closed states on 13 December 2026. The earliest was opened in November 2024 and the latest in November 2026. The table counts case-insensitive substring matches. Categories overlap and include bugs, questions and maintainer tasks.

| Title contains any of | Matching titles |
| --- | ---: |
| upload | 22 |
| translat, language, localiz | 12 |
| docker, unraid, arm64, deploy, casaos | 9 |
| download | 6 |
| qr | 6 |
| video | 3 |

Reproduce the title list with GitHub CLI. The live tracker may change.

```sh
gh api --paginate 'repos/Cirx08/WeddingShare/issues?state=all&per_page=100' \
  --jq '.[] | select(.pull_request == null) | [.number, .title] | @tsv'
```

We read selected issue bodies for context. The screen counts vocabulary in one related project, not distinct customers, demand percentages or severity. The project also [redirects follow-ups to Memtly](https://github.com/Cirx08/WeddingShare/issues/181). We treat those trackers as related evidence.

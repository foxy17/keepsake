# Compare self-hosted photo apps for a wedding

[All guides](../index.md) · [Kwikpic alternative](kwikpic-alternative.md) · [How to share wedding photos](share-wedding-photos.md)

Choose Immich or PhotoPrism to manage your own photo library for years. Choose Memtly, formerly WeddingShare, if you mainly want guests to upload pictures. Choose Keepsake if you have an event album and want each guest to find the photos they are in.

I make Keepsake, so check the linked sources. I read them on 22 December 2026, and these projects change often.

## At a glance

| Feature | Keepsake | Immich | PhotoPrism | Memtly | Google Photos |
| --- | --- | --- | --- | --- | --- |
| Made for | One event and its guests | Your photo library | Your photo library | Collecting event photos | Your photo library |
| You host it | Yes | Yes | Yes | Yes | No |
| Groups faces | Yes | [Yes](https://docs.immich.app/features/facial-recognition) | [Yes](https://github.com/photoprism/photoprism) | Not mentioned in its docs | [Yes, privately per account](https://support.google.com/photos/answer/6128838?hl=en) |
| Guest finds photos by selfie | Yes | Not through a shared link | Not documented | Not mentioned | Not documented |
| View by link without an account | Yes | [Yes](https://docs.immich.app/features/sharing) | [Yes](https://docs.photoprism.app/user-guide/share/) | [By link or QR code](https://github.com/Memtly/Memtly.Community) | [Yes](https://support.google.com/photos/answer/6131416?hl=en) |
| Guest uploads by link | Yes, with approval | [Yes, optional](https://docs.immich.app/features/sharing) | Not mentioned on its sharing page | [Yes, reviewed by default](https://docs.memtly.com/docs/Configuration/gallery) | [If the owner allows it](https://support.google.com/photos/answer/9789702?hl=en) |
| Install | Windows EXE, or [one line on a Linux server](docker-and-vps.md#quick-setup) | [Docker](https://docs.immich.app/install/requirements) | [Docker or Linux packages](https://docs.photoprism.app/getting-started/faq/) | [Docker](https://docs.memtly.com/docs/Setup/docker) or [.NET](https://docs.memtly.com/docs/Setup/dotnet) | None |
| Code licence | MIT, with [separate model terms](model-licence.md) | [AGPL-3.0](https://github.com/immich-app/immich) | [AGPL, Community Edition](https://github.com/photoprism/photoprism) | [GPL-3.0](https://github.com/Memtly/Memtly.Community) | Closed source |

"Not documented" means I found nothing about it on the official pages I read. The feature may still exist.

## When Immich or PhotoPrism is the better choice

Pick one of these if you want a home for every photo you take. Both are built around a personal library, and Keepsake does not replace that. Immich can already share an album by link and accept uploads from people without an account.

Neither documents a way for a visitor with a link to search by selfie. In Immich, [the endpoints for people](https://github.com/immich-app/immich/blob/main/server/src/controllers/person.controller.ts) do not accept shared links.

You can use both. Keep your library in Immich or PhotoPrism, copy the wedding photos to a folder and share that folder with Keepsake.

## When Memtly is the better choice

Pick Memtly if the goal is to gather photos and videos from guests' phones. Guests open a link or scan a QR code, and uploads are reviewed before they appear. It accepts video. Keepsake's guest uploads are JPEG and PNG only.

[WeddingShare is becoming Memtly](https://github.com/Cirx08/WeddingShare). New installs should start with Memtly.

## When a Google Photos album is enough

Use a shared album if most guests already use Google Photos, the album is small and you are happy for Google to host it. Face groups belong to each person's account, so [labels are not shared with the photos](https://support.google.com/photos/answer/6128838?hl=en).

## When Keepsake is the better choice

- Guests should find their own photos without scrolling through the album.
- The photos should stay on your PC or server.
- You want a Windows program to open, with no Docker setup.
- You want to approve uploads, see who visited and close the album on a date.

Keepsake is a poor fit if you need video, phone backup or a long-term library. The face models are limited to [non-commercial research](model-licence.md), so check that before any paid work.

[Start on Windows](windows.md) or [set up a Linux server](docker-and-vps.md#quick-setup).

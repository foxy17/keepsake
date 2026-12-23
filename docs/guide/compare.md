# Compare self-hosted photo apps for a wedding

[All guides](../index.md) · [Immich for a wedding](immich-wedding.md) · [Kwikpic alternative](kwikpic-alternative.md) · [How to share wedding photos](share-wedding-photos.md)

Choose Immich or PhotoPrism to manage your own photo library for years. Choose Memtly, formerly WeddingShare, if you mainly want guests to upload pictures. Choose PicPeak if you deliver galleries to clients. Choose Keepsake if you have an event album and want each guest to find the photos they are in.

I make Keepsake, so check the linked sources. I read them on 24 December 2026, and these projects change often.

## At a glance

| Feature | Keepsake | Immich | PhotoPrism | Memtly | PicPeak | Google Photos |
| --- | --- | --- | --- | --- | --- | --- |
| Made for | One event and its guests | Your photo library | Your photo library | Collecting event photos | [Photographers and events](https://github.com/PicPeak/picpeak) | Your photo library |
| You host it | Yes | Yes | Yes | Yes | Yes | No |
| Groups faces | Yes | [Yes](https://docs.immich.app/features/facial-recognition) | [Yes](https://docs.photoprism.app/user-guide/organize/people/) | Not mentioned in its docs | [Yes, with an extra container](https://docs.picpeak.app/features/face-recognition) | [Yes, privately per account](https://support.google.com/photos/answer/6128838?hl=en) |
| Guest finds photos by selfie | Yes | Not documented | Not documented | Not mentioned | [Guests tap their face in a row instead](https://docs.picpeak.app/features/face-recognition) | Not documented |
| View by link without an account | Yes | [Yes](https://docs.immich.app/features/sharing) | [Yes](https://docs.photoprism.app/user-guide/share/) | [By link or QR code](https://github.com/Memtly/Memtly.Community) | [Yes](https://docs.picpeak.app/guides/creating-events) | [Yes](https://support.google.com/photos/answer/6131416?hl=en) |
| Guest uploads by link | Yes, with approval | [Yes, optional](https://docs.immich.app/features/sharing) | Not mentioned on its sharing page | [Yes, reviewed by default](https://docs.memtly.com/docs/Configuration/gallery) | [Optional](https://docs.picpeak.app/guides/creating-events). [Approval is in the beta](https://docs.picpeak.app/guides/admin-settings/moderation) | [If the owner allows it](https://support.google.com/photos/answer/9789702?hl=en) |
| Install | Windows EXE, or [one line on a Linux server](docker-and-vps.md#quick-setup) | [Docker](https://docs.immich.app/install/requirements) | [Docker or Linux packages](https://docs.photoprism.app/getting-started/faq/) | [Docker](https://docs.memtly.com/docs/Setup/docker) or [.NET](https://docs.memtly.com/docs/Setup/dotnet) | [Docker](https://github.com/PicPeak/picpeak) | None |
| Code licence | MIT, with [separate model terms](model-licence.md) | [AGPL-3.0](https://github.com/immich-app/immich) | [AGPL source. The standard Docker image has its own licence](https://docs.photoprism.app/getting-started/faq/) | [GPL-3.0](https://github.com/Memtly/Memtly.Community) | [MIT](https://github.com/PicPeak/picpeak) | Closed source |

"Not documented" means I found nothing about it on the official pages I read. The feature may still exist.

## When Immich or PhotoPrism is the better choice

Pick one of these if you want a home for every photo you take. Both are built around a personal library, and Keepsake does not replace that. Immich can already share an album by link and accept uploads from people without an account.

Neither documents a way for a visitor with a link to search by selfie. In Immich, [the endpoints for people](https://github.com/immich-app/immich/blob/main/server/src/controllers/person.controller.ts) do not accept shared links.

You can use both. Keep your library in Immich or PhotoPrism, copy the wedding photos to a folder and share that folder with Keepsake. [Using Immich for a wedding](immich-wedding.md) covers what it can do alone and how to pair them.

## When Memtly is the better choice

Pick Memtly if the goal is to gather photos and videos from guests' phones. Guests open a link or scan a QR code, and uploads are reviewed before they appear. It accepts video. Keepsake's guest uploads are JPEG and PNG only.

[WeddingShare is now called Memtly](https://github.com/Cirx08/WeddingShare), so look for the new name.

## When PicPeak is the better choice

Pick PicPeak if you are a photographer sending galleries to clients. It has [client proofing and branding](https://github.com/PicPeak/picpeak), [download limits, watermarks and expiry dates](https://docs.picpeak.app/guides/creating-events). With its face container running, guests see a row of faces and tap their own. In Keepsake they take a selfie, so nobody browses a list of other guests' faces.

PicPeak also suits paid work better. Its face models are [MIT licensed](https://docs.picpeak.app/features/face-recognition), while Keepsake's are limited to [non-commercial research](model-licence.md).

## When a Google Photos album is enough

Use a shared album if most guests already use Google Photos, the album is small and you are happy for Google to host it. Face groups belong to each person's account, so [labels are not shared with the photos](https://support.google.com/photos/answer/6128838?hl=en).

## When Keepsake is the better choice

- Guests should find their own photos without scrolling through the album.
- The photos should stay on your PC or server.
- You want a Windows program to open, with no Docker setup.
- You want to approve uploads, see who visited and close the album on a date.

[Try the host's tools in your browser](https://foxy17.github.io/keepsake/features/) to see how these work.

Keepsake is a poor fit if you need video, phone backup or a long-term library. The face models are limited to [non-commercial research](model-licence.md), so check that before any paid work.

[Start on Windows](windows.md) or [set up a Linux server](docker-and-vps.md#quick-setup).

# A self-hosted Kwikpic alternative

[All guides](../index.md) · [Compare self-hosted apps](compare.md) · [Selfies and face data](selfie-privacy.md)

Keepsake is a free alternative to Kwikpic that you run yourself. Both let guests scan a QR code and find their photos with a selfie, without installing an app. Kwikpic is a hosted service with photo limits on each plan. Keepsake runs on your PC or server, so the photos stay there and your disk sets the limit.

I make Keepsake and have no connection to Kwikpic. Its details come from its own pages, read on 24 December 2026. Check them for current prices.

## Side by side

| Feature | Keepsake | Kwikpic |
| --- | --- | --- |
| Guests find photos by selfie | Yes | [Yes](https://www.kwikpic.in/llms.txt) |
| Guests need an app | No | [No](https://www.kwikpic.in/llms.txt) |
| Where photos are stored | Your PC or server | [Amazon Web Services](https://www.kwikpic.in/solutions/kwikpic-for-corporate) |
| Photo limit | Your disk space | [1,000 on the free plan in year one, then 100](https://www.kwikpic.in/llms.txt) |
| Price | Free. A server or domain is optional and costs extra | [Photographer plans from ₹169 a year for 1,000 photos to ₹29,990 a year for 500,000](https://www.kwikpic.in/llms.txt) |
| Setup and upkeep | You run it and keep it online | Kwikpic runs it |
| Guest uploads | Yes, after you approve them | [Yes, into a separate guest folder](https://internal.kwikpic.in/helpdesk/upload) |
| Phone apps for the host | No, use the browser dashboard | [iPhone and Android](https://www.kwikpic.in/llms.txt) |
| Video | No | [Yes, under 100 MB each](https://internal.kwikpic.in/helpdesk/upload) |
| Branding and photo sales | No | [Yes](https://www.kwikpic.in/llms.txt) |
| Source code | [Open, MIT licence](https://github.com/foxy17/keepsake) | I found no self-hosted or open-source version |
| Paid photography | [Needs permission for the face models](model-licence.md) | Sold to photographers |

## When Kwikpic is the better choice

- You are a photographer delivering paid work. Keepsake downloads InsightFace models that are limited to non-commercial research.
- Nobody wants to look after a computer or server during the event.
- You need video, watermarks, a branded portfolio or photo sales.

## When Keepsake is the better choice

- You are sharing photos from your own wedding, engagement or party.
- You don't want the album and guests' faces stored by a photo-sharing company.
- Your album is larger than a free plan allows. On the test PC, indexing 10,000 photos of 24 megapixels takes [an estimated 10 minutes with a graphics card, or about an hour without](../eval-baseline.md).
- You want to [read the code or change it](https://foxy17.github.io/keepsake/open-source/).

[Try the host's tools in your browser](https://foxy17.github.io/keepsake/features/) before you install it.

A personal event does not automatically meet the InsightFace terms. [Read them](model-licence.md) before you index any photos. Keepsake uses these models to index every new album, even if no guest takes a selfie.

## Move an album to Keepsake

1. Put your original photos in one folder on your PC, or [connect a Google Drive folder](google-drive.md).
2. [Install Keepsake](windows.md), choose **New event** and select that folder.
3. Choose **Indexing → Start indexing** and wait for it to finish.
4. Check **Photos**, then [send guests the link or QR code](sharing-links.md).

Guests take a new selfie in Keepsake. Matches and face data do not transfer from Kwikpic.

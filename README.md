<p align="center">
  <img src="docs/images/keepsake-banner.png" alt="Keepsake" width="100%">
</p>

# Keepsake

[![Build on main](https://img.shields.io/github/actions/workflow/status/foxy17/keepsake/ci.yml?branch=main&label=build)](https://github.com/foxy17/keepsake/actions/workflows/ci.yml)
[![Tests on request](https://img.shields.io/badge/tests-on_request-315f97)](https://github.com/foxy17/keepsake/actions/workflows/tests.yml)
[![Rust line coverage 92.37%](https://img.shields.io/badge/Rust_lines-92.37%25-28754e)](docs/guide/building-from-source.md#tests-and-coverage)
[![Web line coverage 89.80%](https://img.shields.io/badge/web_lines-89.80%25-28754e)](docs/guide/building-from-source.md#tests-and-coverage)

Keepsake lets you share an event gallery from a Windows PC or Linux server.
Guests open a link in their browser. They can find photos with a selfie, use a
personal link or browse the album, depending on what you allow.

I built Keepsake for my engagement so I could host the gallery myself.

[Getting started](docs/index.md) · [Guest instructions](docs/guide/guest.md) ·
[FAQ](docs/guide/faq.md) · [Troubleshooting](docs/guide/troubleshooting.md)

**New in v0.4.3** · [View larger photos](docs/guide/hosting-an-event.md#view-a-photo-up-close), [copy an event reminder](docs/guide/sharing-links.md#send-a-reminder) and [check gallery and upload problems](docs/guide/vps-diagnostics.md#check-from-the-dashboard).

**Before using face recognition**, check the [model terms](docs/guide/model-licence.md).
Keepsake's MIT licence applies to the code. InsightFace limits its pretrained models
to non-commercial research under its published terms.

## Quick start on Windows

1. Download the Windows x64 EXE from [Releases](https://github.com/foxy17/keepsake/releases).
   Open it and set a private admin password. The dashboard normally opens at
   <http://localhost:8470/admin/>.
2. In **Events**, enter a name and choose a photo folder. Use a small test folder
   first. Set a guest password if you want one, then choose **Create event**.
3. Open the event and choose **Indexing → Start indexing**. On first use, the full
   app downloads about 280 MB of models. It reads JPEG, PNG and supported HEIC/HEIF files.
4. Check **Photos** before inviting anyone. Indexed photos are shared by default.
   Choose a banner carefully because visitors see it before they sign in.
5. Open **Sharing → Start public link**. Test the guest link on a phone using mobile
   data. Keep the PC awake and Keepsake running.

**Photos on Google Drive?** [Choose a connection](docs/guide/google-drive.md) for an existing mount or import a copy with Google sign-in or a service account.

**Printing a QR code?** Use a [permanent address](docs/guide/sharing-links.md#permanent-addresses).
The temporary URL expires when the connector stops.

[Windows setup and storage](docs/guide/windows.md) ·
[Hosting checklist](docs/guide/hosting-an-event.md) ·
[Control who sees a photo](docs/guide/hosting-an-event.md#choosing-what-guests-see)

## Quick start with Docker

Choose a [server setup](docs/guide/docker-and-vps.md) before copying your photos.

| If you want to… | Use |
| --- | --- |
| Index and search by selfie on the server | Full mode with enough memory for the models |
| Index on a PC and serve from a small VM | [Gallery-only mode](docs/guide/docker-and-vps.md#index-on-your-pc-serve-from-the-vps) with personal links or album browsing |
| Use one domain for guests and the dashboard | [HTTPS setup](docs/guide/docker-and-vps.md#one-domain-for-guests-and-the-dashboard) with the dashboard at `/admin/` |

## Documentation

- [All guides](docs/index.md) and [plain-text index](docs/llms.txt)
- [Photo quality and similar shots](docs/guide/photo-cleanup.md) and [people and families](docs/guide/people-and-families.md)
- [Back up or move a gallery](docs/guide/backup.md) and [diagnose a VPS](docs/guide/vps-diagnostics.md)
- [Command-line options](docs/guide/command-line.md) and [build and test instructions](docs/guide/building-from-source.md)
- [Roadmap](docs/roadmap.md) and [community research](docs/research.md)

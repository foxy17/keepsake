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

<p align="center">
  <img src="docs-site/landing/img/selfie.webp" alt="The screen that asks a guest for a photo of themselves" height="380">
  <img src="docs-site/landing/img/gallery.webp" alt="A guest's gallery on a phone, showing only the photos they are in" height="380">
</p>
<p align="center">
  <img src="docs-site/landing/img/event.webp" alt="The host's dashboard for an event, showing the album and tabs for uploads, people, sharing and guests" width="100%">
</p>

A guest takes a selfie and gets their own photos. The host sees the whole album. The people pictured are made up. [Try the host's tools in your browser](https://foxy17.github.io/keepsake/features/).

[Website](https://foxy17.github.io/keepsake/) · [Getting started](docs/index.md) · [Guest instructions](docs/guide/guest.md) ·
[FAQ](docs/guide/faq.md) · [Troubleshooting](docs/guide/troubleshooting.md)

**New in v0.4.8** · [Set up a Linux server with one line](docs/guide/docker-and-vps.md#quick-setup), [send it a gallery from your PC](docs/guide/docker-and-vps.md#send-a-gallery-from-your-pc) and let it update itself at night.

**Before using face recognition**, check the [model terms](docs/guide/model-licence.md).
Keepsake's MIT licence applies to the code. InsightFace limits its pretrained models
to non-commercial research under its published terms.

## Quick start on Windows

1. Download the Windows x64 EXE from [Releases](https://github.com/foxy17/keepsake/releases).
   Open it and set a private admin password. The dashboard normally opens at
   <http://localhost:8470/admin/>.
2. In **Events**, choose **New event**. The form opens automatically for your first event.
   Enter a name and choose a photo folder. Use a small test folder
   first. Set a guest password if you want one, then choose **Create event**.
3. Open the event and choose **Indexing → Start indexing**. On first use, the full
   app downloads about 280 MB of models. It reads JPEG, PNG and supported HEIC/HEIF files.
4. Check **Photos** before inviting anyone. Indexed photos are shared by default.
   Choose a banner carefully because visitors see it before they sign in.
5. Open **Sharing → Start public link**. Test the guest link on a phone using mobile
   data. Keep the PC awake and Keepsake running.

**Printing a QR code?** Use a [permanent address](docs/guide/sharing-links.md#permanent-addresses).
The temporary URL expires when the connector stops.

[Windows setup and storage](docs/guide/windows.md) ·
[Hosting checklist](docs/guide/hosting-an-event.md) ·
[Control who sees a photo](docs/guide/hosting-an-event.md#choosing-what-guests-see)

## Quick start on a Linux server

Sign in over SSH and run this line. It asks before installing Docker, and you can stop and run it again to continue.

```sh
curl -fsSL https://foxy17.github.io/keepsake/install.sh | sh
```

If your photos are indexed on a Windows PC, open PowerShell in the extracted ZIP and send the gallery over.

```powershell
.\Keepsake.exe send user@server "D:\KeepsakeExport"
```

`keepsake update`, `keepsake backup` and `keepsake status` look after the server. [Read the server guide](docs/guide/docker-and-vps.md) for supported systems, all commands and the steps by hand.

| If you want to… | Use |
| --- | --- |
| Index and search by selfie on the server | Full mode with enough memory for the models |
| Index on a PC and serve from a small VM | [Gallery-only mode](docs/guide/docker-and-vps.md#index-on-your-pc-serve-from-the-vps) with personal links or album browsing |
| Use one domain for guests and the dashboard | Enter it during setup, or run `keepsake domain photos.example.org` later. The dashboard is at `/admin/`. |

## Documentation

- [Compare Keepsake](docs/guide/compare.md) with Immich, PhotoPrism, Memtly, PicPeak and Google Photos, or [with Kwikpic](docs/guide/kwikpic-alternative.md)
- [How selfie matching works and where face data goes](docs/guide/selfie-privacy.md)
- [All guides](docs/index.md) and [plain-text index](docs/llms.txt)
- [Photo quality and similar shots](docs/guide/photo-cleanup.md) and [people and families](docs/guide/people-and-families.md)
- [Back up or move a gallery](docs/guide/backup.md) and [diagnose a VPS](docs/guide/vps-diagnostics.md)
- [Command-line options](docs/guide/command-line.md) and [build and test instructions](docs/guide/building-from-source.md)
- [Roadmap](docs/roadmap.md) and [community research](docs/research.md)

# Using Immich to share wedding photos with guests

[All guides](../index.md) · [Compare self-hosted apps](compare.md) · [How to share wedding photos](share-wedding-photos.md)

If you already run Immich, you can share a wedding album from it today. Make a public link and guests can view the album, and add their own photos if you allow it, without an account. What Immich doesn't document is a way for a guest with a link to find the photos they are in. For a small album that may not matter. For thousands of photos, guests have to scroll.

I make Keepsake, which adds that guest search. The Immich details come from its own pages, read on 24 December 2026, when 4.0.1 was the latest version. Check them for changes.

## Share the album from Immich

1. Put the wedding photos in one album.
2. Use the share icon on the album to [create a public link](https://docs.immich.app/features/sharing).
3. Set a password and an end date if you want them.
4. Turn on uploads if guests should add their own photos. They are [off by default since version 4](https://immich.app/blog/v4-migration). Photos go into your account, and the page describes no approval step, so check the album now and then.
5. Open the link on a phone that is signed out and on mobile data before you send it.

Your server has to be reachable from the internet for guests who aren't on your network.

## Help guests find their own photos

Immich [groups the faces in your library](https://docs.immich.app/features/facial-recognition), and that view is for you. You have two ways to use it for guests:

- **Make a link for each person.** Immich makes links from any photos you select, so you can pick one person's photos and share only those. This works well for parents or the wedding party. It is slow for a hundred guests.
- **Give people accounts.** Since version 3.3 you can [share a person with another Immich user](https://immich.app/blog/v3.3.0-release). That suits family who already use your server.

Neither lets a guest take a selfie and see their matches. In Immich's code, [the endpoints for people](https://github.com/immich-app/immich/blob/main/server/src/controllers/person.controller.ts) do not accept shared links.

## Immich or Keepsake for the wedding?

| Feature | Immich | Keepsake |
| --- | --- | --- |
| Made for | Your whole photo library | One event and its guests |
| View by link without an account | [Yes](https://docs.immich.app/features/sharing) | Yes |
| Guest finds photos by selfie | Not documented | Yes |
| Guest uploads by link | [Yes, if you turn it on](https://docs.immich.app/features/sharing) | Yes, after you approve each one |
| Video | [Yes](https://github.com/immich-app/immich) | No |
| Phone backup | [Yes](https://github.com/immich-app/immich) | No |
| Runs on Windows | [Through Docker Desktop or WSL 2. Linux is recommended](https://docs.immich.app/install/requirements) | [One EXE](windows.md) |
| Runs on Linux | [Docker, 6 GB of memory at least](https://docs.immich.app/install/requirements) | [Docker, set up with one line](docker-and-vps.md#quick-setup) |
| Licence | [AGPL-3.0](https://github.com/immich-app/immich) | MIT, with [separate model terms](model-licence.md) |

**Stay with Immich** if the album is small, you want video, or most guests already have accounts on your server.

**Add Keepsake** if you have hundreds of photos or more and want guests to find their own. Its face models are limited to [non-commercial research](model-licence.md), so read the terms first.

## Use both

Immich can stay your library. Keepsake only needs a folder of the wedding photos.

1. Download the wedding photos from Immich into one folder.
2. [Create an event in Keepsake](windows.md) from that folder and index it.
3. [Send guests the Keepsake link](sharing-links.md).
4. When the event is over, [export the guest uploads](hosting-an-event.md#letting-guests-add-photos) and add the ones you like to Immich.

Faces you named in Immich don't carry over. Keepsake groups them again.

You can [try the host's tools in your browser](https://foxy17.github.io/keepsake/features/) before you install anything.
